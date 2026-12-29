//! Packed one-bit color and mask planes. Compare drawing with direct byte access
//! and single-pixel writes across word boundaries, stencils and row padding.

use oxirea::monochrome::{
    Bitmap, BitmapFlip, DrawMode,
    LcdColor::{self, Black, Clear, White, Xor},
};

#[test]
fn drawing_and_direct_writes_share_aligned_padded_planes() {
    let mut b = Bitmap::new(400, 240, Black);
    assert_eq!((b.row_bytes(), b.data().len()), (52, 52 * 240));
    assert_eq!(b.data().as_ptr().align_offset(4), 0);
    assert!(b.mask().is_none());
    b.set_pixel(399, 1, White);
    assert_eq!(&b.data()[101..104], &[1, 0, 0]);
    b.data_mut()[52] = 0x80;
    assert_eq!(b.pixel(0, 1), White);
    b.set_pixel(0, 1, Clear);
    assert_eq!(b.pixel(0, 1), Clear);
    let mask = b.mask_mut().unwrap();
    assert_eq!(mask.as_ptr().align_offset(4), 0);
    mask[52] |= 128;
    b.set_pixel(0, 1, Xor);
    assert_eq!(b.data()[52], 0);
    let mut copy = b.clone();
    copy.clear(Clear);
    assert_eq!(copy.pixel(399, 1), Clear);
    assert_eq!(b.pixel(399, 1), White);
    copy.remove_mask();
    assert_eq!(copy.pixel(399, 1), White);
    assert_eq!(copy.pixel(-1, 0), Clear);
}

#[test]
fn pattern_holes_skip_destination_pixels_and_repeat_in_target_space() {
    let mut b = Bitmap::new(22, 11, Clear);
    let mut rows = [0; 16];
    rows[1] = 0x88;
    rows[9] = 0xcc;
    b.fill_rect(3, 1, 17, 10, LcdColor::Pattern(rows));
    for y in [1, 9] {
        for x in 0..22 {
            let expected = if !(3..20).contains(&x) {
                Clear
            } else {
                match x % 4 {
                    0 => White,
                    1 => Black,
                    _ => Clear,
                }
            };
            assert_eq!(b.pixel(x, y), expected);
        }
    }
    assert_eq!(b.pixel(4, 2), Clear);
}

#[test]
fn clipped_lines_match_individual_pixels_across_word_and_stencil_edges() {
    let mut pattern = [0xa5; 16];
    pattern[8..].fill(0xdc);
    for (width, tiled) in [(0, true), (13, true), (37, false)] {
        let mut stencil = Bitmap::new(width, 2, White);
        stencil.set_pixel(4, 0, Clear);
        stencil.set_pixel(6, 1, Black);
        let mut lines = Bitmap::new(103, 3, White);
        lines.set_target_clip_rect([3, 0, 97, 3]);
        lines.fill_rect(0, 0, 3, 2, Clear);
        assert!(lines.mask().is_none());
        lines.set_stencil(Some(stencil.into()), tiled);
        let mut points = lines.clone();
        for ink in [Clear, LcdColor::Pattern(pattern), Xor] {
            for y in -1..3 {
                lines.draw_line(102, y, 1, y, 1, ink);
                for x in 1..=102 {
                    points.set_pixel(x, y, ink);
                }
            }
            assert_eq!(lines.data(), points.data());
            assert_eq!(lines.mask(), points.mask());
        }
    }
}

#[test]
fn unaligned_blits_shift_color_and_coverage_without_copying_padding() {
    let mut src = Bitmap::new(37, 1, White);
    src.set_pixel(1, 0, Clear);
    src.set_pixel(31, 0, Black);
    for flip in [BitmapFlip::None, BitmapFlip::X] {
        let mut dst = Bitmap::new(48, 1, Clear);
        dst.draw_bitmap(&src, 5, 0, flip, DrawMode::Copy);
        for x in 0..48 {
            let u = if flip == BitmapFlip::X { 41 - x } else { x - 5 };
            assert_eq!(dst.pixel(x, 0), src.pixel(u, 0), "{flip:?} at {x}");
        }
    }
}

#[test]
fn geometry_clips_without_losing_endpoints_or_repainting_xor_corners() {
    let mut b = Bitmap::new(8, 8, Black);
    b.draw_line(i32::MIN, i32::MIN, i32::MAX, i32::MAX, 1, White);
    for n in 0..8 {
        assert_eq!(b.data()[4 * n], 128 >> n);
    }
    b.clear(Black);
    b.draw_rect(1, 2, 4, 3, Xor);
    assert_eq!(
        [b.data()[8], b.data()[12], b.data()[16]],
        [0x78, 0x48, 0x78]
    );
    b.clear(Black);
    b.draw_line(-100, 3, i32::MAX, 3, 3, White);
    for y in 0..8 {
        assert_eq!(b.data()[4 * y], if (2..=4).contains(&y) { 255 } else { 0 });
    }
    b.clear(Black);
    b.draw_line(3, 3, 3, 3, 2, Xor);
    assert_eq!([b.data()[12], b.data()[16]], [0x18; 2]);
    b.clear(Black);
    b.fill_rect(2, 2, i32::MAX, i32::MAX, White);
    assert_eq!([b.data()[4], b.data()[8], b.data()[28]], [0, 0x3f, 0x3f]);
}

#[test]
fn ellipse_outline_leaves_center_and_even_odd_contours_leave_holes() {
    let mut b = Bitmap::new(8, 8, Black);
    b.fill_ellipse(1, 1, 5, 5, White);
    b.draw_ellipse(1, 1, 5, 5, 1, Xor);
    assert_eq!(b.pixel(3, 1), Black);
    assert_eq!(b.pixel(3, 3), White);
    assert_eq!(b.pixel(1, 1), Black);
    b.clear(Black);
    b.fill_polygon(
        &[
            (0, 0),
            (7, 0),
            (7, 7),
            (0, 7),
            (0, 0),
            (2, 2),
            (5, 2),
            (5, 5),
            (2, 5),
            (2, 2),
        ],
        White,
    );
    assert_eq!(b.data()[0], 0xfe);
    assert_eq!(b.data()[12], 0xc6);
    assert_eq!(b.data()[28], 0);
}

#[test]
fn blit_modes_obey_color_and_skip_masked_source_pixels() {
    // Four opaque pixels exercise every pair of color bits; the fifth pixel is masked out.
    let mut src = Bitmap::new(5, 1, Black);
    src.data_mut()[0] = 0x38;
    src.set_pixel(4, 0, Clear);
    for (mode, expected) in [
        (DrawMode::Copy, 0x38),
        (DrawMode::WhiteTransparent, 0x18),
        (DrawMode::BlackTransparent, 0x78),
        (DrawMode::FillWhite, 0xf8),
        (DrawMode::FillBlack, 0x08),
        (DrawMode::Xor, 0x68),
        (DrawMode::Nxor, 0x98),
        (DrawMode::Inverted, 0xc8),
    ] {
        let mut b = Bitmap::new(5, 1, Black);
        b.data_mut()[0] = 0x58;
        b.draw_bitmap(&src, 0, 0, BitmapFlip::None, mode);
        assert_eq!(b.data()[0], expected, "{mode:?}");
    }
    let mut b = Bitmap::new(5, 1, Clear);
    b.draw_bitmap(&src, 0, 0, BitmapFlip::X, DrawMode::Copy);
    assert_eq!(b.pixel(0, 0), Clear);
    assert_eq!(b.pixel(1, 0), White);
    assert_eq!(b.pixel(4, 0), Black);
}

#[test]
fn integer_stamps_clip_both_ends_without_reanchoring_the_source() {
    let mut src = Bitmap::new(3, 2, White);
    src.set_pixel(1, 1, Clear);
    src.set_pixel(2, 1, Black);
    let mut b = Bitmap::new(6, 2, Clear);
    b.draw_region(&src, [-1, 1, 5, 100], [-1, -1], 2, DrawMode::Copy);
    assert_eq!(
        (0..6).map(|x| b.pixel(x, 0)).collect::<Vec<_>>(),
        [Clear, White, White, Clear, Clear, Black]
    );
    assert_eq!(b.pixel(1, 1), Clear);
    b.draw_region(
        &src,
        [0, 0, i32::MAX, i32::MAX],
        [i32::MIN, i32::MIN],
        u32::MAX,
        DrawMode::Copy,
    );
    assert_eq!(b.pixel(5, 1), White);
}

#[test]
fn clockwise_turn_around_center_scales_mask_and_color_together() {
    let mut src = Bitmap::new(2, 2, Clear);
    src.set_pixel(0, 0, White);
    src.set_pixel(1, 1, Black);
    let mut b = Bitmap::new(6, 6, Clear);
    b.draw_rotated_bitmap(&src, 3, 3, 90., 0.5, 0.5, 2., 2., DrawMode::Copy);
    for y in 0..6 {
        for x in 0..6 {
            let expected = if (3..5).contains(&x) && (1..3).contains(&y) {
                White
            } else if (1..3).contains(&x) && (3..5).contains(&y) {
                Black
            } else {
                Clear
            };
            assert_eq!(b.pixel(x, y), expected, "{x},{y}");
        }
    }
}
