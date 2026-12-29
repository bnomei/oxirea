// params.xy is the resolution of the game, independent of the physical screen.
vec4 effect(vec2 uv) {
    vec2 grid = min(params.x, params.y) > 0.0 ? params.xy : size;
    vec2 p = uv * 2.0 - 1.0;
    vec2 curved = p * (1.0 + vec2(0.032, 0.055) * p.yx * p.yx);
    vec2 at = 0.5 + 0.5 * curved;
    vec2 pixel = 1.0 / grid;
    vec2 spot = fract(at * grid) - 0.5;
    vec2 center = at - spot * pixel;
    vec4 base = picture(center);
    vec3 left = picture(center - vec2(pixel.x, 0.0)).rgb;
    vec3 right = picture(center + vec2(pixel.x, 0.0)).rgb;
    vec3 offset = vec3(spot.x) + vec3(-0.09, 0.0, 0.09);
    vec3 rgb = mix(base.rgb, left, 0.56 * smoothstep(vec3(0.03), vec3(0.60), -offset));
    rgb = mix(rgb, right, 0.56 * smoothstep(vec3(0.03), vec3(0.60), offset));

    // Bright scanlines spread further into the dark space between rows.
    float bright = dot(rgb, vec3(0.25, 0.60, 0.15));
    float beam = 1.24 - (0.92 - 0.53 * bright) * smoothstep(0.08, 0.54, abs(spot.y));
    float detail = smoothstep(1.5, 4.0, size.y / grid.y);
    // Each column lights one phosphor more strongly. The three gains average to 1.
    float stripe = mod(floor(uv.x * size.x), 3.0);
    vec3 mask = 0.895 + 0.315 * step(abs(vec3(0.0, 1.0, 2.0) - stripe), vec3(0.5));
    float rim = 1.0 - smoothstep(0.993, 1.003, max(abs(curved.x), abs(curved.y)));
    float glass = 1.04 - 0.14 * dot(p, p);
    vec3 light = rgb * glass * rim * mix(vec3(1.0), mask * beam, detail);
    return vec4(min(light, vec3(base.a)), base.a);
}
