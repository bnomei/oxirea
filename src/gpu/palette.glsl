// Built-in fragments and picture(uv) resolve indexed texels before filtering.
// Interpolating slot numbers would invent colors absent from the source pixels.
#ifdef __METAL_VERSION__
#define OXI_ARRAY texture2d_array<float>
vec4 oxi_fetch(OXI_ARRAY page, ivec2 at, uint layer) {
    return page.read(uint2(at), layer);
}
#else
#define OXI_ARRAY sampler2DArray
vec4 oxi_fetch(OXI_ARRAY page, ivec2 at, uint layer) {
    return texelFetch(page, ivec3(at, int(layer)), 0);
}
#endif

vec4 oxi_entry(OXI_ARRAY table, int slot, int row) {
    return oxi_fetch(table, ivec2(slot, row), 0u);
}

vec4 oxi_resolve(OXI_ARRAY page, OXI_ARRAY table, ivec2 at, uint layer) {
    vec4 raw = oxi_fetch(page, at, layer);
    // Only indexed texels have nonzero blue at zero alpha. Green stores coverage.
    if (raw.a != 0.0 || raw.b == 0.0) return raw;
    vec3 rgb = oxi_entry(table, int(raw.r * 255.0 + 0.5), 0).rgb;
    return vec4(floor(rgb * raw.g * 255.0 + 0.5) / 255.0, raw.g);
}

#ifdef __METAL_VERSION__
vec4 oxi_sample(OXI_ARRAY page, OXI_ARRAY table, sampler sampling, vec2 at, uint paint) {
    uint layer = paint >> 8u;
    if ((paint & 32u) == 0u) return page.sample(sampling, at, layer, level(0.0));
    vec2 extent = vec2(page.get_width(), page.get_height());
#else
vec4 oxi_sample(OXI_ARRAY page, OXI_ARRAY table, vec2 at, uint paint) {
    uint layer = paint >> 8u;
    if ((paint & 32u) == 0u) return textureLod(page, vec3(at, float(layer)), 0.0);
    vec2 extent = vec2(textureSize(page, 0).xy);
#endif
    if ((paint & 64u) == 0u) return oxi_resolve(page, table, ivec2(at * extent), layer);
    // UVs already stop at the region's outermost texel centers. Snap sub-byte
    // roundoff there so neither neighbor can belong to a different color table.
    vec2 p = floor((at * extent - 0.5) * 256.0 + 0.5) / 256.0;
    ivec2 lo = ivec2(floor(p)), hi = ivec2(ceil(p));
    vec2 f = fract(p);
    vec4 a = oxi_resolve(page, table, lo, layer);
    vec4 b = oxi_resolve(page, table, ivec2(hi.x, lo.y), layer);
    vec4 c = oxi_resolve(page, table, ivec2(lo.x, hi.y), layer);
    vec4 d = oxi_resolve(page, table, hi, layer);
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}
