//! Immediate layouts over borrowed pixels and tile indices.

use super::raster::gather;
use super::{Bitmap, DrawMode};

/// A row-major map over a tightly packed bitmap atlas. No tile state is retained.
#[derive(Clone, Copy, Debug)]
pub struct TileGrid<'a> {
    /// Atlas of equal-sized tiles, numbered from zero across each row.
    pub atlas: &'a Bitmap,
    /// Tile width and height. Partial tiles at the right and bottom are ignored.
    pub tile_size: [u32; 2],
    /// Map width in cells. The final row may contain fewer cells.
    pub columns: u32,
    /// One atlas index per cell. Out-of-range indices leave the target unchanged.
    pub indices: &'a [u32],
}

// Return the half-open interval of target pixels covered by a logical extent.
fn extent(origin: i32, length: i32, bound: u32) -> std::ops::Range<i32> {
    origin.max(0)..origin.saturating_add(length.max(0)).min(bound as i32)
}

fn slice_sample(pos: i32, dst: i32, src: i32, first: i32, last: i32) -> i32 {
    if pos < first {
        pos
    } else if dst - pos <= last {
        src - (dst - pos)
    } else {
        let center = i64::from(pos - first) * i64::from(src - first - last);
        first + (center / i64::from(dst - first - last)) as i32
    }
}

impl Bitmap {
    /// Draws `src` into logical `[x,y,width,height]` with fixed pixel borders
    /// `[left,top,right,bottom]`. Interior spans stretch with nearest sampling;
    /// each destination pixel is visited once, including where two borders meet.
    /// Clipping preserves the stretch computed for the full rectangle. Transparent
    /// source pixels leave the destination unchanged.
    ///
    /// For undersized targets the left/top borders take priority, then the
    /// outermost right/bottom pixels. Invalid borders (negative or leaving no
    /// source center) and nonpositive destination dimensions draw nothing.
    pub fn draw_nine_slice(
        &mut self,
        src: &Bitmap,
        rect: [i32; 4],
        borders: [i32; 4],
        mode: DrawMode,
    ) {
        let [x, y, w, h] = rect;
        let [l, t, r, b] = borders;
        let (sw, sh) = (src.width() as i32, src.height() as i32);
        if borders.iter().any(|&n| n < 0) || l.saturating_add(r) >= sw || t.saturating_add(b) >= sh
        {
            return;
        }
        let [x, y] = self.to_target(x, y);
        let xs = extent(x, w, self.width());
        if xs.is_empty() {
            return;
        }
        self.blit_rows(extent(y, h, self.height()), xs, mode, |yy| {
            let v = slice_sample(yy - y, h, sh, t, b);
            move |xx, wanted| {
                gather(wanted, |i| {
                    src.pixel(slice_sample(xx + i - x, w, sw, l, r), v)
                })
            }
        });
    }

    /// Places the grid's top left at `at`. Both `at` and `visible = [x,y,width,height]`
    /// use logical pixels, not cell indices. Only cells intersecting both `visible`
    /// and the target are visited. Boundary cells are cropped, not shifted. The drawing
    /// clip, stencil, source mask and mode apply. Zero tile dimensions or columns draw nothing.
    pub fn draw_tile_grid(
        &mut self,
        grid: TileGrid<'_>,
        at: [i32; 2],
        visible: [i32; 4],
        mode: DrawMode,
    ) {
        let [tw, th] = grid.tile_size;
        if tw == 0 || th == 0 || grid.columns == 0 {
            return;
        }
        let (ac, ar) = (grid.atlas.width() / tw, grid.atlas.height() / th);
        if ac == 0 || ar == 0 {
            return;
        }
        let [x, y, w, h] = visible;
        let [vx, vy] = self.to_target(x, y);
        let [ox, oy] = self.to_target(at[0], at[1]);
        let mut xs = extent(vx, w, self.width());
        let mut ys = extent(vy, h, self.height());
        xs.start = xs.start.max(ox);
        ys.start = ys.start.max(oy);
        if xs.is_empty() || ys.is_empty() {
            return;
        }

        let cells = |range: &std::ops::Range<i32>, origin, step| {
            let index = |p| ((i64::from(p) - i64::from(origin)) / i64::from(step)) as usize;
            index(range.start)..index(range.end - 1) + 1
        };
        let cols = cells(&xs, ox, tw);
        let rows = cells(&ys, oy, th);
        let atlas = grid.atlas.planes();
        for (row, tiles) in grid
            .indices
            .chunks(grid.columns as usize)
            .enumerate()
            .skip(rows.start)
            .take(rows.len())
        {
            let top = i64::from(oy) + row as i64 * i64::from(th);
            for (col, &id) in tiles.iter().enumerate().skip(cols.start).take(cols.len()) {
                if id / ac >= ar {
                    continue;
                }
                let (u, v) = ((id % ac * tw) as i32, (id / ac * th) as i32);
                let left = i64::from(ox) + col as i64 * i64::from(tw);
                // Clip before narrowing: a partially visible tile can end beyond i32::MAX.
                let part = |range: &std::ops::Range<i32>, start: i64, size: u32| {
                    i64::from(range.start).max(start) as i32
                        ..i64::from(range.end).min(start + i64::from(size)) as i32
                };
                self.blit_rows(part(&ys, top, th), part(&xs, left, tw), mode, |yy| {
                    let row = atlas.row(v + (i64::from(yy) - top) as i32);
                    move |xx, _| row.bits(u + (i64::from(xx) - left) as i32)
                });
            }
        }
    }
}
