//! Tiled, transformed and dithered blits. Clipping must preserve the source sampling
//! position, while the fade pattern stays anchored to the destination.

use oxirea::monochrome::{
    ordered_dither_pattern, Bitmap, BitmapFlip, DrawMode,
    LcdColor::{Black, Clear, White},
};

#[test]
fn tile_phase_precedes_flip_and_survives_clipping() {
    let mut src = Bitmap::new(3, 2, Black);
    src.set_pixel(2, 1, White);
    src.set_pixel(1, 1, Clear);
    let mut dst = Bitmap::new(6, 3, Clear);
    dst.tile_bitmap(
        &src,
        [-1, 0, 6, 2],
        [-1, 0],
        BitmapFlip::XY,
        DrawMode::Inverted,
    );
    for (x, expected) in [Black, Clear, White, Black, Clear, Clear]
        .into_iter()
        .enumerate()
    {
        assert_eq!(dst.pixel(x as i32, 0), expected);
    }
    assert_eq!(dst.pixel(0, 1), White);
    assert_eq!(dst.pixel(0, 2), Clear);
}

#[test]
fn empty_sources_and_clipped_blits_preserve_destination_coverage() {
    let mut dst = Bitmap::new(2, 2, Clear);
    let empty = Bitmap::new(0, 2, White);
    let src = Bitmap::new(2, 2, White);
    let mode = DrawMode::Copy;
    let cropped = empty.rotated_bitmap(90., 1., 1.).unwrap();
    assert_eq!((cropped.width(), cropped.height()), (0, 0));
    assert!(src.rotated_bitmap(0., f32::MAX, 1.).is_none());
    dst.tile_bitmap(&empty, [0, 0, 2, 2], [0, 0], BitmapFlip::None, mode);
    dst.tile_bitmap(&src, [2, 0, 2, 2], [0, 0], BitmapFlip::None, mode);
    dst.draw_bitmap(&src, -2, 0, BitmapFlip::None, mode);
    dst.draw_region(&src, [0, 0, 2, 2], [0, 0], 0, mode);
    dst.draw_region(&src, [2, 0, 2, 2], [0, 0], 1, mode);
    dst.draw_affine(&src, [[1., 0., 2.], [0., 1., 0.]], mode);
    dst.draw_affine(&src, [[1., 1., 0.], [2., 2., 0.]], mode);
    dst.draw_rotated_bitmap(&src, 0, 0, 0., 0., 0., 0., 1., mode);
    dst.draw_rotated_bitmap(&src, 2, 0, 0., 0., 0., 1., 1., mode);
    dst.draw_faded(&src, -2, 0, 1., mode);
    assert_eq!(dst.mask().unwrap(), [0; 8]);
}

#[test]
fn rotations_keep_the_mark_on_the_correct_side_of_the_anchor() {
    let mut src = Bitmap::new(2, 2, Black);
    src.set_pixel(0, 0, White);
    let mut dst = Bitmap::new(6, 6, Clear);
    for (angle, x, y) in [(0., 3, 3), (30., 3, 3), (180., 2, 2), (-90., 3, 2)] {
        dst.clear(Clear);
        dst.draw_rotated_bitmap(&src, 3, 3, angle, 0., 0., 1., 1., DrawMode::Copy);
        assert_eq!(dst.pixel(x, y), White, "{angle}°");
    }
    for (angle, flip) in [(180., BitmapFlip::XY), (270., BitmapFlip::Y)] {
        let cropped = src.rotated_bitmap(angle, 1., 1.).unwrap();
        dst.clear(Clear);
        dst.draw_bitmap(&src, 0, 0, flip, DrawMode::Copy);
        for y in 0..2 {
            for x in 0..2 {
                assert_eq!(cropped.pixel(x, y), dst.pixel(x, y), "{angle}°");
            }
        }
    }
}

#[test]
fn shear_samples_pixel_centers_and_preserves_transparency() {
    let mut src = Bitmap::new(2, 2, White);
    src.set_pixel(0, 0, Black);
    src.set_pixel(1, 1, Clear);
    let matrix = [[1., 1., 2.], [0., 1., -1.]];
    let transformed = src.transformed_bitmap(matrix).unwrap();
    assert_eq!((transformed.width(), transformed.height()), (4, 2));
    for (y, row) in [[Black, White, Clear, Clear], [Clear, White, Clear, Clear]]
        .into_iter()
        .enumerate()
    {
        for (x, color) in row.into_iter().enumerate() {
            assert_eq!(transformed.pixel(x as i32, y as i32), color);
        }
    }
    let mut dst = Bitmap::new(6, 1, Black);
    dst.draw_affine(&src, matrix, DrawMode::Xor);
    assert_eq!(dst.data()[0], 0x10);
}

#[test]
fn quarter_turn_scales_source_axes_and_keeps_mask_holes() {
    let mut src = Bitmap::new(3, 1, White);
    src.set_pixel(0, 0, Black);
    src.set_pixel(2, 0, Clear);
    let result = src.rotated_bitmap(-270., -2., 1.).unwrap();
    assert_eq!((result.width(), result.height()), (1, 6));
    for (y, expected) in [Clear, Clear, White, White, Black, Black]
        .into_iter()
        .enumerate()
    {
        assert_eq!(result.pixel(0, y as i32), expected);
    }
    assert!(src.rotated_bitmap(1., 1., 0.).is_none());
    assert!(src.rotated_bitmap(f32::NAN, 1., 1.).is_none());
}

#[test]
fn bayer_fade_matches_gray_ink_at_destination_and_honors_mask() {
    let mut src = Bitmap::new(6, 5, Black);
    src.set_pixel(1, 1, Clear);
    for count in 0..=16 {
        let opacity = count as f32 / 16.;
        let mut dst = Bitmap::new(4, 4, Clear);
        dst.draw_faded(&src, -1, -1, opacity, DrawMode::Inverted);
        let ink = Bitmap::new(4, 4, ordered_dither_pattern(opacity));
        let mut whites = 0;
        for y in 0..4 {
            for x in 0..4 {
                let visible = ink.pixel(x, y) == White;
                whites += i32::from(visible);
                assert_eq!(
                    dst.pixel(x, y),
                    if visible && (x, y) != (0, 0) {
                        White
                    } else {
                        Clear
                    }
                );
            }
        }
        assert_eq!(whites, count);
    }
}

#[test]
fn all_blits_translate_once_and_obey_target_clip_and_stencil() {
    let src = Bitmap::new(3, 1, White);
    let mut stencil = Bitmap::new(2, 1, Black);
    stencil.set_pixel(1, 0, White);
    let mut target = Bitmap::new(8, 3, Black);
    target.set_draw_offset(2, 0);
    target.set_target_clip_rect([0, 0, 5, 3]);
    target.set_stencil(Some(stencil.into()), true);
    target.tile_bitmap(&src, [1, 0, 3, 1], [0, 0], BitmapFlip::None, DrawMode::Copy);
    target.draw_affine(&src, [[1., 0., 1.], [0., 1., 1.]], DrawMode::Copy);
    target.draw_faded(&src, 1, 2, 1., DrawMode::Copy);
    for y in 0..3 {
        assert_eq!(target.data()[y * target.row_bytes()], 0x10);
    }
    let mut copy = target.rotated_bitmap(0., 1., 1.).unwrap();
    copy.set_pixel(7, 0, White);
    assert_eq!(copy.pixel(7, 0), White);
}
