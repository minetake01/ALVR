use crate::graphics;
use alvr_client_core::{
    ClientCoreContext,
    video_decoder::{self, VideoDecoderConfig, VideoDecoderSource},
};
use alvr_common::{
    Pose,
    anyhow::Result,
    error,
    glam::{Quat, UVec2},
    info,
    parking_lot::Mutex,
};
use alvr_graphics::{
    GraphicsContext, OverlayAtlasRenderer, SDR_FORMAT_GL, upload_rgba8_to_gl_texture,
};
use alvr_overlay_client::{
    OverlayManager, cylinder_central_angle, cylinder_layer_pose,
};
use alvr_overlay_protocol::{OverlayDecoderConfig, OverlayServerPacket, OverlayShape};
use alvr_session::MediacodecProperty;
use alvr_system_info::Platform;
use openxr as xr;
use std::{ptr, rc::Rc, sync::Arc, time::Duration};

const CURSOR_TEX_SIZE: u32 = 64;

pub enum OverlayLayerItem<'a> {
    Quad(xr::CompositionLayerQuad<'a, xr::OpenGlEs>),
    Cylinder(xr::CompositionLayerCylinderKHR<'a, xr::OpenGlEs>),
}

impl<'a> OverlayLayerItem<'a> {
    pub fn as_base(&self) -> &xr::CompositionLayerBase<'a, xr::OpenGlEs> {
        match self {
            OverlayLayerItem::Quad(q) => q,
            OverlayLayerItem::Cylinder(c) => c,
        }
    }
}

/// Manages the dedicated 2nd `MediaCodec` decoder, mipmapped atlas OpenXR swapchain,
/// cursor reticle quad, and OpenXR `Quad` / `CylinderKHR` layer submission for overlays.
pub struct OpenXrOverlayPipeline {
    xr_session: xr::Session<xr::OpenGlEs>,
    gfx_ctx: Rc<GraphicsContext>,
    platform: Platform,
    manager: Arc<Mutex<OverlayManager>>,
    decoder: Option<(VideoDecoderConfig, VideoDecoderSource)>,
    decoder_options: Vec<(String, MediacodecProperty)>,
    force_software_decoder: bool,
    atlas_swapchain: Option<xr::Swapchain<xr::OpenGlEs>>,
    atlas_renderer: Option<OverlayAtlasRenderer>,
    atlas_resolution: UVec2,
    has_decoded_frame: bool,
    cursor_swapchain: xr::Swapchain<xr::OpenGlEs>,
    supports_cylinder: bool,
    layer_settings: Option<xr::sys::CompositionLayerSettingsFB>,
}

impl OpenXrOverlayPipeline {
    pub fn new(
        xr_session: xr::Session<xr::OpenGlEs>,
        gfx_ctx: Rc<GraphicsContext>,
        platform: Platform,
        decoder_options: Vec<(String, MediacodecProperty)>,
        force_software_decoder: bool,
    ) -> Self {
        let exts = xr_session.instance().exts();
        let supports_cylinder = exts.khr_composition_layer_cylinder.is_some();
        let supports_layer_settings = exts.fb_composition_layer_settings.is_some();

        // Quest 2 (Snapdragon XR2 Gen 1) gets conservative 2560x1440@45fps defaults to preserve
        // main 90Hz VR VPU headroom; newer headsets default to 2560x1440@60fps.
        let (max_atlas_res, max_fps) = match platform {
            Platform::Quest1 => (UVec2::new(1920, 1080), 30),
            Platform::Quest2 | Platform::PicoNeo3 => (UVec2::new(2560, 1440), 45),
            _ => (UVec2::new(2560, 1440), 60),
        };

        let layer_settings = supports_layer_settings.then_some(xr::sys::CompositionLayerSettingsFB {
            ty: xr::StructureType::COMPOSITION_LAYER_SETTINGS_FB,
            next: ptr::null(),
            layer_flags: xr::CompositionLayerSettingsFlagsFB::QUALITY_SUPER_SAMPLING
                | xr::CompositionLayerSettingsFlagsFB::QUALITY_SHARPENING,
        });

        let cursor_swapchain = create_cursor_swapchain(&xr_session, &gfx_ctx);

        let manager = Arc::new(Mutex::new(OverlayManager::new(
            supports_cylinder,
            max_atlas_res,
            max_fps,
        )));

        Self {
            xr_session,
            gfx_ctx,
            platform,
            manager,
            decoder: None,
            decoder_options,
            force_software_decoder,
            atlas_swapchain: None,
            atlas_renderer: None,
            atlas_resolution: UVec2::ZERO,
            has_decoded_frame: false,
            cursor_swapchain,
            supports_cylinder,
            layer_settings,
        }
    }

    pub fn manager(&self) -> Arc<Mutex<OverlayManager>> {
        Arc::clone(&self.manager)
    }

    pub fn handle_server_packet(
        &mut self,
        core_ctx: &Arc<ClientCoreContext>,
        packet: OverlayServerPacket,
        head_pose: Pose,
    ) {
        if let OverlayServerPacket::DecoderConfig(cfg) = &packet {
            self.reinitialize_decoder_and_swapchain(core_ctx, cfg);
        }
        self.manager.lock().handle_server_packet(packet, head_pose);
    }

    fn reinitialize_decoder_and_swapchain(
        &mut self,
        core_ctx: &Arc<ClientCoreContext>,
        cfg: &OverlayDecoderConfig,
    ) {
        info!(
            "Initializing overlay decoder ({:?}, {}x{})",
            cfg.codec, cfg.atlas_resolution.x, cfg.atlas_resolution.y
        );

        let new_config = VideoDecoderConfig {
            codec: cfg.codec,
            force_software_decoder: self.force_software_decoder,
            max_buffering_frames: 1.0,
            buffering_history_weight: 0.5,
            options: self.decoder_options.clone(),
            config_buffer: cfg.config_buffer.clone(),
        };

        let needs_new_decoder = self
            .decoder
            .as_ref()
            .is_none_or(|(existing, _)| *existing != new_config);

        if needs_new_decoder {
            let (mut sink, source) = video_decoder::create_decoder(new_config.clone(), {
                move |maybe_ts: Result<Duration>| {
                    if let Err(e) = maybe_ts {
                        error!("Overlay video decoder error: {e}");
                    }
                }
            });
            self.decoder = Some((new_config, source));
            self.has_decoded_frame = false;

            core_ctx.set_overlay_decoder_input_callback(Box::new(move |timestamp, buffer| {
                sink.push_nal(timestamp, buffer)
            }));
        }

        if self.atlas_resolution != cfg.atlas_resolution || self.atlas_swapchain.is_none() {
            let max_dim = cfg.atlas_resolution.x.max(cfg.atlas_resolution.y).max(1);
            let mip_count = ((max_dim as f32).log2().floor() as u32 + 1).clamp(1, 8);

            let swapchain = graphics::create_swapchain_with_mips(
                &self.xr_session,
                &self.gfx_ctx,
                cfg.atlas_resolution,
                SDR_FORMAT_GL,
                mip_count,
                None,
            );
            let tex_ids: Vec<u32> = swapchain
                .enumerate_images()
                .unwrap()
                .iter()
                .map(|i| *i as u32)
                .collect();

            // Non-Meta headsets lack XR_FB_composition_layer_settings sharpening, so enable our
            // lightweight client-side 5-tap CAS shader automatically there.
            let enable_cas = self.layer_settings.is_none();
            let fix_limited_range = self.platform != Platform::SamsungGalaxyXR;

            let renderer = OverlayAtlasRenderer::new(
                Rc::clone(&self.gfx_ctx),
                tex_ids,
                cfg.atlas_resolution,
                fix_limited_range,
                enable_cas,
                mip_count > 1,
            );

            self.atlas_swapchain = Some(swapchain);
            self.atlas_renderer = Some(renderer);
            self.atlas_resolution = cfg.atlas_resolution;
            self.has_decoded_frame = false;
        }
    }

    /// Non-blocking update of the overlay atlas texture (never stalls the VR game render loop).
    pub fn update_decoded_frame(&mut self) {
        let Some((_, source)) = &mut self.decoder else {
            return;
        };
        let Some((_ts, buffer_ptr)) = source.get_frame() else {
            return;
        };
        if buffer_ptr.is_null() {
            return;
        }
        let (Some(swapchain), Some(renderer)) = (&mut self.atlas_swapchain, &self.atlas_renderer)
        else {
            return;
        };

        let idx = swapchain.acquire_image().unwrap();
        swapchain.wait_image(xr::Duration::INFINITE).unwrap();
        renderer.render(buffer_ptr, idx);
        swapchain.release_image().unwrap();
        self.has_decoded_frame = true;
    }

    /// Builds OpenXR `Quad` / `CylinderKHR` layers + cursor reticles for `xrEndFrame`.
    pub fn build_layers<'a>(
        &'a self,
        stage_space: &'a xr::Space,
        head_pose: Pose,
        left_wrist: Option<Pose>,
        right_wrist: Option<Pose>,
    ) -> Vec<OverlayLayerItem<'a>> {
        if !self.has_decoded_frame {
            return Vec::new();
        }
        let Some(atlas_swapchain) = &self.atlas_swapchain else {
            return Vec::new();
        };

        let (panels, lasers) = {
            let mgr = self.manager.lock();
            (
                mgr.render_panels(head_pose, left_wrist, right_wrist),
                mgr.active_lasers(),
            )
        };

        if panels.is_empty() {
            return Vec::new();
        }

        let mut layers = Vec::with_capacity(panels.len() + 2);
        let atlas_h = self.atlas_resolution.y as i32;

        for panel in &panels {
            // Convert top-left AtlasRect coordinates into bottom-left OpenGL ES OpenXR imageRect.
            let gl_offset_y =
                (atlas_h - (panel.atlas_rect.y as i32 + panel.atlas_rect.height as i32)).max(0);
            let rect = xr::Rect2Di {
                offset: xr::Offset2Di {
                    x: panel.atlas_rect.x as i32,
                    y: gl_offset_y,
                },
                extent: xr::Extent2Di {
                    width: panel.atlas_rect.width as i32,
                    height: panel.atlas_rect.height as i32,
                },
            };

            let sub_image = xr::SwapchainSubImage::new()
                .swapchain(atlas_swapchain)
                .image_array_index(0)
                .image_rect(rect);

            let flags = if panel.opacity < 0.99 {
                xr::CompositionLayerFlags::BLEND_TEXTURE_SOURCE_ALPHA
                    | xr::CompositionLayerFlags::UNPREMULTIPLIED_ALPHA
            } else {
                xr::CompositionLayerFlags::EMPTY
            };

            match panel.shape {
                OverlayShape::Cylinder { radius } if self.supports_cylinder => {
                    let cyl_pose = cylinder_layer_pose(panel.screen_center_pose, radius);
                    let central_angle = cylinder_central_angle(panel.size_meters.x, radius);
                    let aspect_ratio = panel.size_meters.x / panel.size_meters.y.max(0.01);

                    let cyl = xr::CompositionLayerCylinderKHR::new()
                        .layer_flags(flags)
                        .space(stage_space)
                        .eye_visibility(xr::EyeVisibility::BOTH)
                        .sub_image(sub_image)
                        .pose(crate::to_xr_pose(cyl_pose))
                        .radius(radius.max(0.25))
                        .central_angle(central_angle)
                        .aspect_ratio(aspect_ratio);

                    let cyl = if let Some(settings) = self.layer_settings.as_ref() {
                        unsafe {
                            xr::CompositionLayerCylinderKHR::from_raw(
                                xr::sys::CompositionLayerCylinderKHR {
                                    next: ptr::from_ref(settings).cast(),
                                    ..cyl.into_raw()
                                },
                            )
                        }
                    } else {
                        cyl
                    };

                    layers.push(OverlayLayerItem::Cylinder(cyl));
                }
                _ => {
                    let quad = xr::CompositionLayerQuad::new()
                        .layer_flags(flags)
                        .space(stage_space)
                        .eye_visibility(xr::EyeVisibility::BOTH)
                        .sub_image(sub_image)
                        .pose(crate::to_xr_pose(panel.screen_center_pose))
                        .size(xr::Extent2Df {
                            width: panel.size_meters.x,
                            height: panel.size_meters.y,
                        });

                    let quad = if let Some(settings) = self.layer_settings.as_ref() {
                        unsafe {
                            xr::CompositionLayerQuad::from_raw(xr::sys::CompositionLayerQuad {
                                next: ptr::from_ref(settings).cast(),
                                ..quad.into_raw()
                            })
                        }
                    } else {
                        quad
                    };

                    layers.push(OverlayLayerItem::Quad(quad));
                }
            }
        }

        // Submit lightweight client-side cursor reticles 3mm in front of hit points so pointer
        // feedback stays zero-latency at native HMD refresh rate.
        let cursor_rect = xr::Rect2Di {
            offset: xr::Offset2Di { x: 0, y: 0 },
            extent: xr::Extent2Di {
                width: CURSOR_TEX_SIZE as i32,
                height: CURSOR_TEX_SIZE as i32,
            },
        };
        for laser in lasers.into_iter().flatten() {
            let to_viewer = (head_pose.position - laser.target).normalize_or_zero();
            let cursor_pos = laser.target + to_viewer * 0.003;
            let yaw = to_viewer.x.atan2(to_viewer.z);
            let cursor_pose = Pose {
                orientation: Quat::from_rotation_y(yaw),
                position: cursor_pos,
            };
            let reticle_size = if laser.pressing { 0.018 } else { 0.024 };

            let quad = xr::CompositionLayerQuad::new()
                .layer_flags(
                    xr::CompositionLayerFlags::BLEND_TEXTURE_SOURCE_ALPHA
                        | xr::CompositionLayerFlags::UNPREMULTIPLIED_ALPHA,
                )
                .space(stage_space)
                .eye_visibility(xr::EyeVisibility::BOTH)
                .sub_image(
                    xr::SwapchainSubImage::new()
                        .swapchain(&self.cursor_swapchain)
                        .image_array_index(0)
                        .image_rect(cursor_rect),
                )
                .pose(crate::to_xr_pose(cursor_pose))
                .size(xr::Extent2Df {
                    width: reticle_size,
                    height: reticle_size,
                });

            layers.push(OverlayLayerItem::Quad(quad));
        }

        layers
    }
}

fn create_cursor_swapchain(
    xr_session: &xr::Session<xr::OpenGlEs>,
    gfx_ctx: &Rc<GraphicsContext>,
) -> xr::Swapchain<xr::OpenGlEs> {
    let mut swapchain = graphics::create_swapchain(
        xr_session,
        gfx_ctx,
        UVec2::splat(CURSOR_TEX_SIZE),
        SDR_FORMAT_GL,
        None,
    );

    let images = swapchain.enumerate_images().unwrap();
    let rgba = generate_reticle_rgba(CURSOR_TEX_SIZE);

    let idx = swapchain.acquire_image().unwrap();
    swapchain.wait_image(xr::Duration::INFINITE).unwrap();
    if let Some(&tex_id) = images.get(idx as usize) {
        upload_rgba8_to_gl_texture(gfx_ctx, tex_id, UVec2::splat(CURSOR_TEX_SIZE), &rgba);
    }
    swapchain.release_image().unwrap();

    swapchain
}

fn generate_reticle_rgba(size: u32) -> Vec<u8> {
    let mut buf = vec![0u8; (size * size * 4) as usize];
    let center = (size as f32 - 1.0) * 0.5;
    let outer_r = size as f32 * 0.42;
    let ring_r = size as f32 * 0.30;
    let inner_r = size as f32 * 0.14;

    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let dist = (dx * dx + dy * dy).sqrt();
            let off = ((y * size + x) * 4) as usize;

            if dist <= inner_r {
                // Bright cyan-white center dot
                buf[off] = 220;
                buf[off + 1] = 250;
                buf[off + 2] = 255;
                buf[off + 3] = 245;
            } else if dist <= ring_r {
                // Dark contrast outline
                buf[off] = 15;
                buf[off + 1] = 20;
                buf[off + 2] = 28;
                buf[off + 3] = 210;
            } else if dist <= outer_r {
                let edge_alpha = ((outer_r - dist) / 2.0).clamp(0.0, 1.0);
                buf[off] = 255;
                buf[off + 1] = 255;
                buf[off + 2] = 255;
                buf[off + 3] = (edge_alpha * 220.0) as u8;
            }
        }
    }
    buf
}
