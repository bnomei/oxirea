// Each ink has its own screen angle. Vary dot size with ink coverage.
float dots(vec2 p, vec2 axis, float amount) {
    vec2 q = vec2(dot(p, axis), dot(p, vec2(-axis.y, axis.x)));
    vec2 wave = cos(q * 6.283185);
    float threshold = 0.5 + 0.24 * (wave.x + wave.y);
    return smoothstep(threshold - 0.18, threshold + 0.18, amount);
}

vec4 effect(vec2 uv) {
    vec4 base = picture(uv);
    if (base.a == 0.0) return base;
    vec2 grid = min(params.x, params.y) > 0.0 ? params.xy : size;
    vec2 p = uv * size / max(4.0, 0.83 * size.y / grid.y);
    vec2 slip = vec2(0.18, 0.07) / grid;
    vec4 red = picture(uv + slip);
    vec4 green = picture(uv - slip);
    vec3 rgb = vec3(red.r, green.g, base.b) / max(vec3(0.001), vec3(red.a, green.a, base.a));
    float value = max(rgb.r, max(rgb.g, rgb.b));
    vec3 cmy = 1.0 - rgb / max(0.001, value);
    float c = dots(p, vec2(0.966, 0.259), cmy.x);
    float m = dots(p, vec2(0.259, 0.966), cmy.y);
    float y = dots(p, vec2(1.0, 0.0), cmy.z);
    float k = dots(p, vec2(0.707, 0.707), 1.0 - value);
    vec3 paper = vec3(1.0, 0.955, 0.835);
    vec3 color = paper * (1.0 - vec3(0.94, 0.86, 0.84) * vec3(c, m, y));
    color = mix(color, vec3(0.105, 0.09, 0.165), k);
    // At small sizes a single dot could otherwise hide a whole game pixel.
    float strength = mix(0.16, 0.54, smoothstep(1.0, 5.0, size.y / grid.y));
    return vec4(mix(base.rgb * paper, color * base.a, strength), base.a);
}
