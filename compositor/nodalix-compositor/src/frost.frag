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

// Separable Gaussian, sigma 4.5 at quarter resolution. Adjacent taps share
// one linear sample. The fixed kernel is normalized once, outside the shader.
vec4 pairAt(float distanceInTexels) {
    vec2 delta = axis * distanceInTexels;
    return texture2D(tex, clamp(v_coords - delta, 0.0, 1.0)) +
           texture2D(tex, clamp(v_coords + delta, 0.0, 1.0));
}

void main() {
    vec4 result = texture2D(tex, v_coords) * 0.0891331617;
    result += pairAt(1.4814899444) * 0.1677099417;
    result += pairAt(3.4568973722) * 0.1314157817;
    result += pairAt(5.4325131275) * 0.0847228348;
    result += pairAt(7.4084515301) * 0.0449372271;
    result += pairAt(9.3848208080) * 0.0196086959;
    result += pairAt(11.3617212449) * 0.0070389380;
#ifdef NO_ALPHA
    result.a = 1.0;
#endif
#ifdef DEBUG_FLAGS
    result.rgb = mix(result.rgb, vec3(0.0, 0.8, 0.2) * result.a, tint * 0.2);
#endif
    gl_FragColor = result * alpha;
}
