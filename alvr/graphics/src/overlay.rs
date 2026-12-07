use super::{GL_TEXTURE_EXTERNAL_OES, GraphicsContext, ck};
use alvr_common::glam::{IVec2, UVec2};
use glow::{self as gl, HasContext};
use std::{ffi::c_void, num::NonZeroU32, rc::Rc};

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
        fix_limited_range: bool,
        enable_cas_sharpening: bool,
        generate_mipmaps: bool,
    ) -> Self {
        let gl = &context.gl_context;
        context.make_current();

        let mut frag_lines: Vec<&str> = include_str!("../resources/overlay_fragment.glsl")
            .lines()
            .collect();
        let mut defines = String::from("#line 0 1\n");
        if fix_limited_range {
            defines.push_str("#define FIX_LIMITED_RANGE\n");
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

/// Uploads a CPU-rasterized RGBA8 image (e.g. cursor reticle, wrist HUD, notification) into an
/// OpenXR GLES swapchain texture.
pub fn upload_rgba8_to_gl_texture(
    context: &GraphicsContext,
    gl_texture_id: u32,
    size: UVec2,
    rgba_bytes: &[u8],
) {
    let gl = &context.gl_context;
    context.make_current();

    unsafe {
        let tex = gl::NativeTexture(NonZeroU32::new(gl_texture_id).unwrap());
        ck!(gl.bind_texture(gl::TEXTURE_2D, Some(tex)));
        ck!(gl.tex_sub_image_2d(
            gl::TEXTURE_2D,
            0,
            0,
            0,
            size.x as i32,
            size.y as i32,
            gl::RGBA,
            gl::UNSIGNED_BYTE,
            gl::PixelUnpackData::Slice(Some(rgba_bytes)),
        ));
        ck!(gl.bind_texture(gl::TEXTURE_2D, None));
    }
}
