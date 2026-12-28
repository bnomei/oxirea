//! Target-local drawing coordinates and write masks. Raw plane access bypasses both.

use super::{Bitmap, LcdColor};
use std::sync::Arc;

#[derive(Clone, Debug, Default)]
pub(super) struct DrawingState {
    offset: [i32; 2],
    clip: Option<[i32; 4]>,
    stencil: Option<(Arc<Bitmap>, bool)>,
}

impl DrawingState {
    pub(super) fn allows(&self, x: i32, y: i32) -> bool {
        if let Some([l, t, r, b]) = self.clip {
            if x < l || x >= r || y < t || y >= b {
                return false;
            }
        }
        let Some((image, tiled)) = &self.stencil else {
            return true;
        };
        let (x, y) = if *tiled {
            if image.width() == 0 || image.height() == 0 {
                return false;
            }
            (
                x.rem_euclid(image.width() as i32),
                y.rem_euclid(image.height() as i32),
            )
        } else {
            (x, y)
        };
        image.pixel(x, y) == LcdColor::White
    }
}

impl Bitmap {
    /// Replace coverage using another bitmap's opaque white pixels. Size mismatch
    /// returns false and leaves this bitmap unchanged. Neither color plane changes.
    pub fn set_mask_from(&mut self, mask: &Bitmap) -> bool {
        if self.width() != mask.width() || self.height() != mask.height() {
            return false;
        }
        let out = self.ensure_mask(false);
        out.copy_from_slice(mask.data());
        if let Some(coverage) = mask.mask() {
            for (out, &covered) in out.iter_mut().zip(coverage) {
                *out &= covered;
            }
        }
        true
    }

    /// Checks whether any two opaque texels overlap. `other_at` places `other`
    /// relative to this bitmap's top-left corner; `area` limits the query in the
    /// same coordinates. Ignores paint, drawing offsets, stencils and row padding.
    pub fn overlaps_mask(&self, other: &Bitmap, other_at: [i32; 2], area: [i32; 4]) -> bool {
        let [dx, dy] = other_at.map(i64::from);
        let [x, y, w, h] = area.map(i64::from);
        let xs = x.max(0).max(dx)
            ..(x + w)
                .min(i64::from(self.width()))
                .min(dx + i64::from(other.width()));
        let ys = y.max(0).max(dy)
            ..(y + h)
                .min(i64::from(self.height()))
                .min(dy + i64::from(other.height()));
        !xs.is_empty()
            && ys.into_iter().any(|y| {
                xs.clone().any(|x| {
                    self.pixel(x as i32, y as i32) != LcdColor::Clear
                        && other.pixel((x - dx) as i32, (y - dy) as i32) != LcdColor::Clear
                })
            })
    }

    pub(super) fn to_target(&self, x: i32, y: i32) -> [i32; 2] {
        [
            x.saturating_add(self.state.offset[0]),
            y.saturating_add(self.state.offset[1]),
        ]
    }

    /// Sets the logical drawing origin in target pixels. Reads and direct writes
    /// through the packed planes always use the bitmap's physical coordinates.
    pub fn set_draw_offset(&mut self, x: i32, y: i32) {
        self.state.offset = [x, y];
    }

    /// Restricts drawing to a logical `[x,y,width,height]` rectangle, translated
    /// once at installation. A later camera move leaves the clip in place.
    pub fn set_clip_rect(&mut self, [x, y, w, h]: [i32; 4]) {
        let [x, y] = self.to_target(x, y);
        self.set_target_clip_rect([x, y, w, h]);
    }

    /// Restricts drawing to an absolute rectangle, unaffected by the draw offset.
    pub fn set_target_clip_rect(&mut self, [x, y, w, h]: [i32; 4]) {
        self.state.clip = Some([x, y, x.saturating_add(w.max(0)), y.saturating_add(h.max(0))]);
    }

    /// Removes the rectangular clip. The bitmap bounds and any stencil still apply.
    pub fn clear_clip_rect(&mut self) {
        self.state.clip = None;
    }

    /// Accept writes only at opaque white stencil pixels, anchored at the target's
    /// top left. A tiled stencil repeats; outside an untiled stencil no pixels draw.
    /// The source bitmap's transparency is still checked independently.
    pub fn set_stencil(&mut self, stencil: Option<Arc<Bitmap>>, tiled: bool) {
        self.state.stencil = stencil.map(|s| (s, tiled));
    }

    /// Samples an 8 × 8 tile as ink and coverage; out-of-bounds pixels are transparent.
    pub fn pattern_at(&self, x: i32, y: i32) -> LcdColor {
        let mut rows = [0; 16];
        for j in 0..8 {
            for i in 0..8 {
                let bit = 128 >> i;
                let c = self.pixel(x.saturating_add(i), y.saturating_add(j));
                if c != LcdColor::Clear {
                    rows[j as usize + 8] |= bit;
                }
                if c == LcdColor::White {
                    rows[j as usize] |= bit;
                }
            }
        }
        LcdColor::Pattern(rows)
    }
}
