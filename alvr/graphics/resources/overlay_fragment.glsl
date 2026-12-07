#version 300 es
#extension GL_OES_EGL_image_external_essl3 : enable

precision highp float;

uniform samplerExternalOES tex;
uniform vec2 texel_size;

in vec2 uv;
out vec4 out_color;

vec3 srgb_to_linear(vec3 c) {
    vec3 low = c / 12.92;
    vec3 high = pow((c + vec3(0.055)) / 1.055, vec3(2.4));
    vec3 cutoff = step(vec3(0.04045), c);
    return mix(low, high, cutoff);
}

void main() {
    vec3 center = texture(tex, uv).rgb;

#ifdef ENABLE_CAS_SHARPENING
    // Lightweight 5-tap Contrast Adaptive Sharpening in perceptual sRGB space for non-Meta headsets.
    vec3 n = texture(tex, uv + vec2(0.0, -texel_size.y)).rgb;
    vec3 s = texture(tex, uv + vec2(0.0,  texel_size.y)).rgb;
    vec3 w = texture(tex, uv + vec2(-texel_size.x, 0.0)).rgb;
    vec3 e = texture(tex, uv + vec2( texel_size.x, 0.0)).rgb;

    vec3 mn = min(center, min(min(n, s), min(w, e)));
    vec3 mx = max(center, max(max(n, s), max(w, e)));
    vec3 amp = clamp(min(mn, 1.0 - mx) / max(mx, vec3(1e-4)), 0.0, 1.0);
    float weight = -0.14 * sqrt(max(amp.r, max(amp.g, amp.b)));
    vec3 sharpened = (center + weight * (n + s + w + e)) / (1.0 + 4.0 * weight);
    center = clamp(sharpened, 0.0, 1.0);
#endif

#ifdef ENABLE_SRGB_OUTPUT
    // OpenGL ES 3.2 automatically applies linear -> sRGB encoding on write to GL_SRGB8_ALPHA8.
    // Converting the already-sRGB MediaCodec sample to linear here ensures exact 1:1 sRGB storage,
    // true deep blacks, and linear-accurate mipmap generation.
    center = srgb_to_linear(clamp(center, 0.0, 1.0));
#endif

    out_color = vec4(center, 1.0);
}
