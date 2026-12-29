// Camera and window mapping. Graphics::mapping selects the table layout in params.y:
// sorted keys, direct RGB, RGB candidates or OKLab candidates. Empty lists mean full search.

// sRGB -> linear light -> OKLab (D65), https://bottosson.github.io/posts/oklab/
vec3 oklab(vec3 srgb) {
    vec3 linear = mix(srgb / 12.92, pow((srgb + 0.055) / 1.055, vec3(2.4)),
                      step(vec3(0.04045), srgb));
    vec3 lms = mat3(vec3(0.4122214708, 0.2119034982, 0.0883024619),
                    vec3(0.5363325363, 0.6806995451, 0.2817188376),
                    vec3(0.0514459929, 0.1073969566, 0.6299787005)) * linear;
    return mat3(vec3(0.2104542553, 1.9779984951, 0.0259040371),
                vec3(0.7936177850, -2.4285922050, 0.7827717662),
                vec3(-0.0040720468, 0.4505937099, -0.8086757660)) * pow(lms, vec3(1.0 / 3.0));
}

// Camera and window inputs are premultiplied RGBA8. Recover straight RGB as in readback.
vec4 effect(vec2 uv) {
    vec4 pixel = picture(uv);
    if (pixel.a == 0.0) return pixel;
    ivec4 bytes = ivec4(pixel * 255.0 + 0.5);
    ivec3 rgb = bytes.rgb;
    if (bytes.a != 255) rgb = min((rgb * 255 + bytes.a / 2) / bytes.a, ivec3(255));
    int count = int(params.x);
    if (params.y == 0.0) {
        int key = rgb.r * 65536 + rgb.g * 256 + rgb.b;
        int low = 0, high = count;
        while (low < high) {
            int mid = (low + high) / 2;
            ivec4 entry = ivec4(oxi_entry(oxi_palette, mid, 1) * 255.0 + 0.5);
            int value = entry.r * 65536 + entry.g * 256 + entry.b;
            if (value == key) return oxi_entry(oxi_palette, entry.a, 0) * pixel.a;
            if (value < key) low = mid + 1;
            else high = mid;
        }
        return pixel;
    }
    if (params.y == 3.0) {
        vec3 lab = oklab(vec3(rgb) / 255.0) + vec3(0.0, 0.5, 0.5);
        vec3 grid = (lab * 256.0 - vec3(0.0, 48.0, 32.0)) / vec3(16.0, 10.0, 10.0);
        ivec3 cell = clamp(ivec3(grid), ivec3(0), ivec3(15));
        int index = cell.x + 16 * cell.y + 256 * cell.z;
        int x = (index & 31) * 8;
        int y = 4 + (index >> 5);
        vec4 slots = oxi_entry(oxi_palette, x, y);
        int length = int(slots.r * 255.0 + 0.5);
        if (length > 0) count = length;
        // A single candidate needs no distance test. Zero means search the full palette.
        int winner = int(slots.g * 255.0 + 0.5);
        if (length == 1) count = 0;
        float best = 4.0;
        for (int i = 0; i < count; ++i) {
            int slot = i;
            if (length > 0) {
                // Four slot numbers per texel, after the length.
                int place = i + 1;
                if ((place & 3) == 0) slots = oxi_entry(oxi_palette, x + (place >> 2), y);
                slot = int(slots[place & 3] * 255.0 + 0.5);
            }
            vec3 hi = oxi_entry(oxi_palette, slot, 1).rgb;
            vec3 mid = oxi_entry(oxi_palette, slot, 2).rgb;
            vec3 lo = oxi_entry(oxi_palette, slot, 3).rgb;
            // Normalized texture reads supply bytes / 255. Decode 24-bit fractions
            // using (2^24 - 1) / 255 = 65793.
            vec3 delta = lab - (hi * 65536.0 + mid * 256.0 + lo) / 65793.0;
            float score = dot(delta, delta);
            if (score < best) {
                best = score;
                winner = slot;
            }
        }
        return oxi_entry(oxi_palette, winner, 0) * pixel.a;
    }
    int start = 0, row = 0;
    if (params.y == 2.0) {
        // Four lists per row. A zero length falls back to the complete row zero.
        int cell = (rgb.r >> 5) + (rgb.g >> 5) * 8 + (rgb.b >> 5) * 64;
        int x = (cell & 3) * 64;
        int y = 1 + (cell >> 2);
        int length = int(oxi_entry(oxi_palette, x, y).a * 255.0 + 0.5);
        if (length > 0) {
            start = x;
            row = y;
            count = length;
        }
    }
    float best = 200000.0;
    vec4 result = pixel;
    for (int i = 0; i < count; ++i) {
        vec4 color = oxi_entry(oxi_palette, start + i, row);
        vec3 delta = vec3(rgb) - floor(color.rgb * 255.0 + 0.5);
        float score = dot(delta, delta);
        if (score < best) {
            best = score;
            result = vec4(color.rgb, 1.0) * pixel.a;
            if (score == 0.0) break;
        }
    }
    return result;
}
