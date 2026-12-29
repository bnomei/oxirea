//! Tiled, transformed and stippled one-bit blits.

use super::raster::gather;
use super::{Bitmap, BitmapFlip, DrawMode, LcdColor};

/// Source-to-destination affine rows: `[[a,b,tx],[c,d,ty]]` maps `(u,v)` to
/// `(a*u+b*v+tx, c*u+d*v+ty)`. Coordinates refer to pixel edges.
pub type BitmapAffine = [[f32; 3]; 2];

const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

fn coverage(level: f32) -> u8 {
    (level.clamp(0., 1.) * 16.).round() as u8
}

/// Repeats one Bayer row twice to align stipple and pattern ink in target space.
fn bayer_row(y: usize, count: u8) -> u8 {
    (0..8).fold(0, |row, x| {
        row | u8::from(BAYER[y % 4][x % 4] < count) << (7 - x)
    })
}

/// An opaque gray ink made from a repeating 4×4 Bayer pattern. `white` is the
/// white fraction, rounded to sixteenths and clamped to 0..=1 (NaN is black).
pub fn ordered_dither_pattern(white: f32) -> LcdColor {
    let count = coverage(white);
    let mut rows = [255; 16];
    for (y, row) in rows[..8].iter_mut().enumerate() {
        *row = bayer_row(y, count);
    }
    LcdColor::Pattern(rows)
}

struct Projection {
    matrix: [[f64; 3]; 2],
    det: f64,
    bounds: [f64; 4],
}

impl Projection {
    fn new(src: &Bitmap, matrix: BitmapAffine) -> Option<Self> {
        let matrix = matrix.map(|row| row.map(f64::from));
        let [[a, b, tx], [c, d, ty]] = matrix;
        let det = a * d - b * c;
        if det == 0. || !matrix.iter().flatten().all(|n| n.is_finite()) {
            return None;
        }
        let (w, h) = (f64::from(src.width()), f64::from(src.height()));
        let extent = |p: f64, q: f64, t: f64| {
            let (p, q) = (p * w, q * h);
            [
                (p.min(0.) + q.min(0.) + t).floor(),
                (p.max(0.) + q.max(0.) + t).ceil(),
            ]
        };
        let [left, right] = extent(a, b, tx);
        let [top, bottom] = extent(c, d, ty);
        Some(Self {
            matrix,
            det,
            bounds: [left, top, right, bottom],
        })
    }

    fn draw(&self, dst: &mut Bitmap, src: &Bitmap, mode: DrawMode, origin: [f64; 2]) {
        let [[a, b, tx], [c, d, ty]] = self.matrix;
        let [left, top, right, bottom] = self.bounds;
        let [ox, oy] = origin;
        let xs = ((left - ox) as i32).max(0)..((right - ox) as i32).min(dst.width() as i32);
        if xs.is_empty() {
            return;
        }
        let ys = ((top - oy) as i32).max(0)..((bottom - oy) as i32).min(dst.height() as i32);
        dst.blit_rows(ys, xs, mode, |y| {
            let q = (oy - ty) + f64::from(y) + 0.5;
            move |x, wanted| {
                gather(wanted, |i| {
                    let p = (ox - tx) + f64::from(x + i) + 0.5;
                    src.under((d * p - b * q) / self.det, (a * q - c * p) / self.det)
                })
            }
        });
    }
}

impl Bitmap {
    /// Repeats `src` within `[x,y,width,height]`. `phase` is the source offset
    /// at the rectangle's top-left, before reflection; clipping does not shift it.
    pub fn tile_bitmap(
        &mut self,
        src: &Bitmap,
        rect: [i32; 4],
        phase: [i32; 2],
        flip: BitmapFlip,
        mode: DrawMode,
    ) {
        let [x, y, w, h] = rect;
        let [x, y] = self.to_target(x, y);
        if src.width() == 0 || src.height() == 0 || h <= 0 {
            return;
        }
        let xs = x.max(0)..x.saturating_add(w).min(self.width() as i32);
        if xs.is_empty() {
            return;
        }
        let sample = |pos: i32, base: i32, offset: i32, size: u32, reflected| {
            let i = (i64::from(pos) - i64::from(base) + i64::from(offset))
                .rem_euclid(i64::from(size)) as i32;
            if reflected {
                size as i32 - 1 - i
            } else {
                i
            }
        };
        let ys = y.max(0)..y.saturating_add(h).min(self.height() as i32);
        let (planes, width) = (src.planes(), src.width() as i32);
        self.blit_rows(ys, xs, mode, |yy| {
            let v = sample(
                yy,
                y,
                phase[1],
                src.height(),
                matches!(flip, BitmapFlip::Y | BitmapFlip::XY),
            );
            let row = planes.row(v);
            move |xx, _| {
                let reflected = matches!(flip, BitmapFlip::X | BitmapFlip::XY);
                let u = sample(xx, x, phase[0], src.width(), reflected);
                if reflected {
                    // After reversal, column u must be the leftmost bit.
                    row.repeated(u - 31, width).map(u32::reverse_bits)
                } else {
                    row.repeated(u, width)
                }
            }
        });
    }

    /// Inverse-samples source texels at destination pixel centers. A singular
    /// or non-finite matrix draws nothing.
    pub fn draw_affine(&mut self, src: &Bitmap, matrix: BitmapAffine, mode: DrawMode) {
        if let Some(p) = Projection::new(src, matrix) {
            let origin = self.to_target(0, 0).map(|v| -f64::from(v));
            p.draw(self, src, mode, origin);
        }
    }

    /// Crops to the enclosing integer pixel bounds, leaving uncovered pixels
    /// transparent. Integer translation has no effect on this cropped image.
    /// The result starts with no draw offset, clip or stencil.
    ///
    /// Returns `None` for singular or non-finite matrices or dimensions above
    /// `i32::MAX`. A valid transform of an empty source returns a 0 × 0 bitmap.
    pub fn transformed_bitmap(&self, mut matrix: BitmapAffine) -> Option<Self> {
        for row in &mut matrix {
            row[2] = row[2].fract();
        }
        let p = Projection::new(self, matrix)?;
        if self.width() == 0 || self.height() == 0 {
            return Some(Self::new(0, 0, LcdColor::Clear));
        }
        let [left, top, right, bottom] = p.bounds;
        let (w, h) = (right - left, bottom - top);
        if w > f64::from(i32::MAX) || h > f64::from(i32::MAX) {
            return None;
        }
        let mut dst = Self::new(w as u32, h as u32, LcdColor::Clear);
        p.draw(&mut dst, self, DrawMode::Copy, [left, top]);
        Some(dst)
    }

    /// Creates a tightly bounded bitmap, scaling each source axis before a
    /// clockwise rotation in degrees. Negative scales reflect the source.
    /// Zero scales, non-finite inputs and results too large for
    /// [`Self::transformed_bitmap`] return `None`.
    pub fn rotated_bitmap(&self, degrees: f32, scale_x: f32, scale_y: f32) -> Option<Self> {
        let (sin, cos) = match f64::from(degrees).rem_euclid(360.) {
            0. => (0., 1.),
            90. => (1., 0.),
            180. => (0., -1.),
            270. => (-1., 0.),
            angle => angle.to_radians().sin_cos(),
        };
        self.transformed_bitmap([
            [cos as f32 * scale_x, -sin as f32 * scale_y, 0.],
            [sin as f32 * scale_x, cos as f32 * scale_y, 0.],
        ])
    }

    /// Draws through the same target-anchored Bayer pattern as [`ordered_dither_pattern`].
    /// `opacity` is clamped to 0..=1 and rounded to sixteenths (NaN skips all).
    /// Both the stipple and the source mask must admit a pixel for it to draw.
    pub fn draw_faded(&mut self, src: &Bitmap, x: i32, y: i32, opacity: f32, mode: DrawMode) {
        let count = coverage(opacity);
        if count == 0 {
            return;
        }
        let [x, y] = self.to_target(x, y);
        let xs = x.max(0)
            ..x.saturating_add(src.width() as i32)
                .min(self.width() as i32);
        if xs.is_empty() {
            return;
        }
        let ys = y.max(0)
            ..y.saturating_add(src.height() as i32)
                .min(self.height() as i32);
        let planes = src.planes();
        self.blit_rows(ys, xs, mode, |yy| {
            let row = planes.row(yy - y);
            let stipple = u32::from_ne_bytes([bayer_row(yy as usize, count); 4]);
            move |xx, _| {
                let [color, opacity] = row.bits(xx - x);
                [color, opacity & stipple]
            }
        });
    }
}
