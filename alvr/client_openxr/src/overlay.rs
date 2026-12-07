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
    GraphicsContext, OverlayAtlasRenderer, OverlayUiRenderer, OverlayUiSurface,
};
use alvr_overlay_client::{
    OverlayManager, RenderOverlayPanel, RenderUiSurface, UiSurfaceKind, cylinder_central_angle,
    cylinder_layer_pose, laser_beam_quad_pose,
    ui_widgets::{
        GLOBAL_SETTINGS_TEX_H, GLOBAL_SETTINGS_TEX_W, KEYBOARD_TEX_H, KEYBOARD_TEX_W,
        METRICS_TEX_H, METRICS_TEX_W, NOTIF_TEX_H, NOTIF_TEX_W, PICKER_TEX_H, PICKER_TEX_W,
        SETTINGS_TEX_H, SETTINGS_TEX_W, TOOLBAR_TEX_H, TOOLBAR_TEX_W, WRIST_MENU_TEX_H,
        WRIST_MENU_TEX_W, WRIST_TEX_H, WRIST_TEX_W,
    },
};
use alvr_overlay_protocol::{OverlayDecoderConfig, OverlayServerPacket, OverlayShape};
use alvr_session::MediacodecProperty;
use alvr_system_info::Platform;
use openxr as xr;
use std::{
    collections::HashMap,
    ptr,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

const CURSOR_TEX_SIZE: u32 = 64;
const BEAM_TEX_SIZE: u32 = 16;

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

struct UiSwapchainSlot {
    swapchain: xr::Swapchain<xr::OpenGlEs>,
    surface: OverlayUiSurface,
    has_uploaded: bool,
}

impl UiSwapchainSlot {
    fn new(
        xr_session: &xr::Session<xr::OpenGlEs>,
        gfx_ctx: &Rc<GraphicsContext>,
        ui_renderer: &OverlayUiRenderer,
        size: UVec2,
        format: u32,
    ) -> Self {
        let swapchain = graphics::create_swapchain(xr_session, gfx_ctx, size, format, None);
        let images = swapchain.enumerate_images().unwrap();
        let surface = ui_renderer.create_surface(&images, size);
        Self {
            swapchain,
            surface,
            has_uploaded: false,
        }
    }

    fn upload(&mut self, ui_renderer: &OverlayUiRenderer, rgba: &[u8]) {
        let idx = self.swapchain.acquire_image().unwrap();
        self.swapchain.wait_image(xr::Duration::INFINITE).unwrap();
        ui_renderer.upload_and_render(&self.surface, rgba, idx);
        self.has_uploaded = true;
        self.swapchain.release_image().unwrap();
    }
}

/// Manages the dedicated 2nd `MediaCodec` decoder, sRGB mipmapped atlas OpenXR swapchain,
/// client-rendered overlay UI Quads (wrist watch, floating toolbar, source picker, virtual keyboard
/// with Japanese IME bar, Windows toast notifications), 3D laser beam + reticle, and OpenXR
/// `Quad` / `CylinderKHR` submission.
pub struct OpenXrOverlayPipeline {
    xr_session: xr::Session<xr::OpenGlEs>,
    gfx_ctx: Rc<GraphicsContext>,
    ui_swapchain_format: u32,
    manager: Arc<Mutex<OverlayManager>>,
    decoder: Option<(VideoDecoderConfig, VideoDecoderSource)>,
    decoder_options: Vec<(String, MediacodecProperty)>,
    force_software_decoder: bool,
    atlas_swapchain: Option<xr::Swapchain<xr::OpenGlEs>>,
    atlas_renderer: Option<OverlayAtlasRenderer>,
    atlas_resolution: UVec2,
    has_decoded_frame: bool,
    cursor_swapchain: xr::Swapchain<xr::OpenGlEs>,
    beam_swapchain: xr::Swapchain<xr::OpenGlEs>,
    ui_renderer: OverlayUiRenderer,
    ui_slots: HashMap<UiSurfaceKind, UiSwapchainSlot>,
    supports_cylinder: bool,
    supports_color_scale: bool,
    layer_settings: Option<Box<xr::sys::CompositionLayerSettingsFB>>,
    cached_panels: Vec<RenderOverlayPanel>,
    panel_color_scales: Vec<xr::sys::CompositionLayerColorScaleBiasKHR>,
    ui_color_scales: Vec<xr::sys::CompositionLayerColorScaleBiasKHR>,
    last_battery_poll: Instant,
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
        let supports_color_scale = exts.khr_composition_layer_color_scale_bias.is_some();

        // Use sRGB swapchain format (GL_SRGB8_ALPHA8 when supported) so desktop colors and dark
        // glass UI panels have accurate gamma and deep blacks without double-gamma washout.
        let ui_swapchain_format = graphics::swapchain_format(&gfx_ctx, &xr_session, false);

        // Quest 2 (Snapdragon XR2 Gen 1) gets conservative 2560x1440@45fps defaults to preserve
        // main 90Hz VR VPU headroom; newer headsets default to 2560x1440@60fps.
        let (max_atlas_res, max_fps) = match platform {
            Platform::Quest1 => (UVec2::new(1920, 1080), 30),
            Platform::Quest2 | Platform::PicoNeo3 => (UVec2::new(2560, 1440), 45),
            _ => (UVec2::new(2560, 1440), 60),
        };

        let layer_settings = supports_layer_settings.then(|| {
            Box::new(xr::sys::CompositionLayerSettingsFB {
                ty: xr::StructureType::COMPOSITION_LAYER_SETTINGS_FB,
                next: ptr::null(),
                layer_flags: xr::CompositionLayerSettingsFlagsFB::QUALITY_SUPER_SAMPLING
                    | xr::CompositionLayerSettingsFlagsFB::QUALITY_SHARPENING,
            })
        });

        let ui_renderer = OverlayUiRenderer::new(Rc::clone(&gfx_ctx), ui_swapchain_format);

        let cursor_swapchain = create_static_quad_swapchain(
            &xr_session,
            &gfx_ctx,
            &ui_renderer,
            CURSOR_TEX_SIZE,
            ui_swapchain_format,
            &generate_reticle_rgba(CURSOR_TEX_SIZE),
        );
        let beam_swapchain = create_static_quad_swapchain(
            &xr_session,
            &gfx_ctx,
            &ui_renderer,
            BEAM_TEX_SIZE,
            ui_swapchain_format,
            &generate_beam_rgba(BEAM_TEX_SIZE),
        );

        let mut ui_slots = HashMap::new();
        ui_slots.insert(
            UiSurfaceKind::Toolbar,
            UiSwapchainSlot::new(
                &xr_session,
                &gfx_ctx,
                &ui_renderer,
                UVec2::new(TOOLBAR_TEX_W, TOOLBAR_TEX_H),
                ui_swapchain_format,
            ),
        );
        ui_slots.insert(
            UiSurfaceKind::PanelSettings,
            UiSwapchainSlot::new(
                &xr_session,
                &gfx_ctx,
                &ui_renderer,
                UVec2::new(SETTINGS_TEX_W, SETTINGS_TEX_H),
                ui_swapchain_format,
            ),
        );
        ui_slots.insert(
            UiSurfaceKind::WristWatch,
            UiSwapchainSlot::new(
                &xr_session,
                &gfx_ctx,
                &ui_renderer,
                UVec2::new(WRIST_TEX_W, WRIST_TEX_H),
                ui_swapchain_format,
            ),
        );
        ui_slots.insert(
            UiSurfaceKind::WristMenu,
            UiSwapchainSlot::new(
                &xr_session,
                &gfx_ctx,
                &ui_renderer,
                UVec2::new(WRIST_MENU_TEX_W, WRIST_MENU_TEX_H),
                ui_swapchain_format,
            ),
        );
        ui_slots.insert(
            UiSurfaceKind::SourcePicker,
            UiSwapchainSlot::new(
                &xr_session,
                &gfx_ctx,
                &ui_renderer,
                UVec2::new(PICKER_TEX_W, PICKER_TEX_H),
                ui_swapchain_format,
            ),
        );
        ui_slots.insert(
            UiSurfaceKind::Keyboard,
            UiSwapchainSlot::new(
                &xr_session,
                &gfx_ctx,
                &ui_renderer,
                UVec2::new(KEYBOARD_TEX_W, KEYBOARD_TEX_H),
                ui_swapchain_format,
            ),
        );
        ui_slots.insert(
            UiSurfaceKind::Metrics,
            UiSwapchainSlot::new(
                &xr_session,
                &gfx_ctx,
                &ui_renderer,
                UVec2::new(METRICS_TEX_W, METRICS_TEX_H),
                ui_swapchain_format,
            ),
        );
        ui_slots.insert(
            UiSurfaceKind::GlobalSettings,
            UiSwapchainSlot::new(
                &xr_session,
                &gfx_ctx,
                &ui_renderer,
                UVec2::new(GLOBAL_SETTINGS_TEX_W, GLOBAL_SETTINGS_TEX_H),
                ui_swapchain_format,
            ),
        );
        ui_slots.insert(
            UiSurfaceKind::Notification,
            UiSwapchainSlot::new(
                &xr_session,
                &gfx_ctx,
                &ui_renderer,
                UVec2::new(NOTIF_TEX_W, NOTIF_TEX_H),
                ui_swapchain_format,
            ),
        );

        let storage_dir = Some(alvr_client_core::config_dir());
        let manager = Arc::new(Mutex::new(OverlayManager::new(
            supports_cylinder,
            max_atlas_res,
            max_fps,
            storage_dir,
        )));

        Self {
            xr_session,
            gfx_ctx,
            ui_swapchain_format,
            manager,
            decoder: None,
            decoder_options,
            force_software_decoder,
            atlas_swapchain: None,
            atlas_renderer: None,
            atlas_resolution: UVec2::ZERO,
            has_decoded_frame: false,
            cursor_swapchain,
            beam_swapchain,
            ui_renderer,
            ui_slots,
            supports_cylinder,
            supports_color_scale,
            layer_settings,
            cached_panels: Vec::with_capacity(4),
            panel_color_scales: Vec::with_capacity(4),
            ui_color_scales: Vec::with_capacity(10),
            last_battery_poll: Instant::now() - Duration::from_secs(10),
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
            let format = self.ui_swapchain_format;
            let is_srgb = format == alvr_graphics::SRGB_FORMAT_GL;

            let swapchain = graphics::create_swapchain_with_mips(
                &self.xr_session,
                &self.gfx_ctx,
                cfg.atlas_resolution,
                format,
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

            let renderer = OverlayAtlasRenderer::new(
                Rc::clone(&self.gfx_ctx),
                tex_ids,
                cfg.atlas_resolution,
                is_srgb,
                enable_cas,
                mip_count > 1,
            );

            self.atlas_swapchain = Some(swapchain);
            self.atlas_renderer = Some(renderer);
            self.atlas_resolution = cfg.atlas_resolution;
            self.has_decoded_frame = false;
        }
    }

    /// Non-blocking update of decoded desktop atlas frame + dirty client UI swapchains.
    pub fn update_frame(
        &mut self,
        head_pose: Pose,
        left_wrist: Option<Pose>,
        right_wrist: Option<Pose>,
    ) -> Vec<RenderUiSurface> {
        #[cfg(target_os = "android")]
        if self.last_battery_poll.elapsed() >= Duration::from_secs(5) {
            let (gauge, _) = alvr_system_info::get_battery_status();
            self.manager
                .lock()
                .set_hmd_battery((gauge * 100.0).round().clamp(0.0, 100.0) as u8);
            self.last_battery_poll = Instant::now();
        }
        #[cfg(not(target_os = "android"))]
        let _ = &mut self.last_battery_poll;

        if let Some((_, source)) = &mut self.decoder
            && let Some((_ts, buffer_ptr)) = source.get_frame()
            && !buffer_ptr.is_null()
            && let (Some(swapchain), Some(renderer)) =
                (&mut self.atlas_swapchain, &self.atlas_renderer)
        {
            let idx = swapchain.acquire_image().unwrap();
            swapchain.wait_image(xr::Duration::INFINITE).unwrap();
            renderer.render(buffer_ptr, idx);
            swapchain.release_image().unwrap();
            self.has_decoded_frame = true;
        }

        let (panels_snapshot, ui_surfaces) = {
            let mut mgr = self.manager.lock();
            let panels = mgr.render_panels(head_pose, left_wrist, right_wrist);
            let surfaces = mgr.render_ui_surfaces(head_pose, left_wrist, right_wrist);
            (panels, surfaces)
        };

        let settings_ptr: *const std::ffi::c_void = self
            .layer_settings
            .as_deref()
            .map_or(ptr::null(), |s| ptr::from_ref(s).cast());
        self.cached_panels = panels_snapshot;
        self.panel_color_scales.clear();
        for panel in &self.cached_panels {
            self.panel_color_scales
                .push(xr::sys::CompositionLayerColorScaleBiasKHR {
                    ty: xr::StructureType::COMPOSITION_LAYER_COLOR_SCALE_BIAS_KHR,
                    next: settings_ptr,
                    color_scale: xr::Color4f {
                        r: panel.brightness,
                        g: panel.brightness,
                        b: panel.brightness,
                        a: panel.opacity,
                    },
                    color_bias: xr::Color4f {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: 0.0,
                    },
                });
        }

        self.ui_color_scales.clear();
        for surf in &ui_surfaces {
            self.ui_color_scales
                .push(xr::sys::CompositionLayerColorScaleBiasKHR {
                    ty: xr::StructureType::COMPOSITION_LAYER_COLOR_SCALE_BIAS_KHR,
                    next: settings_ptr,
                    color_scale: xr::Color4f {
                        r: 1.0,
                        g: 1.0,
                        b: 1.0,
                        a: surf.opacity,
                    },
                    color_bias: xr::Color4f {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: 0.0,
                    },
                });
            if let Some(rgba) = &surf.updated_rgba
                && let Some(slot) = self.ui_slots.get_mut(&surf.kind)
            {
                slot.upload(&self.ui_renderer, rgba);
            }
        }

        ui_surfaces
    }

    /// Builds OpenXR desktop `Quad`/`CylinderKHR` layers + animated client UI Quads + 3D laser beams.
    pub fn build_layers<'a>(
        &'a self,
        stage_space: &'a xr::Space,
        head_pose: Pose,
        _left_wrist: Option<Pose>,
        _right_wrist: Option<Pose>,
        ui_surfaces: &[RenderUiSurface],
    ) -> Vec<OverlayLayerItem<'a>> {
        let lasers = self.manager.lock().active_lasers();
        let panels = &self.cached_panels;

        let mut layers = Vec::with_capacity(panels.len() + ui_surfaces.len() + 4);

        // 1. Desktop / Window overlay panels
        if self.has_decoded_frame
            && let Some(atlas_swapchain) = &self.atlas_swapchain
        {
            let atlas_h = self.atlas_resolution.y as i32;

            for (panel_idx, panel) in panels.iter().enumerate() {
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

                let use_color_scale = self.supports_color_scale
                    && (panel.opacity < 0.99 || panel.brightness < 0.99);
                let flags = if self.supports_color_scale && panel.opacity < 0.99 {
                    xr::CompositionLayerFlags::BLEND_TEXTURE_SOURCE_ALPHA
                        | xr::CompositionLayerFlags::UNPREMULTIPLIED_ALPHA
                } else {
                    xr::CompositionLayerFlags::EMPTY
                };

                let next_ptr: *const std::ffi::c_void = if use_color_scale
                    && let Some(scale) = self.panel_color_scales.get(panel_idx)
                {
                    ptr::from_ref(scale).cast()
                } else if let Some(settings) = self.layer_settings.as_deref() {
                    ptr::from_ref(settings).cast()
                } else {
                    ptr::null()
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

                        let cyl = if !next_ptr.is_null() {
                            unsafe {
                                xr::CompositionLayerCylinderKHR::from_raw(
                                    xr::sys::CompositionLayerCylinderKHR {
                                        next: next_ptr,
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

                        let quad = if !next_ptr.is_null() {
                            unsafe {
                                xr::CompositionLayerQuad::from_raw(xr::sys::CompositionLayerQuad {
                                    next: next_ptr,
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
        }

        // 2. Client-rendered overlay UI Quads (GPU-composited origin-aware fade + scale)
        for (ui_idx, surf) in ui_surfaces.iter().enumerate() {
            let Some(slot) = self.ui_slots.get(&surf.kind) else {
                continue;
            };
            if !slot.has_uploaded || surf.opacity <= 0.005 {
                continue;
            }
            let rect = xr::Rect2Di {
                offset: xr::Offset2Di { x: 0, y: 0 },
                extent: xr::Extent2Di {
                    width: surf.texture_size.x as i32,
                    height: surf.texture_size.y as i32,
                },
            };
            let quad = xr::CompositionLayerQuad::new()
                .layer_flags(
                    xr::CompositionLayerFlags::BLEND_TEXTURE_SOURCE_ALPHA
                        | xr::CompositionLayerFlags::UNPREMULTIPLIED_ALPHA,
                )
                .space(stage_space)
                .eye_visibility(xr::EyeVisibility::BOTH)
                .sub_image(
                    xr::SwapchainSubImage::new()
                        .swapchain(&slot.swapchain)
                        .image_array_index(0)
                        .image_rect(rect),
                )
                .pose(crate::to_xr_pose(surf.pose))
                .size(xr::Extent2Df {
                    width: surf.size_meters.x,
                    height: surf.size_meters.y,
                });

            let next_ptr: *const std::ffi::c_void = if self.supports_color_scale
                && surf.opacity < 0.995
                && let Some(scale) = self.ui_color_scales.get(ui_idx)
            {
                ptr::from_ref(scale).cast()
            } else if let Some(settings) = self.layer_settings.as_deref() {
                ptr::from_ref(settings).cast()
            } else {
                ptr::null()
            };

            let quad = if !next_ptr.is_null() {
                unsafe {
                    xr::CompositionLayerQuad::from_raw(xr::sys::CompositionLayerQuad {
                        next: next_ptr,
                        ..quad.into_raw()
                    })
                }
            } else {
                quad
            };

            layers.push(OverlayLayerItem::Quad(quad));
        }

        // 3. 3D glowing laser beam + surface reticle Quads
        let beam_rect = xr::Rect2Di {
            offset: xr::Offset2Di { x: 0, y: 0 },
            extent: xr::Extent2Di {
                width: BEAM_TEX_SIZE as i32,
                height: BEAM_TEX_SIZE as i32,
            },
        };
        let cursor_rect = xr::Rect2Di {
            offset: xr::Offset2Di { x: 0, y: 0 },
            extent: xr::Extent2Di {
                width: CURSOR_TEX_SIZE as i32,
                height: CURSOR_TEX_SIZE as i32,
            },
        };

        for laser in lasers.into_iter().flatten() {
            if let Some((beam_pose, beam_len)) =
                laser_beam_quad_pose(laser.origin, laser.target, head_pose.position)
            {
                let beam_width = 0.0018 + laser.press_t * 0.0009;
                let beam_quad = xr::CompositionLayerQuad::new()
                    .layer_flags(
                        xr::CompositionLayerFlags::BLEND_TEXTURE_SOURCE_ALPHA
                            | xr::CompositionLayerFlags::UNPREMULTIPLIED_ALPHA,
                    )
                    .space(stage_space)
                    .eye_visibility(xr::EyeVisibility::BOTH)
                    .sub_image(
                        xr::SwapchainSubImage::new()
                            .swapchain(&self.beam_swapchain)
                            .image_array_index(0)
                            .image_rect(beam_rect),
                    )
                    .pose(crate::to_xr_pose(beam_pose))
                    .size(xr::Extent2Df {
                        width: beam_width,
                        height: beam_len,
                    });
                layers.push(OverlayLayerItem::Quad(beam_quad));
            }

            let to_viewer = (head_pose.position - laser.target).normalize_or_zero();
            let cursor_pos = laser.target + to_viewer * 0.003;
            let yaw = to_viewer.x.atan2(to_viewer.z);
            let cursor_pose = Pose {
                orientation: Quat::from_rotation_y(yaw),
                position: cursor_pos,
            };
            // Tactile 110ms ease-out contraction on press (12.5 mm -> 9.0 mm)
            let reticle_size = 0.0125 - laser.press_t * 0.0035;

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

fn create_static_quad_swapchain(
    xr_session: &xr::Session<xr::OpenGlEs>,
    gfx_ctx: &Rc<GraphicsContext>,
    ui_renderer: &OverlayUiRenderer,
    size: u32,
    format: u32,
    rgba: &[u8],
) -> xr::Swapchain<xr::OpenGlEs> {
    let mut swapchain =
        graphics::create_swapchain(xr_session, gfx_ctx, UVec2::splat(size), format, None);
    let images = swapchain.enumerate_images().unwrap();
    let surface = ui_renderer.create_surface(&images, UVec2::splat(size));
    let idx = swapchain.acquire_image().unwrap();
    swapchain.wait_image(xr::Duration::INFINITE).unwrap();
    ui_renderer.upload_and_render(&surface, rgba, idx);
    swapchain.release_image().unwrap();
    swapchain
}

fn generate_beam_rgba(size: u32) -> Vec<u8> {
    let mut buf = vec![0u8; (size * size * 4) as usize];
    let center = (size as f32 - 1.0) * 0.5;
    for y in 0..size {
        for x in 0..size {
            let dx = ((x as f32 - center) / center.max(1.0)).abs();
            let alpha = (1.0 - dx * dx).clamp(0.0, 1.0);
            let off = ((y * size + x) * 4) as usize;
            // Optical Slate frost-white beam with subtle indigo tint
            buf[off] = 224;
            buf[off + 1] = 234;
            buf[off + 2] = 252;
            buf[off + 3] = (alpha * 205.0) as u8;
        }
    }
    buf
}

fn generate_reticle_rgba(size: u32) -> Vec<u8> {
    let mut buf = vec![0u8; (size * size * 4) as usize];
    let center = (size as f32 - 1.0) * 0.5;
    let outer_r = size as f32 * 0.42;
    let core_r = size as f32 * 0.28;

    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - center;
            let dy = y as f32 - center;
            let dist = (dx * dx + dy * dy).sqrt();
            let off = ((y * size + x) * 4) as usize;

            if dist <= core_r {
                buf[off] = 244;
                buf[off + 1] = 248;
                buf[off + 2] = 255;
                buf[off + 3] = 252;
            } else if dist <= outer_r {
                let edge_alpha = ((outer_r - dist) / (outer_r - core_r).max(1.0)).clamp(0.0, 1.0);
                buf[off] = 17;
                buf[off + 1] = 19;
                buf[off + 2] = 24;
                buf[off + 3] = (edge_alpha * 225.0) as u8;
            }
        }
    }
    buf
}
