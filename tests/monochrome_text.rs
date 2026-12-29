//! Bitmap font layout uses glyph advances even when the ink is narrower, overhangs
//! the line or falls outside the clip. Check both measured sizes and painted pixels.

use oxirea::monochrome::{
    Bitmap, BitmapFont, DrawMode,
    LcdColor::{Black, Clear, White},
};
use std::fmt::Alignment::{Center, Left, Right};

fn font() -> BitmapFont {
    let mut f = BitmapFont::new(2);
    for c in ['A', '猫'] {
        f.insert(c, Bitmap::new(1, 1, White), 2);
    }
    f.insert(' ', Bitmap::new(1, 1, Clear), 1);
    f
}

#[test]
fn spacing_applies_only_between_known_glyphs_on_the_same_line() {
    let mut f = font();
    assert!(f.glyph('?').is_none());
    let (image, advance) = f.glyph('猫').unwrap();
    assert_eq!((image.pixel(0, 0), advance), (White, 2));
    f.set_tracking(2);
    f.set_kerning('A', '猫', -1);
    f.set_leading(1);
    let text = "A?猫\n\n猫A\n";
    assert_eq!(f.measure(text), (6, 11));
    let mut dst = Bitmap::new(8, 12, Black);
    assert_eq!(f.draw(&mut dst, text, 0, 0, DrawMode::Copy), 6);
    for y in 0..12 {
        for x in 0..8 {
            let ink = matches!((x, y), (0 | 3, 0) | (0 | 4, 6));
            assert_eq!(dst.pixel(x, y), if ink { White } else { Black });
        }
    }
    f.set_kerning('A', '猫', 0);
    assert_eq!(f.measure("A猫"), (6, 2));
    assert_eq!(f.measure(""), (0, 0));
    assert_eq!(f.measure("?"), (0, 2));
}

#[test]
fn word_wrap_drops_break_spaces_and_character_wrap_preserves_them() {
    let f = font();
    for (wrap, expected, pixels) in [
        (BitmapFont::WORD_WRAP, (4, 4), [(0, 0), (0, 2), (2, 2)]),
        (BitmapFont::CHARACTER_WRAP, (5, 4), [(0, 0), (3, 0), (0, 2)]),
    ] {
        let text = "猫 A猫";
        assert_eq!(f.measure_wrapped(text, 5, wrap), expected);
        let mut dst = Bitmap::new(5, 4, Black);
        assert_eq!(
            f.draw_in_rect(&mut dst, text, [0, 0, 5, 4], Left, wrap, DrawMode::Copy),
            expected
        );
        for y in 0..4 {
            for x in 0..5 {
                assert_eq!(
                    dst.pixel(x, y),
                    if pixels.contains(&(x, y)) {
                        White
                    } else {
                        Black
                    }
                );
            }
        }
    }
    assert_eq!(
        f.measure_wrapped("猫猫猫", 1, BitmapFont::WORD_WRAP),
        (2, 6)
    );
    assert_eq!(
        f.measure_wrapped("猫   猫", 2, BitmapFont::WORD_WRAP),
        (2, 4)
    );
}

#[test]
fn align_each_line_and_clip_overhanging_ink_without_moving_source() {
    let mut f = font();
    let mut stamp = Bitmap::new(5, 3, Clear);
    stamp.set_pixel(2, 0, White);
    stamp.set_pixel(3, 1, White);
    stamp.set_pixel(4, 2, White);
    f.insert('X', stamp, 4);
    let mut dst = Bitmap::new(7, 6, Black);
    assert_eq!(
        f.draw_in_rect(
            &mut dst,
            "X\nA",
            [2, 1, 2, 2],
            Right,
            BitmapFont::NO_WRAP,
            DrawMode::Xor
        ),
        (4, 4)
    );
    for y in 0..6 {
        for x in 0..7 {
            assert_eq!(
                dst.pixel(x, y),
                if matches!((x, y), (2, 1) | (3, 2)) {
                    White
                } else {
                    Black
                }
            );
        }
    }
    dst.clear(Black);
    f.draw_in_rect(
        &mut dst,
        "A?A\nA",
        [1, 0, 5, 4],
        Center,
        BitmapFont::NO_WRAP,
        DrawMode::Copy,
    );
    assert_eq!(
        (dst.pixel(1, 0), dst.pixel(3, 0), dst.pixel(2, 2)),
        (White, White, White)
    );
    dst.clear(Black);
    assert_eq!(
        f.draw_in_rect(
            &mut dst,
            "猫猫",
            [0, 0, 0, 3],
            Right,
            BitmapFont::WORD_WRAP,
            DrawMode::Copy
        ),
        (2, 4)
    );
    assert!(dst.data().iter().all(|&b| b == 0));
    dst.set_draw_offset(5, 2);
    f.draw_in_rect(
        &mut dst,
        "A",
        [-3, -1, 2, 2],
        Left,
        BitmapFont::NO_WRAP,
        DrawMode::Copy,
    );
    assert_eq!(dst.pixel(2, 1), White);
}
