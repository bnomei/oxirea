//! Nested drawing contexts share the live screen but restore each target's clip,
//! offset and stencil. Raw plane reads expose which pixels the masks let through.

use oxirea::monochrome::*;

#[test]
fn imported_rows_keep_stride_and_mask_replacement_is_atomic() {
    use LcdColor::{Black, Clear, White};
    let bytes = [0x80, 0xff, 0x40, 0xff];
    let import = |stride, ink| Bitmap::from_planes(2, 2, stride, &bytes, None, ink);
    assert!(import(1, White).is_none());
    assert!(import(2, Clear).is_none());
    let mask = import(2, White).unwrap();
    let mut dst = Bitmap::new(2, 2, Black);
    assert!(dst.set_mask_from(&mask));
    let empty = Bitmap::new(0, 1, White);
    assert!(!dst.set_mask_from(&empty));
    dst.set_stencil(Some(empty.into()), true);
    dst.fill_rect(0, 0, 2, 2, White);
    assert_eq!([dst.pixel(0, 0), dst.pixel(1, 0)], [Black, Clear]);
    assert_eq!([dst.pixel(0, 1), dst.pixel(1, 1)], [Clear, Black]);
    dst.clear(White);
    assert_eq!(dst.pixel(0, 1), White);
}

#[test]
fn context_draws_compose_with_raw_frame_and_glyph_reads() {
    let mut display = Display::new(400, 240);
    let stamp = Bitmap::from_planes(
        3,
        1,
        1,
        &[0b0100_0000],
        Some(&[0b1100_0000]),
        LcdColor::Black,
    )
    .unwrap();
    assert_eq!(&stamp.data()[..1], &[0xbf]);
    assert_eq!(&stamp.mask().unwrap()[..1], &[0xc0]);
    let mut font = BitmapFont::new(2);
    font.insert('a', stamp, 4);
    display.push_context(Some(Bitmap::new(9, 4, LcdColor::Clear)));
    display.frame_mut().data_mut()[0] = 0x55;
    assert_eq!(display.draw_text(&font, "aa\na", 0, 0), 8);
    assert_eq!(display.target().data()[0], 0x88);
    assert_eq!(display.target().mask().unwrap()[0], 0xcc);
    assert_eq!(display.set_draw_mode(DrawMode::FillBlack), DrawMode::Copy);
    display.push_context(None);
    display.target().set_pixel(7, 0, LcdColor::Xor);
    display.set_draw_mode(DrawMode::Inverted);
    assert!(display.pop_context().is_none());
    assert_eq!(display.draw_mode(), DrawMode::FillBlack);
    let picture = display.pop_context().unwrap();
    assert_eq!(display.draw_mode(), DrawMode::Copy);
    display.draw_bitmap(&picture, 0, 0, BitmapFlip::None);
    assert_eq!(display.frame().data()[0], 0x98); // 0x54, overwriting only mask 0xcc
    assert_eq!(display.frame().data()[2 * 52], 0x80);
}

#[test]
fn hud_clip_stays_fixed_when_camera_moves_and_contexts_restore() {
    use LcdColor::{Black, Clear, White};
    let mut display = Display::new(400, 240);
    // Screen clip [2,6); even columns only. The camera then pans one pixel left.
    let target = display.target();
    target.set_draw_offset(2, 1);
    target.set_clip_rect([0, 0, 4, 1]);
    target.set_draw_offset(1, 1);
    let mut stencil = Bitmap::new(2, 1, Black);
    stencil.set_pixel(0, 0, White);
    target.set_stencil(Some(std::sync::Arc::new(stencil)), true);
    target.fill_rect(-3, 0, 20, 2, White);
    assert_eq!(&display.frame().data()[52..54], &[0x28, 0]);
    assert_eq!(display.frame().data()[104], 0);
    let mut sprite = Bitmap::new(8, 3, Clear);
    // This bitmap's original settings must return along with its pixels.
    sprite.set_draw_offset(3, 0);
    display.push_context(Some(sprite));
    display.target().draw_line(-1, 0, 8, 0, 1, White);
    display.target().clear_clip_rect();
    display.target().set_stencil(None, false);
    display.target().set_draw_offset(0, 0);
    display.push_context(None);
    display.target().set_pixel(7, 0, White);
    display.pop_context();
    let mut sprite = display.pop_context().unwrap();
    assert_eq!(sprite.data()[4], 0x28);
    sprite.set_pixel(0, 0, White);
    assert_eq!(sprite.data()[0], 0x10);
    display.target().draw_line(-1, 0, 7, 0, 1, LcdColor::Xor);
    assert_eq!(display.frame().data()[52], 0);
    assert_eq!(display.frame().data()[0], 1);
}

#[test]
fn mask_coverage_is_independent_of_ink_and_sampled_pattern_phase() {
    use LcdColor::{Black, Clear, White};
    let mut mask = Bitmap::new(3, 1, White);
    mask.set_pixel(1, 0, Clear);
    mask.set_pixel(2, 0, Black);
    let mut solid = Bitmap::new(3, 1, Black);
    assert!(solid.set_mask_from(&mask));
    assert_eq!(solid.pixel(0, 0), Black);
    assert_eq!(solid.pixel(1, 0), Clear);
    assert!(solid.overlaps_mask(&mask, [-2, 0], [0, 0, 3, 1]));
    assert!(!solid.overlaps_mask(&mask, [-1, 0], [0, 0, 3, 1]));
    let mut out = Bitmap::new(11, 2, White);
    out.fill_rect(0, 0, 11, 2, mask.pattern_at(-1, 0));
    assert_eq!(out.data()[0], 0xef); // only x=3 paints black
    let mark = Bitmap::new(1, 1, White);
    out.set_target_clip_rect([0, 0, 4, 1]);
    out.set_stencil(Some(std::sync::Arc::new(mark)), false);
    out.fill_rect(0, 0, 11, 2, Black);
    assert_eq!(out.data()[0], 0x6f);
    out.clear(White); // resource clears bypass the draw state
    assert_eq!(out.data()[0], 255);
}
