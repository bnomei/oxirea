//! Immediate, MSB-first monochrome drawing. Coordinates are bitmap pixels, with y increasing down.

/// A primitive drawing ink. Pattern rows repeat at the destination origin, not the shape origin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LcdColor {
    /// An opaque zero bit.
    Black,
    /// An opaque one bit.
    White,
    /// Make the destination pixel transparent.
    Clear,
    /// Toggle the destination bit.
    Xor,
    /// Eight rows of color bits followed by eight rows of opacity bits; unset opacity skips drawing.
    Pattern([u8; 16]),
}

/// How an opaque source pixel combines with the destination. Masked-out source pixels never draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum DrawMode {
    /// Write the source bit.
    #[default]
    Copy,
    /// Only draw black source pixels.
    WhiteTransparent,
    /// Only draw white source pixels.
    BlackTransparent,
    /// Write white regardless of the source color.
    FillWhite,
    /// Write black regardless of the source color.
    FillBlack,
    /// Toggle the destination for white source pixels.
    Xor,
    /// Toggle the destination for black source pixels.
    Nxor,
    /// Write the inverse of the source bit.
    Inverted,
}

/// Reflection applied within the source bitmap bounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BitmapFlip {
    /// No reflection.
    #[default]
    None,
    /// Reflect horizontally.
    X,
    /// Reflect vertically.
    Y,
    /// Reflect on both axes.
    XY,
}

// A Vec<u8> alone only guarantees byte alignment. Select an aligned subslice and keep
// the allocation fixed; cloning must select the offset again for the new address.
#[derive(Debug)]
struct Plane(Vec<u8>);

impl Plane {
    fn new(len: usize, byte: u8) -> Self {
        Self(vec![byte; len.checked_add(3).expect("bitmap too large")])
    }
    fn start(&self) -> usize {
        (self.0.as_ptr() as usize).wrapping_neg() & 3
    }
    fn bytes(&self) -> &[u8] {
        let start = self.start();
        &self.0[start..start + self.0.len() - 3]
    }
    fn bytes_mut(&mut self) -> &mut [u8] {
        let start = self.start();
        let len = self.0.len() - 3;
        &mut self.0[start..start + len]
    }
}
impl Clone for Plane {
    fn clone(&self) -> Self {
        let mut next = Self::new(self.bytes().len(), 0);
        next.bytes_mut().copy_from_slice(self.bytes());
        next
    }
}

/// A CPU bitmap. Rows and the start of each plane are four-byte aligned. Writes take effect immediately.
#[derive(Debug, Clone)]
pub struct Bitmap {
    width: u32,
    height: u32,
    stride: usize,
    data: Plane,
    mask: Option<Plane>,
    pub(super) state: super::DrawingState,
}

impl Bitmap {
    /// Creates a bitmap initialized to `color`. Panics for dimensions outside signed coordinate
    /// range or if the allocation size is not representable. XOR starts on a black background.
    pub fn new(width: u32, height: u32, color: LcdColor) -> Self {
        assert!(width <= i32::MAX as u32 && height <= i32::MAX as u32);
        let stride = width.div_ceil(32) as usize * 4;
        let mut bitmap = Self {
            width,
            height,
            stride,
            data: Plane::new(
                stride
                    .checked_mul(height as usize)
                    .expect("bitmap too large"),
                0,
            ),
            mask: None,
            state: Default::default(),
        };
        bitmap.clear(color);
        bitmap
    }
    /// Visible width, excluding row padding.
    pub fn width(&self) -> u32 {
        self.width
    }
    /// Number of rows.
    pub fn height(&self) -> u32 {
        self.height
    }
    /// Byte distance between successive rows.
    pub fn row_bytes(&self) -> usize {
        self.stride
    }
    /// Raw color plane, including row padding. The high bit of byte zero is the leftmost pixel.
    pub fn data(&self) -> &[u8] {
        self.data.bytes()
    }
    /// Mutably borrows the same bytes used by drawing and readback.
    pub fn data_mut(&mut self) -> &mut [u8] {
        self.data.bytes_mut()
    }
    /// Raw opacity plane with the same layout as `data`; absent means fully opaque.
    pub fn mask(&self) -> Option<&[u8]> {
        self.mask.as_ref().map(Plane::bytes)
    }
    /// Mutably borrows an existing opacity plane.
    pub fn mask_mut(&mut self) -> Option<&mut [u8]> {
        self.mask.as_mut().map(Plane::bytes_mut)
    }
    /// Adds a mask initialized uniformly if absent, or returns the existing mask unchanged.
    pub fn ensure_mask(&mut self, opaque: bool) -> &mut [u8] {
        let len = self.data().len();
        self.mask
            .get_or_insert_with(|| Plane::new(len, if opaque { 255 } else { 0 }))
            .bytes_mut()
    }
    /// Discards opacity information without changing color bits.
    pub fn remove_mask(&mut self) {
        self.mask = None;
    }
    fn address(&self, x: i32, y: i32) -> Option<(usize, u8)> {
        if x as u32 >= self.width || y as u32 >= self.height {
            return None;
        }
        Some((y as usize * self.stride + x as usize / 8, 128 >> (x & 7)))
    }
    /// Samples the pixel now, returning `Clear` for transparent or out-of-bounds pixels.
    pub fn pixel(&self, x: i32, y: i32) -> LcdColor {
        let Some((i, b)) = self.address(x, y) else {
            return LcdColor::Clear;
        };
        if self.mask().is_some_and(|m| m[i] & b == 0) {
            LcdColor::Clear
        } else if self.data()[i] & b == 0 {
            LcdColor::Black
        } else {
            LcdColor::White
        }
    }
    /// Draws one pixel, ignoring out-of-bounds coordinates.
    pub fn set_pixel(&mut self, x: i32, y: i32, color: LcdColor) {
        let [x, y] = self.to_target(x, y);
        self.paint_pixel(x, y, color);
    }

    pub(super) fn paint_pixel(&mut self, x: i32, y: i32, color: LcdColor) {
        let Some((i, b)) = self.address(x, y) else {
            return;
        };
        if !self.state.allows(x, y) {
            return;
        }
        match color {
            LcdColor::Clear => {
                self.ensure_mask(true)[i] &= !b;
                return;
            }
            LcdColor::White => self.data_mut()[i] |= b,
            LcdColor::Black => self.data_mut()[i] &= !b,
            LcdColor::Xor => self.data_mut()[i] ^= b,
            LcdColor::Pattern(rows) => {
                let row = (y & 7) as usize;
                if rows[row + 8] & b == 0 {
                    return;
                }
                if rows[row] & b == 0 {
                    self.data_mut()[i] &= !b;
                } else {
                    self.data_mut()[i] |= b;
                }
            }
        }
        if let Some(m) = self.mask_mut() {
            m[i] |= b;
        }
    }
    /// Fills the entire bitmap, independent of the drawing offset, clip and stencil.
    /// Solid clears reset an existing mask to fully opaque.
    pub fn clear(&mut self, color: LcdColor) {
        match color {
            LcdColor::Clear => self.ensure_mask(false).fill(0),
            LcdColor::Black | LcdColor::White => {
                self.data_mut()
                    .fill(if color == LcdColor::White { 255 } else { 0 });
                if let Some(m) = self.mask_mut() {
                    m.fill(255);
                }
            }
            _ => {
                let state = std::mem::take(&mut self.state);
                self.fill_rect(0, 0, self.width as i32, self.height as i32, color);
                self.state = state;
            }
        }
    }

    /// Fills the half-open rectangle `[x, x+w) × [y, y+h)`.
    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: LcdColor) {
        let [x, y] = self.to_target(x, y);
        let xs = x.max(0)..x.saturating_add(w).min(self.width as i32);
        if xs.is_empty() {
            return;
        }
        for yy in y.max(0)..y.saturating_add(h).min(self.height as i32) {
            for xx in xs.clone() {
                self.paint_pixel(xx, yy, color);
            }
        }
    }

    /// Draws the one-pixel inset border, painting each corner just once (including for XOR).
    pub fn draw_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: LcdColor) {
        if w <= 0 || h <= 0 {
            return;
        }
        self.fill_rect(x, y, w, 1, color);
        if h >= 2 {
            self.fill_rect(x, y.saturating_add(h - 1), w, 1, color);
        }
        if h >= 3 {
            self.fill_rect(x, y.saturating_add(1), 1, h - 2, color);
            if w >= 2 {
                self.fill_rect(
                    x.saturating_add(w - 1),
                    y.saturating_add(1),
                    1,
                    h - 2,
                    color,
                );
            }
        }
    }

    /// Draws an inclusive segment. Width one rounds along the major axis; wider strokes have round caps.
    pub fn draw_line(&mut self, x1: i32, y1: i32, x2: i32, y2: i32, width: i32, color: LcdColor) {
        self.draw_line_with_cap(x1, y1, x2, y2, width, LineCap::Round, color);
    }

    /// Draws an inclusive segment with the specified ends. All one-pixel strokes use the same
    /// major-axis rounding. Wider zero-length strokes draw a disk, a square, or nothing (butt).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_line_with_cap(
        &mut self,
        x1: i32,
        y1: i32,
        x2: i32,
        y2: i32,
        width: i32,
        cap: LineCap,
        color: LcdColor,
    ) {
        if width <= 0 || self.width == 0 || self.height == 0 {
            return;
        }
        let [x1, y1] = self.to_target(x1, y1);
        let [x2, y2] = self.to_target(x2, y2);
        if width == 1 {
            let steep = x1.abs_diff(x2) < y1.abs_diff(y2);
            let (mut a, mut b, mut c, mut d, limit) = if steep {
                (y1, x1, y2, x2, self.height)
            } else {
                (x1, y1, x2, y2, self.width)
            };
            if a > c {
                std::mem::swap(&mut a, &mut c);
                std::mem::swap(&mut b, &mut d);
            }
            if a == c {
                self.paint_pixel(x1, y1, color);
                return;
            }
            let major = u64::from(c.abs_diff(a));
            let minor = u64::from(d.abs_diff(b));
            for t in a.max(0)..=c.min(limit as i32 - 1) {
                let displacement = (u64::from(t.abs_diff(a)) * minor + major / 2) / major;
                let q = (i64::from(b)
                    + if b <= d {
                        displacement as i64
                    } else {
                        -(displacement as i64)
                    }) as i32;
                if steep {
                    self.paint_pixel(q, t, color);
                } else {
                    self.paint_pixel(t, q, color);
                }
            }
            return;
        }
        // Put even-width axis-aligned strokes on whole rows instead of straddling both outer rows.
        let shift = if width % 2 == 0 { 0.5 } else { 0.0 };
        let radius = f64::from(width) / 2.;
        let pad = if cap == LineCap::Square {
            (radius * std::f64::consts::SQRT_2 + shift).ceil() as i32
        } else {
            width / 2 + 1
        };
        let dx = f64::from(x2) - f64::from(x1);
        let dy = f64::from(y2) - f64::from(y1);
        let length2 = dx * dx + dy * dy;
        let reach = radius * length2.sqrt();
        let xs = x1.min(x2).saturating_sub(pad).max(0)
            ..=x1.max(x2).saturating_add(pad).min(self.width as i32 - 1);
        if xs.is_empty() {
            return;
        }
        for y in y1.min(y2).saturating_sub(pad).max(0)
            ..=y1.max(y2).saturating_add(pad).min(self.height as i32 - 1)
        {
            for x in xs.clone() {
                let u = f64::from(x) - f64::from(x1) - shift;
                let v = f64::from(y) - f64::from(y1) - shift;
                let along = u * dx + v * dy;
                let covered = match cap {
                    LineCap::Round => {
                        let t = if length2 == 0. {
                            0.
                        } else {
                            (along / length2).clamp(0., 1.)
                        };
                        (u - t * dx).powi(2) + (v - t * dy).powi(2) <= radius * radius
                    }
                    LineCap::Square if length2 == 0. => u.abs().max(v.abs()) <= radius,
                    LineCap::Butt | LineCap::Square => {
                        let extension = if cap == LineCap::Square { reach } else { 0. };
                        length2 != 0.
                            && along >= -extension
                            && along <= length2 + extension
                            && (u * dy - v * dx).abs() <= reach
                    }
                };
                if covered {
                    self.paint_pixel(x, y, color);
                }
            }
        }
    }

    /// Draws a full ellipse with its stroke inset from the bounding box.
    pub fn draw_ellipse(&mut self, x: i32, y: i32, w: i32, h: i32, width: i32, color: LcdColor) {
        if width > 0 {
            self.ellipse([x, y, w, h], width, 0., 360., color);
        }
    }

    /// Fills a full ellipse by testing pixel centers inside its bounding box.
    pub fn fill_ellipse(&mut self, x: i32, y: i32, w: i32, h: i32, color: LcdColor) {
        self.ellipse([x, y, w, h], 0, 0., 360., color);
    }

    /// Draws the inset ellipse outline between two inclusive rays. Angles are degrees clockwise
    /// from up: 315 to 45 wraps across the top. Equal angles are empty; a difference of at
    /// least 360 degrees in either direction covers the entire ellipse. Nonfinite angles draw nothing.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_ellipse_arc(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        width: i32,
        start: f32,
        end: f32,
        color: LcdColor,
    ) {
        if width > 0 {
            self.ellipse([x, y, w, h], width, start, end, color);
        }
    }

    /// Fills the sector between two rays, including its center; angles follow [`Self::draw_ellipse_arc`].
    #[allow(clippy::too_many_arguments)]
    pub fn fill_ellipse_pie(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        start: f32,
        end: f32,
        color: LcdColor,
    ) {
        self.ellipse([x, y, w, h], 0, start, end, color);
    }

    fn ellipse(
        &mut self,
        [x, y, w, h]: [i32; 4],
        width: i32,
        start: f32,
        end: f32,
        color: LcdColor,
    ) {
        if w <= 0 || h <= 0 || start == end || !start.is_finite() || !end.is_finite() {
            return;
        }
        let [x, y] = self.to_target(x, y);
        let delta = f64::from(end) - f64::from(start);
        let full = delta.abs() >= 360.;
        let start = f64::from(start).rem_euclid(360.);
        let sweep = delta.rem_euclid(360.);
        let (rx, ry) = (f64::from(w) / 2., f64::from(h) / 2.);
        let (ix, iy) = (rx - f64::from(width), ry - f64::from(width));
        let xs = x.max(0)..x.saturating_add(w).min(self.width as i32);
        if xs.is_empty() {
            return;
        }
        for yy in y.max(0)..y.saturating_add(h).min(self.height as i32) {
            let v = f64::from(yy) + 0.5 - f64::from(y) - ry;
            for xx in xs.clone() {
                let u = f64::from(xx) + 0.5 - f64::from(x) - rx;
                if (u / rx).powi(2) + (v / ry).powi(2) > 1. {
                    continue;
                }
                if width != 0 && ix > 0. && iy > 0. && (u / ix).powi(2) + (v / iy).powi(2) <= 1. {
                    continue;
                }
                if !full
                    && (u != 0. || v != 0.)
                    && (u.atan2(-v).to_degrees() - start).rem_euclid(360.) > sweep
                {
                    continue;
                }
                self.paint_pixel(xx, yy, color);
            }
        }
    }

    /// Fills a rounded rectangle. A negative radius becomes zero; larger radii stop at half the shorter side.
    pub fn fill_round_rect(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        radius: i32,
        color: LcdColor,
    ) {
        self.round_rect([x, y, w, h], radius, 0, color);
    }

    /// Draws a rounded rectangle with its entire stroke inside the bounding box.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_round_rect(
        &mut self,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        radius: i32,
        width: i32,
        color: LcdColor,
    ) {
        if width > 0 {
            self.round_rect([x, y, w, h], radius, width, color);
        }
    }

    fn round_rect(&mut self, [x, y, w, h]: [i32; 4], radius: i32, width: i32, color: LcdColor) {
        if w <= 0 || h <= 0 {
            return;
        }
        let [x, y] = self.to_target(x, y);
        let xs = x.max(0)..x.saturating_add(w).min(self.width as i32);
        if xs.is_empty() {
            return;
        }
        let r = f64::from(radius.max(0)).min(f64::from(w.min(h)) / 2.);
        // Distances to the nearest vertical and horizontal sides of the original rectangle.
        let inside = |a: f64, b: f64, inset: f64| {
            let radius = (r - inset).max(0.);
            a >= inset
                && b >= inset
                && (radius + inset - a).max(0.).powi(2) + (radius + inset - b).max(0.).powi(2)
                    <= radius * radius
        };
        for yy in y.max(0)..y.saturating_add(h).min(self.height as i32) {
            let v = f64::from(yy) - f64::from(y) + 0.5;
            let b = v.min(f64::from(h) - v);
            for xx in xs.clone() {
                let u = f64::from(xx) - f64::from(x) + 0.5;
                let a = u.min(f64::from(w) - u);
                if inside(a, b, 0.) && (width == 0 || !inside(a, b, f64::from(width))) {
                    self.paint_pixel(xx, yy, color);
                }
            }
        }
    }

    /// Fills a closed contour by even-odd parity, sampling pixel centers. Horizontal edges do not cross a scanline.
    pub fn fill_polygon(&mut self, points: &[(i32, i32)], color: LcdColor) {
        self.fill_polygon_with_rule(points, PolygonFillRule::EvenOdd, color);
    }

    /// Fills a closed contour using signed crossings or parity. Pixel centers on the left edge
    /// of a span are included; those on the right edge are excluded.
    pub fn fill_polygon_with_rule(
        &mut self,
        points: &[(i32, i32)],
        rule: PolygonFillRule,
        color: LcdColor,
    ) {
        if points.len() < 3 || self.width == 0 {
            return;
        }
        let (mut low, mut high) = (i32::MAX, i32::MIN);
        let points: Vec<_> = points.iter().map(|&(x, y)| self.to_target(x, y)).collect();
        for &[_, y] in &points {
            low = low.min(y);
            high = high.max(y);
        }
        let mut crossings = Vec::new();
        for y in low.max(0)..high.min(self.height as i32) {
            crossings.clear();
            let mut prev = points[points.len() - 1];
            for &next in &points {
                if (prev[1] <= y) != (next[1] <= y) {
                    let (a, b, dir) = if prev[1] < next[1] {
                        (prev, next, 1isize)
                    } else {
                        (next, prev, -1)
                    };
                    // First column whose center is on or beyond the intersection: ceil(x_intersection - 1/2).
                    let dy = i128::from(b[1]) - i128::from(a[1]);
                    let dx = i128::from(b[0]) - i128::from(a[0]);
                    let n = (2 * (i128::from(y) - i128::from(a[1])) + 1) * dx - dy;
                    let col = i128::from(a[0]) - (-n).div_euclid(2 * dy);
                    crossings.push((col.clamp(0, i128::from(self.width)) as i32, dir));
                }
                prev = next;
            }
            crossings.sort_unstable();
            let (mut left, mut winding) = (0, 0isize);
            for &(right, delta) in &crossings {
                if match rule {
                    PolygonFillRule::EvenOdd => winding % 2 != 0,
                    PolygonFillRule::NonZero => winding != 0,
                } {
                    for x in left..right {
                        self.paint_pixel(x, y, color);
                    }
                }
                winding += delta;
                left = right;
            }
        }
    }

    pub(super) fn blit_pixel(&mut self, x: i32, y: i32, src: LcdColor, mode: DrawMode) {
        use LcdColor::{Black, White, Xor};
        if src == LcdColor::Clear {
            return;
        }
        let ink = match mode {
            DrawMode::Copy => src,
            DrawMode::FillBlack => Black,
            DrawMode::FillWhite => White,
            DrawMode::WhiteTransparent if src == Black => Black,
            DrawMode::BlackTransparent if src == White => White,
            DrawMode::Xor if src == White => Xor,
            DrawMode::Nxor if src == Black => Xor,
            DrawMode::Inverted => {
                if src == White {
                    Black
                } else {
                    White
                }
            }
            _ => return,
        };
        self.paint_pixel(x, y, ink);
    }

    /// Blits from the source bitmap immediately, placing its top-left corner at `(x, y)`.
    pub fn draw_bitmap(&mut self, src: &Bitmap, x: i32, y: i32, flip: BitmapFlip, mode: DrawMode) {
        let [x, y] = self.to_target(x, y);
        let xs = x.max(0)..x.saturating_add(src.width as i32).min(self.width as i32);
        if xs.is_empty() {
            return;
        }
        for yy in y.max(0)..y.saturating_add(src.height as i32).min(self.height as i32) {
            let mut sy = yy - y;
            if matches!(flip, BitmapFlip::Y | BitmapFlip::XY) {
                sy = src.height as i32 - 1 - sy;
            }
            for xx in xs.clone() {
                let mut sx = xx - x;
                if matches!(flip, BitmapFlip::X | BitmapFlip::XY) {
                    sx = src.width as i32 - 1 - sx;
                }
                self.blit_pixel(xx, yy, src.pixel(sx, sy), mode);
            }
        }
    }

    /// Copies `[x, y, width, height]` to `at`, magnifying each texel to `scale` square pixels.
    /// Source and destination clipping preserve the requested alignment. Zero scale draws nothing.
    pub fn draw_region(
        &mut self,
        src: &Bitmap,
        source: [i32; 4],
        at: [i32; 2],
        scale: u32,
        mode: DrawMode,
    ) {
        if scale == 0 {
            return;
        }
        let [x, y, w, h] = source;
        let at = self.to_target(at[0], at[1]);
        let scale = i64::from(scale);
        let extent = |origin: i32, size: i32, dest: i32, source_limit: u32, dest_limit: u32| {
            let origin = i64::from(origin);
            let dest = i64::from(dest);
            // Clip in local source coordinates before multiplying, so both products fit i64.
            let first = (-origin).clamp(0, i64::from(size.max(0)));
            let last = (i64::from(source_limit) - origin).clamp(0, i64::from(size.max(0)));
            let project = |s: i64| (dest + s * scale).clamp(0, i64::from(dest_limit)) as i32;
            project(first)..project(last)
        };
        let xs = extent(x, w, at[0], src.width, self.width);
        if xs.is_empty() {
            return;
        }
        for yy in extent(y, h, at[1], src.height, self.height) {
            let sy = (i64::from(y) + (i64::from(yy) - i64::from(at[1])) / scale) as i32;
            for xx in xs.clone() {
                let sx = (i64::from(x) + (i64::from(xx) - i64::from(at[0])) / scale) as i32;
                self.blit_pixel(xx, yy, src.pixel(sx, sy), mode);
            }
        }
    }

    /// Nearest-neighbor affine blit. The fractional source anchor (`0.5, 0.5` for center)
    /// lands at `(x, y)`. Positive degrees rotate clockwise; negative scales reflect.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_rotated_bitmap(
        &mut self,
        src: &Bitmap,
        x: i32,
        y: i32,
        degrees: f32,
        center_x: f32,
        center_y: f32,
        scale_x: f32,
        scale_y: f32,
        mode: DrawMode,
    ) {
        if scale_x == 0.
            || scale_y == 0.
            || ![degrees, center_x, center_y, scale_x, scale_y]
                .iter()
                .all(|v| v.is_finite())
        {
            return;
        }
        let angle = f64::from(degrees).rem_euclid(360.);
        let [x, y] = self.to_target(x, y);
        let (sin, cos) = match angle {
            0. => (0., 1.),
            90. => (1., 0.),
            180. => (0., -1.),
            270. => (-1., 0.),
            _ => angle.to_radians().sin_cos(),
        };
        let (w, h) = (f64::from(src.width), f64::from(src.height));
        let (ax, ay) = (w * f64::from(center_x), h * f64::from(center_y));
        let (sx, sy) = (f64::from(scale_x), f64::from(scale_y));
        let (mut left, mut right, mut top, mut bottom) = (
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
        );
        for (u, v) in [(0., 0.), (w, 0.), (w, h), (0., h)] {
            let (u, v) = ((u - ax) * sx, (v - ay) * sy);
            let (xx, yy) = (
                f64::from(x) + u * cos - v * sin,
                f64::from(y) + u * sin + v * cos,
            );
            left = left.min(xx);
            right = right.max(xx);
            top = top.min(yy);
            bottom = bottom.max(yy);
        }
        let xs = (left.floor() as i32).max(0)..(right.ceil() as i32).min(self.width as i32);
        if xs.is_empty() {
            return;
        }
        for yy in (top.floor() as i32).max(0)..(bottom.ceil() as i32).min(self.height as i32) {
            let v = f64::from(yy) + 0.5 - f64::from(y);
            for xx in xs.clone() {
                let u = f64::from(xx) + 0.5 - f64::from(x);
                let px = ((u * cos + v * sin) / sx + ax).floor() as i32;
                let py = ((-u * sin + v * cos) / sy + ay).floor() as i32;
                self.blit_pixel(xx, yy, src.pixel(px, py), mode);
            }
        }
    }
}

/// End treatment of a stroked line segment.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LineCap {
    /// End at the segment endpoints.
    Butt,
    /// Extend half the stroke width past each endpoint.
    Square,
    /// End in semicircles centered on the endpoints.
    #[default]
    Round,
}

/// Determines which parts of a self-intersecting contour are filled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum PolygonFillRule {
    /// Fill when a ray crosses an odd number of edges.
    #[default]
    EvenOdd,
    /// Fill when the signed sum of edge crossings is nonzero.
    NonZero,
}
