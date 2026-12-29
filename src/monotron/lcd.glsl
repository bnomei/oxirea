// Sample at the center of each cell. The glass and gaps use subpixel positions.
vec4 effect(vec2 uv) {
    vec2 grid = min(params.x, params.y) > 0.0 ? params.xy : size;
    vec2 cell = floor(uv * grid);
    vec4 base = picture((cell + 0.5) / grid);
    if (base.a == 0.0) return base;
    float luma = dot(base.rgb, vec3(0.28, 0.58, 0.14)) / base.a;
    float checker = mod(cell.x + cell.y, 2.0) - 0.5;
    float shade = luma * 3.9 + 0.32 + checker * 0.23;
    vec3 ink = vec3(0.055, 0.15, 0.16);
    if (shade >= 1.0) ink = vec3(0.26, 0.42, 0.26);
    if (shade >= 2.0) ink = vec3(0.57, 0.68, 0.34);
    if (shade >= 3.0) ink = vec3(0.84, 0.90, 0.51);

    vec2 edge = fract(uv * grid);
    float gap = smoothstep(0.78, 1.0, max(edge.x, edge.y));
    float detail = smoothstep(2.0, 5.0, size.y / grid.y);
    float light = 1.09 - 0.24 * length(uv - vec2(0.35, 0.26));
    return vec4(mix(ink, vec3(0.46, 0.53, 0.24), gap * detail * 0.48) * light, 1.0) * base.a;
}
