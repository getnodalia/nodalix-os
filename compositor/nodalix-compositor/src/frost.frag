#version 100
//_DEFINES_
#ifdef EXTERNAL
#extension GL_OES_EGL_image_external : require
#endif
precision highp float;
#ifdef EXTERNAL
uniform samplerExternalOES tex;
#else
uniform sampler2D tex;
#endif
uniform float alpha;
uniform vec2 axis;
varying vec2 v_coords;
#ifdef DEBUG_FLAGS
uniform float tint;
#endif

// Separable Gaussian. Pair adjacent texels using the linear sampler. The kernel
// covers 49 logical points on either side at the quarter-resolution working size.
void main() {
    vec4 sum = texture2D(tex, v_coords);
    float weight = 1.0;
    for (int i = 1; i < 13; i += 2) {
        float a = float(i);
        float b = a + 1.0;
        float wa = exp(-a * a / 40.5);
        float wb = exp(-b * b / 40.5);
        vec2 delta = axis * (a + wb / (wa + wb));
        sum += (texture2D(tex, clamp(v_coords - delta, 0.0, 1.0)) +
                texture2D(tex, clamp(v_coords + delta, 0.0, 1.0))) * (wa + wb);
        weight += 2.0 * (wa + wb);
    }
    vec4 result = sum / weight;
#ifdef NO_ALPHA
    result.a = 1.0;
#endif
#ifdef DEBUG_FLAGS
    result.rgb = mix(result.rgb, vec3(0.0, 0.8, 0.2) * result.a, tint * 0.2);
#endif
    gl_FragColor = result * alpha;
}
