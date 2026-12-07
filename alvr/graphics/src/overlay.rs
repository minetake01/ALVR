use super::{GL_TEXTURE_EXTERNAL_OES, GraphicsContext, ck};
use alvr_common::glam::{IVec2, UVec2};
use glow::{self as gl, HasContext};
use std::{ffi::c_void, num::NonZeroU32, rc::Rc};
use wgpu::{
    BindGroup, BindGroupDescriptor, BindGroupEntry, BindGroupLayoutDescriptor,
    BindGroupLayoutEntry, BindingResource, BindingType, Color, ColorTargetState, ColorWrites,
    CommandEncoderDescriptor, Extent3d, FilterMode, FragmentState, LoadOp, Operations, Origin3d,
    PipelineLayoutDescriptor, PrimitiveState, PrimitiveTopology, RenderPassColorAttachment,
    RenderPassDescriptor, RenderPipeline, RenderPipelineDescriptor, SamplerBindingType,
    SamplerDescriptor, ShaderStages, StoreOp, TexelCopyBufferLayout, TexelCopyTextureInfo, Texture,
    TextureAspect, TextureSampleType, TextureView, TextureViewDimension, VertexState, include_wgsl,
};

fn compile_program(
    gl: &gl::Context,
    vertex_source: &str,
    fragment_source: &str,
) -> gl::Program {
    unsafe {
        let vs = ck!(gl.create_shader(gl::VERTEX_SHADER).unwrap());
        ck!(gl.shader_source(vs, vertex_source));
        ck!(gl.compile_shader(vs));
        assert!(
            gl.get_shader_compile_status(vs),
            "Failed to compile overlay vertex shader: {}",
            gl.get_shader_info_log(vs)
        );

        let fs = ck!(gl.create_shader(gl::FRAGMENT_SHADER).unwrap());
        ck!(gl.shader_source(fs, fragment_source));
        ck!(gl.compile_shader(fs));
        assert!(
            gl.get_shader_compile_status(fs),
            "Failed to compile overlay fragment shader: {}",
            gl.get_shader_info_log(fs)
        );

        let program = ck!(gl.create_program().unwrap());
        ck!(gl.attach_shader(program, vs));
        ck!(gl.attach_shader(program, fs));
        ck!(gl.link_program(program));
        assert!(
            gl.get_program_link_status(program),
            "Failed to link overlay shader program: {}",
            gl.get_program_info_log(program)
        );

        ck!(gl.delete_shader(vs));
        ck!(gl.delete_shader(fs));

        program
    }
}

/// Blits decoded Android `AHardwareBuffer` overlay atlas frames directly into a mipmapped OpenXR
/// swapchain, generating mipmaps so `XrCompositionLayerQuad` / `CylinderKHR` text stays sharp and
/// flicker-free across all OpenXR headsets.
pub struct OverlayAtlasRenderer {
    context: Rc<GraphicsContext>,
    program: gl::Program,
    texel_size_uloc: Option<gl::UniformLocation>,
    surface_texture: gl::Texture,
    swapchain_textures: Vec<gl::Texture>,
    framebuffers: Vec<gl::Framebuffer>,
    resolution: IVec2,
    generate_mipmaps: bool,
}

impl OverlayAtlasRenderer {
    pub fn new(
        context: Rc<GraphicsContext>,
        swapchain_texture_ids: Vec<u32>,
        resolution: UVec2,
        is_srgb_target: bool,
        enable_cas_sharpening: bool,
        generate_mipmaps: bool,
    ) -> Self {
        let gl = &context.gl_context;
        context.make_current();

        let mut frag_lines: Vec<&str> = include_str!("../resources/overlay_fragment.glsl")
            .lines()
            .collect();
        let mut defines = String::from("#line 0 1\n");
        if is_srgb_target {
            defines.push_str("#define ENABLE_SRGB_OUTPUT\n");
        }
        if enable_cas_sharpening {
            defines.push_str("#define ENABLE_CAS_SHARPENING\n");
        }
        frag_lines.insert(1, defines.as_str());
        let frag_src = frag_lines.join("\n");

        let program = compile_program(
            gl,
            include_str!("../resources/overlay_vertex.glsl"),
            frag_src.as_str(),
        );

        unsafe {
            let surface_texture = ck!(gl.create_texture().unwrap());
            let mut swapchain_textures = Vec::with_capacity(swapchain_texture_ids.len());
            let mut framebuffers = Vec::with_capacity(swapchain_texture_ids.len());

            for tex_id in swapchain_texture_ids {
                let gl_tex = gl::NativeTexture(NonZeroU32::new(tex_id).unwrap());
                let fbo = ck!(gl.create_framebuffer().unwrap());
                ck!(gl.bind_framebuffer(gl::DRAW_FRAMEBUFFER, Some(fbo)));
                ck!(gl.framebuffer_texture_2d(
                    gl::DRAW_FRAMEBUFFER,
                    gl::COLOR_ATTACHMENT0,
                    gl::TEXTURE_2D,
                    Some(gl_tex),
                    0,
                ));
                swapchain_textures.push(gl_tex);
                framebuffers.push(fbo);
            }

            ck!(gl.bind_framebuffer(gl::FRAMEBUFFER, None));
            let texel_size_uloc = ck!(gl.get_uniform_location(program, "texel_size"));

            Self {
                context,
                program,
                texel_size_uloc,
                surface_texture,
                swapchain_textures,
                framebuffers,
                resolution: resolution.as_ivec2(),
                generate_mipmaps,
            }
        }
    }

    pub fn resolution(&self) -> UVec2 {
        self.resolution.as_uvec2()
    }

    pub fn render(&self, hardware_buffer: *mut c_void, swapchain_index: u32) {
        let Some(&fbo) = self.framebuffers.get(swapchain_index as usize) else {
            return;
        };
        let Some(&dst_tex) = self.swapchain_textures.get(swapchain_index as usize) else {
            return;
        };

        let gl = &self.context.gl_context;
        self.context.make_current();

        unsafe {
            self.context.render_ahardwarebuffer_using_texture(
                hardware_buffer,
                self.surface_texture,
                || {
                    ck!(gl.use_program(Some(self.program)));
                    ck!(gl.viewport(0, 0, self.resolution.x, self.resolution.y));
                    ck!(gl.disable(gl::SCISSOR_TEST));
                    ck!(gl.disable(gl::STENCIL_TEST));
                    ck!(gl.disable(gl::BLEND));

                    ck!(gl.bind_framebuffer(gl::DRAW_FRAMEBUFFER, Some(fbo)));
                    ck!(gl.active_texture(gl::TEXTURE0));
                    ck!(gl.bind_texture(GL_TEXTURE_EXTERNAL_OES, Some(self.surface_texture)));
                    ck!(gl.bind_sampler(0, None));
                    if let Some(uloc) = &self.texel_size_uloc {
                        ck!(gl.uniform_2_f32(
                            Some(uloc),
                            1.0 / self.resolution.x.max(1) as f32,
                            1.0 / self.resolution.y.max(1) as f32,
                        ));
                    }
                    ck!(gl.draw_arrays(gl::TRIANGLE_STRIP, 0, 4));
                    ck!(gl.bind_framebuffer(gl::DRAW_FRAMEBUFFER, None));

                    if self.generate_mipmaps {
                        ck!(gl.bind_texture(gl::TEXTURE_2D, Some(dst_tex)));
                        ck!(gl.generate_mipmap(gl::TEXTURE_2D));
                        ck!(gl.bind_texture(gl::TEXTURE_2D, None));
                    }
                },
            );
        }
    }
}

impl Drop for OverlayAtlasRenderer {
    fn drop(&mut self) {
        let gl = &self.context.gl_context;
        self.context.make_current();

        unsafe {
            ck!(gl.delete_program(self.program));
            ck!(gl.delete_texture(self.surface_texture));
            for fbo in &self.framebuffers {
                ck!(gl.delete_framebuffer(*fbo));
            }
        }
    }
}

/// Shared `wgpu` pipeline that uploads CPU-rasterized RGBA8 UI textures into a staging texture and
/// renders them via `COLOR_ATTACHMENT` into OpenXR swapchain images.
///
/// Rendering through an FBO render pass (rather than calling `glTexSubImage2D` directly on an
/// OpenXR swapchain texture) keeps `wgpu`'s GLES state cache intact and guarantees proper UBWC /
/// tile compression handling on Qualcomm Adreno (Quest) and other mobile XR GPUs.
pub struct OverlayUiRenderer {
    context: Rc<GraphicsContext>,
    pipeline: RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    format: wgpu::TextureFormat,
}

pub struct OverlayUiSurface {
    staging_texture: Texture,
    bind_group: BindGroup,
    render_targets: Vec<TextureView>,
    size: UVec2,
}

impl OverlayUiRenderer {
    pub fn new(context: Rc<GraphicsContext>, swapchain_gl_format: u32) -> Self {
        let device = &context.device;
        let format = super::gl_format_to_wgpu(swapchain_gl_format);

        let bind_group_layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("overlay_ui_bgl"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let shader = device.create_shader_module(include_wgsl!("../resources/overlay_ui.wgsl"));
        let pipeline = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("overlay_ui_pipeline"),
            layout: Some(&device.create_pipeline_layout(&PipelineLayoutDescriptor {
                label: Some("overlay_ui_layout"),
                bind_group_layouts: &[Some(&bind_group_layout)],
                immediate_size: 0,
            })),
            vertex: VertexState {
                module: &shader,
                entry_point: Some("vertex_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: PrimitiveState {
                topology: PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some("fragment_main"),
                compilation_options: Default::default(),
                targets: &[Some(ColorTargetState {
                    format,
                    blend: None,
                    write_mask: ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("overlay_ui_sampler"),
            mag_filter: FilterMode::Nearest,
            min_filter: FilterMode::Nearest,
            ..Default::default()
        });

        Self {
            context,
            pipeline,
            bind_group_layout,
            sampler,
            format,
        }
    }

    pub fn create_surface(&self, swapchain_textures: &[u32], size: UVec2) -> OverlayUiSurface {
        let device = &self.context.device;
        let staging_texture = super::create_texture(device, size, self.format);
        let staging_view = staging_texture.create_view(&Default::default());

        let bind_group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("overlay_ui_bg"),
            layout: &self.bind_group_layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(&staging_view),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::Sampler(&self.sampler),
                },
            ],
        });

        let render_targets =
            super::create_gl_swapchain(device, swapchain_textures, size, self.format);

        OverlayUiSurface {
            staging_texture,
            bind_group,
            render_targets,
            size,
        }
    }
}

pub struct UiRectPatch<'a> {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub rgba: &'a [u8],
}

/// Opaque batched GPU command encoder for recording multiple overlay UI uploads in a single submit.
pub struct OverlayUiBatch(wgpu::CommandEncoder);

impl OverlayUiRenderer {
    pub fn begin_batch(&self) -> OverlayUiBatch {
        OverlayUiBatch(
            self.context
                .device
                .create_command_encoder(&CommandEncoderDescriptor {
                    label: Some("overlay_ui_batch_encoder"),
                }),
        )
    }

    pub fn submit_batch(&self, batch: OverlayUiBatch) {
        self.context.queue.submit(Some(batch.0.finish()));
    }

    pub fn record_full_upload(
        &self,
        batch: &mut OverlayUiBatch,
        surface: &OverlayUiSurface,
        rgba_bytes: &[u8],
        swapchain_index: u32,
    ) {
        let expected_len = (surface.size.x as usize) * (surface.size.y as usize) * 4;
        assert_eq!(
            rgba_bytes.len(),
            expected_len,
            "overlay UI RGBA buffer size mismatch for {}x{}",
            surface.size.x,
            surface.size.y
        );

        let Some(target_view) = surface.render_targets.get(swapchain_index as usize) else {
            return;
        };

        self.context.queue.write_texture(
            TexelCopyTextureInfo {
                texture: &surface.staging_texture,
                mip_level: 0,
                origin: Origin3d::ZERO,
                aspect: TextureAspect::All,
            },
            rgba_bytes,
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(surface.size.x * 4),
                rows_per_image: Some(surface.size.y),
            },
            Extent3d {
                width: surface.size.x,
                height: surface.size.y,
                depth_or_array_layers: 1,
            },
        );

        self.record_blit(&mut batch.0, surface, target_view);
    }

    /// Uploads only dirty sub-rectangles into the persistent staging texture (reducing CPU->GPU
    /// bandwidth by >50x during keyboard hover) and blits to the target swapchain image.
    pub fn record_patch_upload(
        &self,
        batch: &mut OverlayUiBatch,
        surface: &OverlayUiSurface,
        patches: &[UiRectPatch<'_>],
        swapchain_index: u32,
    ) {
        let Some(target_view) = surface.render_targets.get(swapchain_index as usize) else {
            return;
        };

        for p in patches {
            if p.width == 0 || p.height == 0 {
                continue;
            }
            debug_assert!(p.x + p.width <= surface.size.x && p.y + p.height <= surface.size.y);
            debug_assert_eq!(p.rgba.len(), (p.width * p.height * 4) as usize);
            self.context.queue.write_texture(
                TexelCopyTextureInfo {
                    texture: &surface.staging_texture,
                    mip_level: 0,
                    origin: Origin3d {
                        x: p.x,
                        y: p.y,
                        z: 0,
                    },
                    aspect: TextureAspect::All,
                },
                p.rgba,
                TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(p.width * 4),
                    rows_per_image: Some(p.height),
                },
                Extent3d {
                    width: p.width,
                    height: p.height,
                    depth_or_array_layers: 1,
                },
            );
        }

        self.record_blit(&mut batch.0, surface, target_view);
    }

    fn record_blit(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        surface: &OverlayUiSurface,
        target_view: &TextureView,
    ) {
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("overlay_ui_pass"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: target_view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(Color::TRANSPARENT),
                    store: StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &surface.bind_group, &[]);
        pass.draw(0..4, 0..1);
    }

    pub fn upload_and_render(
        &self,
        surface: &OverlayUiSurface,
        rgba_bytes: &[u8],
        swapchain_index: u32,
    ) {
        let mut encoder = self.begin_batch();
        self.record_full_upload(&mut encoder, surface, rgba_bytes, swapchain_index);
        self.submit_batch(encoder);
    }
}

impl OverlayUiSurface {
    pub fn size(&self) -> UVec2 {
        self.size
    }
}
