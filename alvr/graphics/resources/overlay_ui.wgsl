@group(0) @binding(0) var ui_texture: texture_2d<f32>;
@group(0) @binding(1) var ui_sampler: sampler;

struct VertexOutput {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn vertex_main(@builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    var result: VertexOutput;
    result.uv = vec2f(f32(vertex_index & 1u), f32(vertex_index >> 1u));
    // Matches ALVR's GLES wgpu offscreen convention (see projection_from_fov / lobby_quad.wgsl):
    // clip y = -1 maps to the top of the OpenXR swapchain texture, y = +1 to the bottom.
    result.position = vec4f(result.uv.x * 2.0 - 1.0, result.uv.y * 2.0 - 1.0, 0.0, 1.0);
    return result;
}

@fragment
fn fragment_main(@location(0) uv: vec2f) -> @location(0) vec4f {
    return textureSample(ui_texture, ui_sampler, uv);
}
