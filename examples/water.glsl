// params.x: seconds. params.y: how far the picture bends, in pixels.
const float TAU = 6.2831853;

vec4 effect(vec2 uv) {
    vec2 wave = vec2(sin(uv.y * 4.0 * TAU + params.x * 2.0), cos(uv.x * 5.0 * TAU + params.x * 1.5));
    vec2 bend = wave * params.y / size;
    float light = sin((uv.x * 1.6 + uv.y + bend.x * 6.0) * 6.0 * TAU + params.x * 1.5);
    vec4 color = picture(uv + bend);
    color.rgb += 0.10 * smoothstep(0.6, 1.0, light) * color.a;
    return color;
}
