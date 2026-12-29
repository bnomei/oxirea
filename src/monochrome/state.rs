//! Target-local drawing coordinates and write masks. Raw plane access bypasses both.

use super::raster::leading;
use super::{Bitmap, LcdColor};
use std::ops::Range;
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

    /// Intersects an in-bounds rectangle with the drawing clip. Empty columns
    /// have no word range; empty rows yield an empty iterator.
    pub(super) fn window(&self, ys: Range<i32>, xs: Range<i32>) -> Option<Window> {
        let [left, top, right, bottom] = self.clip.unwrap_or([0, 0, i32::MAX, i32::MAX]);
        let (start, end) = (xs.start.max(left), xs.end.min(right));
        (start < end).then(|| {
            let words = start / 32..(end - 1) / 32 + 1;
            Window {
                ys: ys.start.max(top)..ys.end.min(bottom),
                head: !leading(start - words.start * 32),
                tail: leading(end - (words.end - 1) * 32),
                words,
            }
        })
    }

    /// Word-wide equivalent of the stencil check in [`Self::allows`].
    pub(super) fn stencil_row(&self, y: i32) -> impl Fn(i32) -> u32 + '_ {
        let stencil = self.stencil.as_ref().map(|(image, tiled)| {
            let [width, height] = [image.width(), image.height()].map(|n| n as i32);
            let exists = width > 0 && height > 0 && (*tiled || y < height);
            let row = exists.then(|| image.planes().row(y % height));
            (row, width, *tiled)
        });
        move |x| match stencil {
            None => u32::MAX,
            Some((None, ..)) => 0,
            Some((Some(row), width, true)) => {
                let [color, opacity] = row.repeated(x, width);
                color & opacity
            }
            Some((Some(row), width, false)) => {
                let [color, opacity] = row.bits(x);
                color & opacity & leading(width - x)
            }
        }
    }
}

/// A clipped rectangle and the 32-pixel words that its rows touch.
pub(super) struct Window {
    pub ys: Range<i32>,
    pub words: Range<i32>,
    head: u32,
    tail: u32,
}

impl Window {
    /// Both edge masks apply when the entire span fits in one word.
    pub(super) fn bits(&self, word: i32) -> u32 {
        let mut bits = u32::MAX;
        if word == self.words.start {
            bits &= self.head;
        }
        if word == self.words.end - 1 {
            bits &= self.tail;
        }
        bits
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

    /// Checks whether two opaque pixels overlap inside `area = [x,y,width,height]`.
    /// `other_at` places the top left of `other`. Both positions use this bitmap's coordinates.
    /// The test ignores color, draw offsets, clips, stencils and padding.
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
        let (mine, theirs) = (self.planes(), other.planes());
        !xs.is_empty()
            && ys.into_iter().any(|y| {
                let (mine, theirs) = (mine.row(y as i32), theirs.row((y - dy) as i32));
                xs.clone().step_by(32).any(|x| {
                    let [[_, a], [_, b]] = [mine.bits(x as i32), theirs.bits((x - dx) as i32)];
                    a & b & leading((xs.end - x).min(32) as i32) != 0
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

    /// Replaces the clip with `[x,y,width,height]` in target pixels, ignoring the
    /// draw offset. A nonpositive width or height makes the clip empty.
    pub fn set_target_clip_rect(&mut self, [x, y, w, h]: [i32; 4]) {
        self.state.clip = Some([x, y, x.saturating_add(w.max(0)), y.saturating_add(h.max(0))]);
    }

    /// Removes the rectangular clip. The bitmap bounds and any stencil still apply.
    pub fn clear_clip_rect(&mut self) {
        self.state.clip = None;
    }

    /// Accept writes only at opaque white stencil pixels, anchored at the target's
    /// top left. A tiled stencil repeats; outside an untiled stencil no pixels draw.
    /// An empty stencil admits no pixels; `None` removes the stencil. The source
    /// bitmap's transparency is still checked independently.
    pub fn set_stencil(&mut self, stencil: Option<Arc<Bitmap>>, tiled: bool) {
        self.state.stencil = stencil.map(|s| (s, tiled));
    }

    /// Samples an 8 × 8 tile starting at bitmap pixel `(x, y)`. Out-of-bounds
    /// samples are transparent. The resulting pattern repeats from the target origin.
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
