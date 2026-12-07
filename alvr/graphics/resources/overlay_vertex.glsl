#version 300 es

out vec2 uv;

void main() {
    vec2 screen_uv = vec2(gl_VertexID & 1, gl_VertexID >> 1);
    gl_Position = vec4((screen_uv - 0.5f) * 2.0f, 0.0f, 1.0f);
    // Flip Y so top-left of decoded video (uv = 0,0) lands at top-left of OpenGL ES OpenXR swapchain.
    uv = vec2(screen_uv.x, 1.0f - screen_uv.y);
}
