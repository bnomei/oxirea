//! Pixel coverage of one-bit strokes, arcs and fills. XOR makes a corner or seam
//! painted twice disappear, exposing overlaps that solid ink would hide.

use oxirea::monochrome::{
    Bitmap,
    LcdColor::{Black, White, Xor},
    LineCap, PolygonFillRule,
};

#[test]
fn empty_and_offscreen_shapes_leave_both_planes_untouched() {
    let mut b = Bitmap::new(5, 3, oxirea::monochrome::LcdColor::Clear);
    b.set_pixel(-1, 0, White);
    b.fill_rect(-2, 0, 2, 3, White);
    b.draw_rect(0, 0, 0, 3, White);
    b.draw_line(0, 0, 4, 2, 0, White);
    b.draw_line(9, 1, 12, 2, 3, White);
    b.draw_ellipse(0, 0, 5, 3, 0, White);
    b.draw_ellipse_arc(0, 0, 5, 3, 0, 0., 180., White);
    b.fill_ellipse(5, 0, 5, 3, White);
    b.draw_round_rect(0, 0, 5, 3, 1, 0, White);
    b.fill_round_rect(0, 0, 5, 0, 1, White);
    b.fill_round_rect(-5, 0, 5, 3, 1, White);
    b.fill_polygon(&[(0, 0), (4, 2)], White);
    assert_eq!(b.data(), [0; 12]);
    assert_eq!(b.mask().unwrap(), [0; 12]);
}

#[test]
fn shapes_beside_a_very_tall_bitmap_return_without_visiting_its_rows() {
    let mut b = Bitmap::new(0, i32::MAX as u32, Black);
    let h = i32::MAX;
    b.fill_rect(0, 0, 9, h, White);
    b.fill_ellipse(0, 0, 9, h, White);
    b.draw_ellipse(-9, 0, 9, h, 2, White);
    b.fill_ellipse_pie(0, 0, 9, h, 10., 200., White);
    b.fill_round_rect(0, 0, 9, h, 3, White);
    b.draw_round_rect(-9, 0, 9, h, 3, 2, White);
    b.draw_line(0, 0, 0, h, 5, White);
    b.fill_polygon(&[(0, 0), (9, 0), (9, h), (0, h)], White);
    assert!(b.data().is_empty());
}

#[test]
fn thin_strokes_cover_endpoints_and_degenerate_borders_once() {
    let mut b = Bitmap::new(5, 5, Black);
    b.draw_line(1, 4, 3, 0, 1, Xor);
    let rows = |b: &Bitmap| [0, 4, 8, 12, 16].map(|i| b.data()[i]);
    assert_eq!(rows(&b), [0x10, 0x20, 0x20, 0x40, 0x40]);
    b.draw_line(3, 0, 1, 4, 1, Xor);
    b.draw_rect(1, 0, 3, 1, Xor);
    b.draw_rect(2, 1, 1, 3, Xor);
    b.draw_line(4, 4, 4, 4, 1, Xor);
    assert_eq!(rows(&b), [0x70, 0x20, 0x20, 0x20, 0x08]);
}

#[test]
fn caps_distinguish_cutoff_extension_and_corners_at_both_ends() {
    for (cap, extension, corner) in [
        (LineCap::Butt, Black, Black),
        (LineCap::Round, White, Black),
        (LineCap::Square, White, White),
    ] {
        let mut b = Bitmap::new(17, 11, Black);
        b.draw_line_with_cap(5, 5, 11, 5, 5, cap, Xor);
        for (edge, tip) in [(5, 3), (11, 13)] {
            assert_eq!(b.pixel(edge, 3), White);
            assert_eq!(b.pixel(tip, 5), extension);
            assert_eq!(b.pixel(tip, 3), corner);
        }
        b.draw_line_with_cap(11, 5, 5, 5, 5, cap, Xor);
        assert!(b.data().iter().all(|&v| v == 0));
    }
    let mut b = Bitmap::new(20, 20, Black);
    b.draw_line_with_cap(8, 8, 12, 12, 9, LineCap::Square, Xor);
    assert_eq!(b.pixel(2, 8), White); // Rotating a square cap projects beyond half a width.
}

#[test]
fn polygon_winding_counts_repeated_and_opposing_traversals() {
    let square = [(1, 1), (6, 1), (6, 6), (1, 6)];
    for (same, rule, expected) in [
        (true, PolygonFillRule::EvenOdd, Black),
        (true, PolygonFillRule::NonZero, White),
        (false, PolygonFillRule::NonZero, Black),
    ] {
        let mut path = square.to_vec();
        path.push(square[0]);
        if same {
            path.extend(square);
        } else {
            path.extend(square.into_iter().rev());
        }
        let mut b = Bitmap::new(8, 8, Black);
        b.fill_polygon_with_rule(&path, rule, Xor);
        for y in 0..8 {
            for x in 0..8 {
                assert_eq!(
                    b.pixel(x, y),
                    if (1..6).contains(&x) && (1..6).contains(&y) {
                        expected
                    } else {
                        Black
                    }
                );
            }
        }
    }
    let mut b = Bitmap::new(5, 5, Black);
    b.fill_polygon(
        &[
            (i32::MIN, i32::MIN),
            (i32::MAX, i32::MAX),
            (i32::MIN, i32::MAX),
        ],
        Xor,
    );
    assert_eq!(b.pixel(2, 2), Black); // right edge directly through the pixel center
    assert_eq!(b.pixel(1, 2), White);
}

#[test]
fn polygon_rows_with_many_crossings_keep_every_span() {
    // Eight stripes wind in the same direction as the clipped outer rectangle.
    // The top rows have 18 crossings, the bottom rows only two.
    let mut path = vec![(-2, 0), (34, 0), (34, 4), (-2, 4), (-2, 0)];
    for x in (0..32).step_by(4) {
        path.extend([(x, 0), (x + 2, 0), (x + 2, 2), (x, 2), (x, 0)]);
    }
    for (rule, top) in [
        (PolygonFillRule::EvenOdd, 0x33),
        (PolygonFillRule::NonZero, 0xff),
    ] {
        let mut b = Bitmap::new(32, 4, Black);
        b.fill_polygon_with_rule(&path, rule, Xor);
        assert_eq!(&b.data()[..8], &[top; 8]);
        assert_eq!(&b.data()[8..], &[0xff; 8]);
    }
}

#[test]
fn arc_wraps_across_north_and_sector_uses_physical_rays() {
    let mut b = Bitmap::new(15, 9, Black);
    b.draw_ellipse_arc(0, 0, 15, 9, 1, 315., 45., Xor);
    assert_eq!(b.pixel(7, 0), White);
    for p in [(0, 4), (7, 8), (14, 4), (7, 4)] {
        assert_eq!(b.pixel(p.0, p.1), Black);
    }
    b.draw_ellipse_arc(0, 0, 15, 9, 1, -45., 45., Xor);
    assert!(b.data().iter().all(|&v| v == 0));
    b.fill_ellipse_pie(0, 0, 15, 9, 45., 90., Xor);
    for p in [(7, 4), (9, 2), (14, 4)] {
        assert_eq!(b.pixel(p.0, p.1), White);
    }
    for p in [(9, 1), (7, 0), (8, 5)] {
        assert_eq!(b.pixel(p.0, p.1), Black);
    }
    b.clear(Black);
    b.fill_ellipse_pie(0, 0, 15, 9, 90., 0., Xor);
    assert_eq!(b.pixel(9, 2), Black);
    for (x, y) in [(5, 2), (5, 6), (9, 6), (7, 0), (14, 4)] {
        assert_eq!(b.pixel(x, y), White);
    }
    b.clear(Black);
    b.fill_ellipse_pie(0, 0, 15, 9, 0., 0., Xor);
    b.fill_ellipse_pie(0, 0, 15, 9, f32::NAN, 90., Xor);
    b.fill_ellipse_pie(0, 0, 15, 9, 400., 40., Xor);
    b.fill_ellipse(0, 0, 15, 9, Xor);
    assert!(b.data().iter().all(|&v| v == 0));
}

#[test]
fn rounded_outline_plus_inset_reconstructs_fill_without_xor_seams() {
    let mut b = Bitmap::new(12, 8, Black);
    b.draw_round_rect(0, 0, 12, 8, 99, 2, Xor);
    for p in [(0, 0), (11, 7), (2, 3), (6, 2)] {
        assert_eq!(b.pixel(p.0, p.1), Black);
    }
    for p in [(4, 0), (0, 3), (11, 4), (7, 7)] {
        assert_eq!(b.pixel(p.0, p.1), White);
    }
    b.fill_round_rect(2, 2, 8, 4, 2, Xor);
    b.fill_round_rect(0, 0, 12, 8, 4, Xor);
    assert!(b.data().iter().all(|&v| v == 0));
    b.fill_round_rect(-1, -2, 5, 6, -1, Xor);
    b.fill_rect(-1, -2, 5, 6, Xor);
    assert!(b.data().iter().all(|&v| v == 0));
}

#[test]
fn shapes_translate_once_before_clip_and_stencil() {
    let mut stencil = Bitmap::new(2, 1, Black);
    stencil.set_pixel(0, 0, White);
    let stencil = std::sync::Arc::new(stencil);
    for shape in 0..5 {
        let mut b = Bitmap::new(9, 5, Black);
        b.set_draw_offset(4, 2);
        b.set_target_clip_rect([3, 2, 4, 1]);
        b.set_stencil(Some(stencil.clone()), true);
        match shape {
            0 => b.draw_line_with_cap(-2, 0, 2, 0, 3, LineCap::Square, Xor),
            1 => b.fill_ellipse_pie(-3, -2, 7, 5, 90., 270., Xor),
            2 => b.fill_polygon(&[(-3, -1), (3, -1), (3, 1), (-3, 1)], Xor),
            3 => b.fill_round_rect(-3, -1, 7, 3, 1, Xor),
            _ => b.draw_line(-2, 0, 2, 0, 1, Xor),
        }
        for y in 0..5 {
            for x in 0..9 {
                assert_eq!(
                    b.pixel(x, y),
                    if (x == 4 || x == 6) && y == 2 {
                        White
                    } else {
                        Black
                    },
                    "shape {shape} at {x},{y}"
                );
            }
        }
    }
}
