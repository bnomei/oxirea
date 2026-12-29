//! Nine-slice panels and tile grids under clipping. Small targets expose which
//! borders and atlas cells survive when the layout extends beyond the bitmap.

use oxirea::monochrome::{
    Bitmap, DrawMode,
    LcdColor::{Black, Clear, White},
    TileGrid,
};
use std::sync::Arc;

#[test]
fn stretched_slices_visit_shared_borders_once_and_preserve_masks() {
    let mut src = Bitmap::new(5, 5, White);
    src.set_pixel(2, 2, Clear);
    src.set_pixel(4, 0, Black);
    let mut dst = Bitmap::new(8, 7, Black);
    dst.set_draw_offset(3, -2);
    dst.set_target_clip_rect([1, 0, 7, 7]);
    let mut stencil = Bitmap::new(3, 1, White);
    stencil.set_pixel(0, 0, Black);
    dst.set_stencil(Some(Arc::new(stencil)), true);
    dst.draw_nine_slice(&src, [-3, 2, 8, 7], [2; 4], DrawMode::Xor);
    for y in 0..7 {
        for x in 0..8 {
            let center = (2..6).contains(&x) && (2..5).contains(&y);
            let painted = x >= 1 && x % 3 != 0 && !center && (x, y) != (7, 0);
            assert_eq!(
                dst.pixel(x, y),
                if painted { White } else { Black },
                "{x},{y}"
            );
        }
    }
}

#[test]
fn undersize_keeps_leading_border_then_outermost_trailing_pixels() {
    let mut src = Bitmap::new(5, 5, Black);
    for (x, y) in [(0, 0), (1, 4), (4, 1)] {
        src.set_pixel(x, y, White);
    }
    let mut dst = Bitmap::new(3, 3, Clear);
    dst.draw_nine_slice(&src, [0, 0, 3, 3], [2; 4], DrawMode::Copy);
    for (y, v) in [0, 1, 4].into_iter().enumerate() {
        for (x, u) in [0, 1, 4].into_iter().enumerate() {
            assert_eq!(dst.pixel(x as i32, y as i32), src.pixel(u, v));
        }
    }
    let original = dst.data().to_vec();
    dst.draw_nine_slice(
        &src,
        [0, 0, i32::MAX, i32::MAX],
        [3; 4],
        DrawMode::FillWhite,
    );
    assert_eq!(dst.data(), original);
}

#[test]
fn tile_grid_crops_cells_and_reads_current_indices() {
    let mut atlas = Bitmap::new(5, 5, Black);
    atlas.set_pixel(3, 1, Clear); // bottom-right of tile 1
    atlas.set_pixel(1, 2, White); // top-right of tile 2
    let mut indices = [1, 0, 4, 2];
    let mut dst = Bitmap::new(7, 5, Clear);
    dst.set_draw_offset(2, 1);
    dst.set_target_clip_rect([0, 0, 7, 3]);
    let mut stencil = Bitmap::new(4, 1, White);
    stencil.set_pixel(2, 0, Black);
    dst.set_stencil(Some(Arc::new(stencil)), true);
    let draw = |dst: &mut Bitmap, indices: &[u32]| {
        let grid = TileGrid {
            atlas: &atlas,
            tile_size: [2, 2],
            columns: 3,
            indices,
        };
        dst.draw_tile_grid(grid, [-2, -1], [-1, 0, 5, 4], DrawMode::Inverted);
    };
    draw(&mut dst, &indices);
    for y in 0..5 {
        for x in 0..7 {
            let expected = match (x, y) {
                (3, 1) => White,
                (1, 2) => Black,
                _ => Clear,
            };
            assert_eq!(dst.pixel(x, y), expected, "{x},{y}");
        }
    }
    indices[0] = 0;
    draw(&mut dst, &indices);
    assert_eq!(dst.pixel(1, 1), White);
}

#[test]
fn enormous_logical_extents_only_draw_target_pixels() {
    let mut src = Bitmap::new(3, 3, Black);
    src.set_pixel(1, 1, White);
    let mut dst = Bitmap::new(2, 2, Clear);
    dst.draw_nine_slice(&src, [-1, -1, i32::MAX, i32::MAX], [1; 4], DrawMode::Copy);
    let grid = TileGrid {
        atlas: &src,
        tile_size: [1, 1],
        columns: u32::MAX,
        indices: &[0],
    };
    // Empty intersections and tiles larger than the atlas must preserve the panel.
    dst.draw_nine_slice(&src, [2, 0, 4, 2], [1; 4], DrawMode::Copy);
    for (tile_size, at) in [([0, 1], [0, 0]), ([4, 1], [0, 0]), ([1, 1], [0, 2])] {
        dst.draw_tile_grid(
            TileGrid { tile_size, ..grid },
            at,
            [0, 0, 2, 2],
            DrawMode::Copy,
        );
    }
    dst.draw_tile_grid(
        grid,
        [i32::MIN, 0],
        [0, 0, i32::MAX, i32::MAX],
        DrawMode::Copy,
    );
    for y in 0..2 {
        for x in 0..2 {
            assert_eq!(dst.pixel(x, y), White);
        }
    }
}
