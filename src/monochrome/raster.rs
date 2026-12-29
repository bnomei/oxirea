//! Immediate, MSB-first monochrome drawing. Coordinates are bitmap pixels, with y increasing down.
//!
//! Shapes and blits share a 32-pixel compositor. Callers clip to bitmap bounds;
//! the compositor combines the drawing clip, stencil and source opacity before
//! updating the color and mask planes. Padding is never part of a span.

use std::ops::Range;

/// A primitive drawing ink. Pattern rows repeat at the destination origin, not the shape origin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LcdColor {
    /// An opaque zero bit.
    Black,
    /// An opaque one bit.
    White,
    /// Make the destination pixel transparent without changing its color bit.
    Clear,
    /// Toggle the stored color bit and make the pixel opaque.
    Xor,
    /// Eight rows of color bits followed by eight rows of opacity bits; unset opacity skips drawing.
    Pattern([u8; 16]),
}

/// How an opaque source pixel combines with the destination. Every written pixel
/// becomes opaque. Masked-out source pixels leave both destination planes untouched.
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

/// MSB-first coverage, saturating at zero and 32 pixels.
pub(super) fn leading(count: i32) -> u32 {
    !u32::MAX.checked_shr(count.max(0) as u32).unwrap_or(0)
}

#[derive(Clone, Copy)]
pub(super) struct Planes<'a> {
    data: &'a [u8],
    mask: Option<&'a [u8]>,
    stride: usize,
}

impl<'a> Planes<'a> {
    pub(super) fn row(&self, y: i32) -> Row<'a> {
        let start = y as usize * self.stride;
        let row = start..start + self.stride;
        Row {
            data: &self.data[row.clone()],
            mask: self.mask.map(|mask| &mask[row]),
        }
    }
}

/// A padded source row. An absent mask means every visible pixel is opaque.
#[derive(Clone, Copy)]
pub(super) struct Row<'a> {
    data: &'a [u8],
    mask: Option<&'a [u8]>,
}

impl Row<'_> {
    /// Reads 32 color and opacity bits starting at any column, including a negative
    /// one for an unaligned blit. The caller masks off columns outside the source.
    pub(super) fn bits(&self, at: i32) -> [u32; 2] {
        let word = |bytes: &[u8; 4]| u64::from(u32::from_be_bytes(*bytes));
        let shifted = |plane: &[u8]| {
            if let Ok(only) = plane.try_into() {
                let moved = word(only).checked_shl(at.wrapping_add(32) as u32);
                return (moved.unwrap_or(0) >> 32) as u32;
            }
            let rest = usize::try_from(at.div_euclid(32)).map(|index| plane.get(index * 4..));
            let pair = match rest {
                Ok(Some(rest)) => match (rest.first_chunk(), rest.first_chunk()) {
                    (Some(both), _) => u64::from_be_bytes(*both),
                    (_, last) => last.map_or(0, word) << 32,
                },
                Err(_) if at > -32 => plane.first_chunk().map_or(0, word),
                _ => 0,
            };
            (pair >> (32 - at.rem_euclid(32))) as u32
        };
        [shifted(self.data), self.mask.map_or(u32::MAX, shifted)]
    }

    /// Wraps at the visible width so row padding never enters a tile or stencil.
    pub(super) fn repeated(&self, at: i32, width: i32) -> [u32; 2] {
        let (mut from, mut filled, mut result) = (at.rem_euclid(width), 0, [0; 2]);
        while filled < 32 {
            let count = (width - from).min(32);
            for (all, part) in result.iter_mut().zip(self.bits(from)) {
                *all |= (part & leading(count)) >> filled;
            }
            filled += count;
            from = 0;
        }
        result
    }
}

/// Packs noncontiguous samples. Only writable offsets reach the sampler.
pub(super) fn gather(mut wanted: u32, sample: impl Fn(i32) -> LcdColor) -> [u32; 2] {
    let [mut color, mut opacity] = [0; 2];
    while wanted != 0 {
        let place = wanted.leading_zeros();
        let bit = 1 << (31 - place);
        wanted ^= bit;
        match sample(place as i32) {
            LcdColor::Clear => {}
            LcdColor::White => {
                color |= bit;
                opacity |= bit;
            }
            _ => opacity |= bit,
        }
    }
    [color, opacity]
}

/// The first of `count` columns from which `holds` stays true, or `count`.
fn first(count: i32, holds: impl Fn(i32) -> bool) -> i32 {
    let (mut low, mut high) = (0, count);
    while low < high {
        let middle = low + (high - low) / 2;
        if holds(middle) {
            high = middle;
        } else {
            low = middle + 1;
        }
    }
    low
}

/// Finds the spans of a symmetric scanline. Both predicates must be monotone
/// from the left edge to the center so each boundary can be found by bisection.
fn rim(width: i32, inside: impl Fn(i32) -> bool, hole: impl Fn(i32) -> bool) -> [Range<i32>; 2] {
    let half = width / 2 + width % 2;
    let (outer, inner) = (first(half, inside), first(half, hole));
    if inner == half {
        // XOR must touch the shared center pixel of an odd-width fill only once.
        return [outer..width - outer, 0..0];
    }
    [outer..inner, width - inner..width - outer]
}

/// A CPU bitmap with four-byte-aligned rows and planes. Writes take effect immediately.
/// Drawing uses logical pixels, translated by the draw offset before clipping and
/// stenciling. Pixel reads and raw plane access use unshifted bitmap coordinates.
/// Shapes with nonpositive dimensions or stroke widths draw nothing.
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
    /// Creates a bitmap initialized to `color`. Zero dimensions are allowed.
    /// XOR and patterns start on opaque black, so pattern holes stay black.
    ///
    /// # Panics
    /// Panics for dimensions above `i32::MAX` or an unrepresentable allocation size.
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
    /// Byte distance between rows in either plane: `width.div_ceil(32) * 4`.
    pub fn row_bytes(&self) -> usize {
        self.stride
    }
    /// Top-to-bottom color rows, including padding. The high bit of each row's
    /// first byte is the leftmost pixel; a set bit means white.
    pub fn data(&self) -> &[u8] {
        self.data.bytes()
    }
    /// Edits the color bits used by drawing and readback without changing opacity.
    pub fn data_mut(&mut self) -> &mut [u8] {
        self.data.bytes_mut()
    }
    /// Raw opacity plane with the same layout as [`Self::data`]. Set bits are
    /// opaque; an absent mask means the whole bitmap is opaque.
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
    pub(super) fn planes(&self) -> Planes<'_> {
        Planes {
            data: self.data(),
            mask: self.mask(),
            stride: self.stride,
        }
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
    pub(super) fn under(&self, x: f64, y: f64) -> LcdColor {
        // Reject negative fractions before truncation can map them to pixel zero.
        if x >= 0. && y >= 0. && x < f64::from(self.width) && y < f64::from(self.height) {
            self.pixel(x as i32, y as i32)
        } else {
            LcdColor::Clear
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

    fn paint_span(&mut self, y: i32, xs: Range<i32>, color: LcdColor) {
        self.paint_rows(y..y + 1, xs, color);
    }

    fn paint_rows(&mut self, ys: Range<i32>, xs: Range<i32>, color: LcdColor) {
        const FULL: u32 = u32::MAX;
        match color {
            LcdColor::Black => self.blit_rows(ys, xs, DrawMode::Copy, |_| |_, _| [0, FULL]),
            LcdColor::White => self.blit_rows(ys, xs, DrawMode::Copy, |_| |_, _| [FULL; 2]),
            LcdColor::Xor => self.blit_rows(ys, xs, DrawMode::Xor, |_| |_, _| [FULL; 2]),
            LcdColor::Pattern(rows) => self.blit_rows(ys, xs, DrawMode::Copy, |y| {
                let row = (y & 7) as usize;
                let bits = [rows[row], rows[row + 8]].map(|byte| u32::from_ne_bytes([byte; 4]));
                move |_, _| bits
            }),
            LcdColor::Clear => {
                // A fully clipped clear must not allocate a mask or change the color plane.
                let Some(window) = self.state.window(ys, xs) else {
                    return;
                };
                let state = std::mem::take(&mut self.state);
                for y in window.ys.clone() {
                    let start = y as usize * self.stride;
                    let stencil = state.stencil_row(y);
                    for word in window.words.clone() {
                        let drawn = window.bits(word) & stencil(word * 32);
                        if drawn != 0 {
                            let bytes = &mut self.ensure_mask(true)[start + word as usize * 4..];
                            let bytes = bytes.first_chunk_mut().expect("a whole word");
                            *bytes = (u32::from_ne_bytes(*bytes) & !drawn.to_be()).to_ne_bytes();
                        }
                    }
                }
                self.state = state;
            }
        }
    }

    fn paint_where(
        &mut self,
        y: i32,
        xs: Range<i32>,
        color: LcdColor,
        covered: impl Fn(i32) -> bool,
    ) {
        let mut start = xs.start;
        for x in xs.clone() {
            if !covered(x) {
                if start < x {
                    self.paint_span(y, start..x, color);
                }
                start = x + 1;
            }
        }
        self.paint_span(y, start..xs.end, color);
    }

    /// Translates a shape-local span before clipping to the target.
    fn clipped(&self, x: i32, span: Range<i32>) -> Range<i32> {
        let column =
            |at: i32| (i64::from(x) + i64::from(at)).clamp(0, i64::from(self.width)) as i32;
        column(span.start)..column(span.end)
    }

    /// Composites an in-bounds rectangle. For each row, the sampler receives a
    /// word-aligned destination column and a writable mask. Only those bits of
    /// the returned `[color, opacity]` words participate in the draw mode.
    pub(super) fn blit_rows<S: Fn(i32, u32) -> [u32; 2]>(
        &mut self,
        ys: Range<i32>,
        xs: Range<i32>,
        mode: DrawMode,
        source: impl Fn(i32) -> S,
    ) {
        let Some(window) = self.state.window(ys, xs) else {
            return;
        };
        let data = self.data.bytes_mut();
        let mut mask = self.mask.as_mut().map(Plane::bytes_mut);
        let words = window.words.start as usize * 4..window.words.end as usize * 4;
        for y in window.ys.clone() {
            let start = y as usize * self.stride;
            let row = start + words.start..start + words.end;
            let mut mask = mask
                .as_mut()
                .map(|mask| mask[row.clone()].chunks_exact_mut(4));
            let (source, stencil) = (source(y), self.state.stencil_row(y));
            for (word, bytes) in window.words.clone().zip(data[row].chunks_exact_mut(4)) {
                let writable = window.bits(word) & stencil(word * 32);
                let [color, opacity] = source(word * 32, writable);
                let drawn = opacity & writable;
                let old = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                let (drawn, ink) = match mode {
                    DrawMode::Copy => (drawn, color),
                    DrawMode::WhiteTransparent => (drawn & !color, 0),
                    DrawMode::BlackTransparent => (drawn & color, u32::MAX),
                    DrawMode::FillWhite => (drawn, u32::MAX),
                    DrawMode::FillBlack => (drawn, 0),
                    DrawMode::Xor => (drawn & color, !old),
                    DrawMode::Nxor => (drawn & !color, !old),
                    DrawMode::Inverted => (drawn, !color),
                };
                bytes.copy_from_slice(&(old & !drawn | ink & drawn).to_be_bytes());
                if let Some(bytes) = mask.as_mut().and_then(Iterator::next) {
                    let old = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                    bytes.copy_from_slice(&(old | drawn).to_be_bytes());
                }
            }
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
        let ys = y.max(0)..y.saturating_add(h).min(self.height as i32);
        self.paint_rows(ys, xs, color);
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
            let (start, end) = (a.max(0), c.min(limit as i32 - 1));
            if minor == 0 && !steep {
                if (0..self.height as i32).contains(&b) {
                    self.paint_span(b, start..end + 1, color);
                }
                return;
            }
            let moved = u64::from(start.abs_diff(a)) * minor + major / 2;
            let (mut displacement, mut rest) = ((moved / major) as i64, moved % major);
            for t in start..=end {
                let q = (i64::from(b) + if b <= d { displacement } else { -displacement }) as i32;
                if steep {
                    self.paint_pixel(q, t, color);
                } else {
                    self.paint_pixel(t, q, color);
                }
                rest += minor;
                if rest >= major {
                    rest -= major;
                    displacement += 1;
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
        let low = x1.min(x2).saturating_sub(pad).max(0);
        let high = x1.max(x2).saturating_add(pad).min(self.width as i32 - 1);
        if low > high {
            return;
        }
        for y in y1.min(y2).saturating_sub(pad).max(0)
            ..=y1.max(y2).saturating_add(pad).min(self.height as i32 - 1)
        {
            let v = f64::from(y) - f64::from(y1) - shift;
            // Bound the stroke by its perpendicular distance, allowing one pixel for rounding.
            let (mut start, mut end) = (low, high);
            if dy != 0. {
                let middle = f64::from(x1) + shift + v * dx / dy;
                let half = reach / dy.abs() + 1.;
                start = start.max((middle - half).floor() as i32);
                end = end.min((middle + half).ceil() as i32);
            }
            self.paint_where(y, start..end + 1, color, |x| {
                let u = f64::from(x) - f64::from(x1) - shift;
                let along = u * dx + v * dy;
                match cap {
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
                }
            });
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
        // Signed distance is positive clockwise from the ray.
        let side = |angle: f64| {
            let (sin, cos) = angle.to_radians().sin_cos();
            move |u: f64, v: f64| u * cos + v * sin
        };
        let (from_start, from_end) = (side(start), side(start + sweep));
        let (rx, ry) = (f64::from(w) / 2., f64::from(h) / 2.);
        let (ix, iy) = (rx - f64::from(width), ry - f64::from(width));
        if x.max(0) >= x.saturating_add(w).min(self.width as i32) {
            return;
        }
        for yy in y.max(0)..y.saturating_add(h).min(self.height as i32) {
            let v = f64::from(yy) + 0.5 - f64::from(y) - ry;
            let covers = |column: i32, across: f64, down: f64| {
                let u = f64::from(column) + 0.5 - rx;
                (u / across).powi(2) + (v / down).powi(2) <= 1.
            };
            let spans = rim(
                w,
                |column| covers(column, rx, ry),
                |column| width != 0 && ix > 0. && iy > 0. && covers(column, ix, iy),
            );
            for xs in spans.map(|span| self.clipped(x, span)) {
                if full {
                    self.paint_span(yy, xs, color);
                    continue;
                }
                self.paint_where(yy, xs, color, |xx| {
                    let u = f64::from(xx) + 0.5 - f64::from(x) - rx;
                    let (first, last) = (from_start(u, v), from_end(u, v));
                    if first.abs().min(last.abs()) <= 1e-9 * (u.abs() + v.abs()) {
                        // Near a boundary, test the angle directly to keep both endpoints inclusive.
                        return (u == 0. && v == 0.)
                            || (u.atan2(-v).to_degrees() - start).rem_euclid(360.) <= sweep;
                    }
                    if sweep <= 180. {
                        first > 0. && last < 0.
                    } else {
                        first > 0. || last < 0.
                    }
                });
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
        if x.max(0) >= x.saturating_add(w).min(self.width as i32) {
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
            let spans = rim(
                w,
                |column| inside(f64::from(column) + 0.5, b, 0.),
                |column| width != 0 && inside(f64::from(column) + 0.5, b, f64::from(width)),
            );
            for xs in spans.map(|span| self.clipped(x, span)) {
                self.paint_span(yy, xs, color);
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
        let offset = self.to_target(0, 0);
        let corner =
            |&(x, y): &(i32, i32)| [x.saturating_add(offset[0]), y.saturating_add(offset[1])];
        for [_, y] in points.iter().map(corner) {
            low = low.min(y);
            high = high.max(y);
        }
        // Keep ordinary rows on the stack, even for contours with many vertices.
        let mut inline = [(0, 0); 8];
        let mut spill = Vec::new();
        for y in low.max(0)..high.min(self.height as i32) {
            let mut count = 0;
            spill.clear();
            let mut prev = corner(&points[points.len() - 1]);
            for next in points.iter().map(corner) {
                if (prev[1] <= y) != (next[1] <= y) {
                    let (a, b, dir) = if prev[1] < next[1] {
                        (prev, next, 1isize)
                    } else {
                        (next, prev, -1)
                    };
                    // First column whose center is on or beyond the intersection: ceil(x_intersection - 1/2).
                    let dy = i64::from(b[1]) - i64::from(a[1]);
                    let dx = i64::from(b[0]) - i64::from(a[0]);
                    let halves = 2 * (i64::from(y) - i64::from(a[1])) + 1;
                    // An edge spanning the full i32 range can overflow the 64-bit numerator.
                    let back = match halves.checked_mul(dx).and_then(|n| dy.checked_sub(n)) {
                        Some(n) => n.div_euclid(2 * dy),
                        None => {
                            let n = i128::from(dy) - i128::from(halves) * i128::from(dx);
                            n.div_euclid(2 * i128::from(dy)) as i64
                        }
                    };
                    let col = i64::from(a[0]) - back;
                    let crossing = (col.clamp(0, i64::from(self.width)) as i32, dir);
                    if count < inline.len() {
                        inline[count] = crossing;
                        count += 1;
                    } else {
                        if spill.is_empty() {
                            spill.reserve(2 * inline.len());
                            spill.extend_from_slice(&inline);
                        }
                        spill.push(crossing);
                    }
                }
                prev = next;
            }
            let crossings = if spill.is_empty() {
                &mut inline[..count]
            } else {
                spill.as_mut_slice()
            };
            crossings.sort_unstable();
            let (mut left, mut winding) = (0, 0isize);
            for &(right, delta) in crossings.iter() {
                if match rule {
                    PolygonFillRule::EvenOdd => winding % 2 != 0,
                    PolygonFillRule::NonZero => winding != 0,
                } {
                    self.paint_span(y, left..right, color);
                }
                winding += delta;
                left = right;
            }
        }
    }

    /// Blits from the source bitmap immediately, placing its top-left corner at `(x, y)`.
    pub fn draw_bitmap(&mut self, src: &Bitmap, x: i32, y: i32, flip: BitmapFlip, mode: DrawMode) {
        let [x, y] = self.to_target(x, y);
        let xs = x.max(0)..x.saturating_add(src.width as i32).min(self.width as i32);
        if xs.is_empty() {
            return;
        }
        let ys = y.max(0)..y.saturating_add(src.height as i32).min(self.height as i32);
        let planes = src.planes();
        let row = |yy| {
            planes.row(if matches!(flip, BitmapFlip::Y | BitmapFlip::XY) {
                src.height as i32 - 1 - (yy - y)
            } else {
                yy - y
            })
        };
        if matches!(flip, BitmapFlip::X | BitmapFlip::XY) {
            let last = src.width as i32 - 32;
            self.blit_rows(ys, xs, mode, |yy| {
                let row = row(yy);
                move |xx, _| row.bits(last - (xx - x)).map(u32::reverse_bits)
            });
        } else {
            self.blit_rows(ys, xs, mode, |yy| {
                let row = row(yy);
                move |xx, _| row.bits(xx - x)
            });
        }
    }

    /// Copies `[x, y, width, height]` from the source to logical `at`, magnifying
    /// each texel to a `scale` × `scale` block of pixels.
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
        let ys = extent(y, h, at[1], src.height, self.height);
        let planes = src.planes();
        self.blit_rows(ys, xs, mode, |yy| {
            let sy = (i64::from(y) + (i64::from(yy) - i64::from(at[1])) / scale) as i32;
            let row = planes.row(sy);
            move |xx, _| {
                let from = i64::from(xx) - i64::from(at[0]);
                if scale == 1 {
                    return row.bits((i64::from(x) + from) as i32);
                }
                // A clipped word can start partway through a magnified texel.
                let first = from.div_euclid(scale);
                let mut texels = row.bits((i64::from(x) + first) as i32);
                let mut start = first * scale - from;
                let mut result = [0; 2];
                while start < 32 {
                    let end = start + scale;
                    let run = leading(end.min(32) as i32) & !leading(start.max(0) as i32);
                    for (all, texels) in result.iter_mut().zip(&mut texels) {
                        *all |= if *texels >> 31 == 0 { 0 } else { run };
                        *texels <<= 1;
                    }
                    start = end;
                }
                result
            }
        });
    }

    /// Nearest-neighbor affine blit. The fractional source anchor (`0.5, 0.5` for center)
    /// lands at `(x, y)`. Positive degrees rotate clockwise; negative scales reflect.
    /// Zero scale on either axis or any non-finite input draws nothing.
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
        let ys = (top.floor() as i32).max(0)..(bottom.ceil() as i32).min(self.height as i32);
        self.blit_rows(ys, xs, mode, |yy| {
            let v = f64::from(yy) + 0.5 - f64::from(y);
            move |xx, wanted| {
                gather(wanted, |i| {
                    let u = f64::from(xx + i) + 0.5 - f64::from(x);
                    src.under(
                        (u * cos + v * sin) / sx + ax,
                        (-u * sin + v * cos) / sy + ay,
                    )
                })
            }
        });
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
