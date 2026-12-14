#version 330 core
// Each sample is a sum of broad currents and narrow eddies. Warping the
// coordinates first lets a filament wind around a neighbouring current.
uniform float seconds;
out vec2 flow;

vec2 turn(vec2 uv, vec2 origin, float radius, float angle) {
    vec2 d = (uv - origin) * vec2(1.5, 1.);
    float theta = angle * exp(-dot(d, d) / (radius * radius));
    float c = cos(theta), s = sin(theta);
    return origin + mat2(c, s, -s, c) * d / vec2(1.5, 1.);
}
vec2 stream(vec2 p, vec2 axis, vec2 width, float strength) {
    vec2 q = (p - axis) / width;
    return vec2(-q.y, q.x) * (strength * exp(-dot(q, q)));
}
void main() {
    float t = seconds;
    vec2 uv = gl_FragCoord.xy / vec2(384., 248.);
    vec2 a = vec2(.32 + .17 * sin(.32*t), .61 + .21 * cos(.49*t));
    vec2 b = vec2(.69 + .14 * cos(.45*t), .38 + .23 * sin(.37*t));
    vec2 p = turn(uv, a, .32, 2.9 + 1.2 * sin(.53*t));
    p = turn(p, b, .41, -3.2 + 1.1 * cos(.61*t));
    p.y += .026 * sin(15. * p.x + .8*t);
    flow = stream(p, a, vec2(.23,.13), 1.18)
         - stream(p, b, vec2(.26,.16), .82)
         + stream(p, mix(a,b,.38), vec2(.21,.042), .94)
         + stream(p, vec2(.5,.5), vec2(.58,.64), .18);
}
