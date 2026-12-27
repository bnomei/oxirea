// Compiled by both backends: GLSL ES 3.0 as it is, Metal with GLSL's type names defined.
// Keep to what the two languages share: no `out` parameters, no `struct` constructors, and
// floating point literals wherever a float is meant. `OXI_CONST` is `const` or `constant`.

OXI_CONST uint OXI_PICTURE = 0u;
OXI_CONST uint OXI_GLYPH = 1u;
OXI_CONST uint OXI_SOLID = 2u;
OXI_CONST uint OXI_STROKE = 3u;
OXI_CONST uint OXI_RECT = 4u;
OXI_CONST uint OXI_ELLIPSE = 5u;
OXI_CONST uint OXI_POLYGON = 6u;
OXI_CONST uint OXI_RING = 7u;
OXI_CONST uint OXI_ARC = 8u;
OXI_CONST uint OXI_CRISP = 16u;
OXI_CONST float OXI_TAU = 6.2831853;

// What a vertex hands to its pixels. `box` and `edge` are the same on every corner.
struct OxiCorner {
    vec4 position;
    vec2 at;    // Unit texture position, or pixels from the middle of a shape.
    vec4 color; // Premultiplied.
    vec4 box;   // Texture bounds, or the measures of a shape in pixels.
    vec4 edge;  // Premultiplied border color, or the parameters of an effect.
};

vec4 oxi_premultiplied(vec4 color) {
    return vec4(color.rgb * color.a, color.a);
}

vec2 oxi_turned(vec2 p, float angle) {
    if (angle == 0.0) {
        return p; // Exact, so upright pixel art stays on the pixel grid.
    }
    float c = cos(angle);
    float s = sin(angle);
    return vec2(p.x * c - p.y * s, p.x * s + p.y * c);
}

// `canvas` turns pixels into clip space: scale, then offset.
vec4 oxi_position(vec2 at, vec4 view, vec4 canvas) {
    return vec4((at * view.xy + view.zw) * canvas.xy + canvas.zw, 0.0, 1.0);
}

// Half a texel inside the bounds, so filtering never reaches a neighbor.
vec4 oxi_texture_box(vec4 texels, vec2 page) {
    return vec4(texels.xy + 0.5, texels.xy + texels.zw - 0.5) / vec4(page, page);
}

OxiCorner oxi_instance(uint id, vec4 place, uvec4 raw, float angle, vec4 tint, uint paint,
                       vec4 view, vec4 canvas, vec2 page, vec2 glyphs) {
    OxiCorner result;
    vec2 unit = vec2(float(id & 1u), float(id >> 1u));
    vec2 side = unit * 2.0 - 1.0;
    uint kind = paint & 15u;
    result.color = oxi_premultiplied(tint);
    result.edge = vec4(0.0);
    if (kind <= OXI_GLYPH) {
        vec2 size = kind == OXI_GLYPH ? glyphs : page;
        vec4 texels = vec4(raw);
        result.position = oxi_position(place.xy + oxi_turned(side * place.zw, angle), view, canvas);
        result.at = (texels.xy + unit * texels.zw) / size;
        result.box = oxi_texture_box(texels, size);
        return result;
    }
    // Shapes are measured in pixels, so their smooth edge is one pixel wide at any scale.
    float scale = sqrt(view.x * view.y);
    vec2 reach = place.zw * scale;
    bool crisp = (paint & OXI_CRISP) != 0u;
    if (crisp) {
        reach = max(reach, vec2(0.5)); // A thin line always meets a pixel.
    }
    vec2 corner = side * (crisp ? reach : reach + 1.0);
    result.position = oxi_position(place.xy + oxi_turned(corner, angle) / scale, view, canvas);
    result.at = corner;
    float least = min(reach.x, reach.y);
    vec2 detail = vec2(raw.xy) / 65535.0;
    if (kind == OXI_RING || kind == OXI_ARC) {
        float width = float(raw.z) / 65535.0 * reach.x;
        float open = detail.y * OXI_TAU * 0.5;
        // The middle of the arc turns to the top, where both halves mirror each other.
        result.at = oxi_turned(corner, -(detail.x * OXI_TAU + open));
        result.box = vec4(reach.x - width * 0.5, width * 0.5, cos(open), sin(open));
        return result;
    }
    vec4 border = vec4(float(raw.z & 255u), float(raw.z >> 8u), float(raw.w & 255u), float(raw.w >> 8u));
    result.edge = oxi_premultiplied(border / 255.0);
    if (kind == OXI_POLYGON) {
        float wedge = OXI_TAU / float(paint >> 8u);
        float inner = reach.x * cos(wedge * 0.5);
        result.box = vec4(inner, wedge, 0.0, detail.y * inner);
    } else {
        result.box = vec4(reach, detail * least);
    }
    return result;
}

OxiCorner oxi_quad(vec2 at, vec2 texel, uvec4 raw, vec4 tint, uint paint,
                   vec4 view, vec4 canvas, vec2 page) {
    OxiCorner result;
    result.color = oxi_premultiplied(tint);
    result.edge = vec4(0.0);
    result.at = texel / page;
    result.box = oxi_texture_box(vec4(raw), page);
    uint kind = paint & 15u;
    if (kind == OXI_STROKE) {
        // `texel` leads from the middle of the stroke to this corner, so lengthening it by one
        // pixel's share widens the stroke evenly, however far a joined corner juts out.
        float half_width = uintBitsToFloat(raw.x | (raw.y << 16u)) * sqrt(view.x * view.y);
        at += texel / half_width;
        result.at = vec2(float(paint >> 8u) - 1.0, 0.0) * (half_width + 1.0);
        result.box = vec4(half_width, 0.0, 0.0, 0.0);
    }
    result.position = oxi_position(at, view, canvas);
    return result;
}

// Signed distance in pixels from the outline of a shape. Negative is inside.
float oxi_outline(uint kind, vec2 p, vec4 box) {
    if (kind == OXI_RECT) {
        vec2 q = abs(p) - box.xy + box.z;
        return length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - box.z;
    }
    if (kind == OXI_ELLIPSE) {
        float k = length(p / box.xy);
        float g = length(p / (box.xy * box.xy));
        return g > 0.0 ? k * (k - 1.0) / g : -min(box.x, box.y);
    }
    if (kind == OXI_POLYGON) {
        float far = length(p);
        if (far < max(box.x - box.w - 1.0, 0.001)) {
            return -box.x; // Covered whatever the angle, which the middle does not even have.
        }
        // The angle to the middle of the nearest side.
        float turn = atan(p.x, -p.y);
        turn -= box.y * (floor(turn / box.y) + 0.5);
        return far * cos(turn) - box.x;
    }
    float ring = abs(length(p) - box.x) - box.y;
    if (kind == OXI_RING) {
        return ring;
    }
    vec2 q = vec2(abs(p.x), p.y);
    q = vec2(q.x * box.z + q.y * box.w, q.y * box.z - q.x * box.w);
    float end = length(vec2(q.x, max(abs(q.y + box.x) - box.y, 0.0)));
    return max(ring, q.x > 0.0 ? end : -end);
}

float oxi_cover(float distance) {
    return clamp(0.5 - distance, 0.0, 1.0);
}

vec4 oxi_shape(uint paint, vec2 at, vec4 color, vec4 box, vec4 edge) {
    uint kind = paint & 15u;
    bool crisp = (paint & OXI_CRISP) != 0u;
    if (kind == OXI_SOLID || (crisp && box.w == 0.0)) {
        return color;
    }
    if (kind == OXI_STROKE) {
        return color * oxi_cover(abs(at.x) - box.x);
    }
    float distance = oxi_outline(kind, at, box);
    float outer = crisp ? 1.0 : oxi_cover(distance);
    // Rings and arcs have no border and keep something else in `box.w`.
    float inner = kind >= OXI_RING ? outer : min(oxi_cover(distance + box.w), outer);
    return color * inner + edge * (outer - inner);
}

// Swaps the texture position of a sprite for what an effect reads: the unit position within
// the picture, its place on the page, and the game's parameters.
OxiCorner oxi_effect(OxiCorner corner, uint id, uvec4 raw, vec2 page, vec4 params) {
    corner.at = vec2(float(id & 1u), float(id >> 1u));
    corner.box = vec4(raw) / vec4(page, page);
    corner.edge = params;
    return corner;
}
