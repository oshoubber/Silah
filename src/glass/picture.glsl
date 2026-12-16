#version 330 core
uniform sampler2D picture;
uniform sampler2D peer;
uniform vec4 peerUv;
uniform float seam;
uniform vec4 rect, uv;
uniform vec3 factors;
out vec4 color;

vec4 adjusted(sampler2D source, vec2 at) {
    if (any(lessThan(at,vec2(0.0))) || any(greaterThan(at,vec2(1.0)))) return vec4(0.0);
    vec4 pixel = texture(source, at);
    // egui stores premultiplied gamma-space colors. Match media/picture.rs.
    vec3 rgb = pixel.rgb / max(pixel.a, 0.00001);
    float y = dot(rgb, vec3(0.299, 0.587, 0.114));
    float chroma = max(abs(rgb.b - y) / 0.886, abs(rgb.r - y) / 0.701);
    float scale = factors.y * (1.0 + factors.x * (1.0 - min(chroma, 1.0)));
    float light = clamp((y - 0.5) * factors.z + 0.5, 0.0, 1.0);
    return vec4(clamp(light + (rgb - y) * scale, 0.0, 1.0) * pixel.a, pixel.a);
}

void main() {
    vec2 coord = (gl_FragCoord.xy - rect.xy) / rect.zw;
    color = adjusted(picture, uv.xy + coord * uv.zw);
    float d = seam > 0.0 ? (1.0 - coord.x) * 1504.0 : coord.x * 784.0;
    if (d < abs(seam)) {
        float x = seam > 0.0 ? d / 784.0 : 1.0 - d / 1504.0;
        vec4 other = adjusted(peer, peerUv.xy + vec2(x, coord.y) * peerUv.zw);
        color = mix(color, other, 0.5 * (1.0 - smoothstep(0.0, abs(seam), d)));
    }
}
