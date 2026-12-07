#version 300 es
#extension GL_OES_EGL_image_external_essl3 : enable

precision highp float;

uniform samplerExternalOES tex;
uniform vec2 texel_size;

const float LIMITED_MIN = 16.0 / 255.0;
const float LIMITED_MAX = 235.0 / 255.0;

in vec2 uv;
out vec4 out_color;

vec3 sample_corrected(vec2 coord) {
    vec3 color = texture(tex, coord).rgb;
#ifdef FIX_LIMITED_RANGE
    color = LIMITED_MIN + ((LIMITED_MAX - LIMITED_MIN) * color);
#endif
    return color;
}

void main() {
    vec3 center = sample_corrected(uv);

#ifdef ENABLE_CAS_SHARPENING
    // Lightweight 5-tap Contrast Adaptive Sharpening for crisp desktop fonts on non-Meta headsets.
    vec3 n = sample_corrected(uv + vec2(0.0, -texel_size.y));
    vec3 s = sample_corrected(uv + vec2(0.0,  texel_size.y));
    vec3 w = sample_corrected(uv + vec2(-texel_size.x, 0.0));
    vec3 e = sample_corrected(uv + vec2( texel_size.x, 0.0));

    vec3 mn = min(center, min(min(n, s), min(w, e)));
    vec3 mx = max(center, max(max(n, s), max(w, e)));
    vec3 amp = clamp(min(mn, 1.0 - mx) / max(mx, vec3(1e-4)), 0.0, 1.0);
    float weight = -0.14 * sqrt(max(amp.r, max(amp.g, amp.b)));
    vec3 sharpened = (center + weight * (n + s + w + e)) / (1.0 + 4.0 * weight);
    center = clamp(sharpened, 0.0, 1.0);
#endif

    out_color = vec4(center, 1.0);
}
