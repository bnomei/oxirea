//! Load game-owned packed art and draw bitmap glyphs without a platform font dependency.

use super::{Bitmap, BitmapFlip, DrawMode, LcdColor};
use std::collections::BTreeMap;
use std::fmt::Alignment;

impl Bitmap {
    /// Copies MSB-first color and optional opacity planes into word-aligned rows.
    /// Each plane must contain exactly `stride * height` bytes. The input stride
    /// must be at least `width.div_ceil(8)`; extra bytes on each row are skipped.
    /// `one` selects the color of a set bit: black for ink stamps or white for
    /// display data. Set mask bits are opaque regardless of color.
    ///
    /// Returns `None` for zero dimensions, dimensions above `i32::MAX`, invalid
    /// stride or plane lengths, or ink other than black or white.
    ///
    /// # Examples
    ///
    /// The first pixel paints black, the second paints white and the third
    /// leaves the black background alone. Only the mask distinguishes the last two.
    ///
    /// ```
    /// use oxirea::monochrome::{Bitmap, BitmapFlip, DrawMode, LcdColor};
    ///
    /// let ink = [0b1000_0000];
    /// let opaque = [0b1100_0000];
    /// let stamp = Bitmap::from_planes(3, 1, 1, &ink, Some(&opaque), LcdColor::Black).unwrap();
    /// let mut dst = Bitmap::new(3, 1, LcdColor::Black);
    /// dst.set_pixel(0, 0, LcdColor::White);
    /// dst.draw_bitmap(&stamp, 0, 0, BitmapFlip::None, DrawMode::Copy);
    /// assert_eq!(dst.data()[0] & 0b1110_0000, 0b0100_0000);
    /// ```
    pub fn from_planes(
        width: u32,
        height: u32,
        stride: usize,
        data: &[u8],
        mask: Option<&[u8]>,
        one: LcdColor,
    ) -> Option<Self> {
        let invert = match one {
            LcdColor::Black => 0xff,
            LcdColor::White => 0,
            _ => return None,
        };
        let visible = width.div_ceil(8) as usize;
        let size = stride.checked_mul(height as usize)?;
        if width == 0
            || height == 0
            || width > i32::MAX as u32
            || height > i32::MAX as u32
            || stride < visible
            || data.len() != size
            || mask.is_some_and(|plane| plane.len() != size)
        {
            return None;
        }
        let mut bitmap = Self::new(width, height, LcdColor::Black);
        let pitch = bitmap.row_bytes();
        for (to, from) in bitmap
            .data_mut()
            .chunks_exact_mut(pitch)
            .zip(data.chunks_exact(stride))
        {
            for (out, byte) in to[..visible].iter_mut().zip(from) {
                *out = *byte ^ invert;
            }
        }
        if let Some(mask) = mask {
            for (to, from) in bitmap
                .ensure_mask(false)
                .chunks_exact_mut(pitch)
                .zip(mask.chunks_exact(stride))
            {
                to[..visible].copy_from_slice(&from[..visible]);
            }
        }
        Some(bitmap)
    }
}

/// A game-supplied strike: one bitmap and horizontal advance per glyph.
/// Layout uses advances in logical pixels, not the bounds of the ink. Missing
/// glyphs neither advance the pen nor interrupt kerning between known glyphs.
/// There is no system font fallback.
pub struct BitmapFont {
    height: i32,
    glyphs: BTreeMap<char, (Bitmap, i32)>,
    tracking: i32,
    leading: i32,
    pairs: BTreeMap<(char, char), i32>,
}

/// Line breaking policy for bitmap text.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TextWrap {
    /// Break only at explicit newlines.
    None,
    /// Break before the first glyph that would overflow the row.
    Character,
    /// Prefer whitespace boundaries, splitting words only when necessary.
    Word,
}

#[derive(Default, Clone, Copy)]
struct Pen {
    previous: Option<char>,
    advance: i32,
    width: i32,
}

impl BitmapFont {
    /// Honor only explicit newline characters.
    pub const NO_WRAP: TextWrap = TextWrap::None;
    /// Wrap between Unicode scalar values.
    pub const CHARACTER_WRAP: TextWrap = TextWrap::Character;
    /// Prefer breaks at Unicode whitespace.
    pub const WORD_WRAP: TextWrap = TextWrap::Word;

    /// Starts an empty strike with the requested newline spacing, in logical pixels.
    pub fn new(line_height: u16) -> Self {
        Self {
            height: i32::from(line_height),
            glyphs: BTreeMap::new(),
            tracking: 0,
            leading: 0,
            pairs: BTreeMap::new(),
        }
    }

    /// Installs or replaces one character. A blank glyph can still advance the pen.
    pub fn insert(&mut self, character: char, image: Bitmap, advance: i32) {
        self.glyphs.insert(character, (image, advance));
    }

    /// Borrows the installed bitmap and returns its unadjusted advance.
    pub fn glyph(&self, character: char) -> Option<(&Bitmap, i32)> {
        self.glyphs.get(&character).map(|(b, a)| (b, *a))
    }

    /// Extra pixels between known glyphs, never after the last glyph on a line.
    pub fn set_tracking(&mut self, pixels: i32) {
        self.tracking = pixels;
    }

    /// Extra pixels between rows. Negative leading can overlap rows, not reverse them.
    pub fn set_leading(&mut self, pixels: i32) {
        self.leading = pixels;
    }

    /// Adjusts the origin of `right` following `left`, in addition to tracking.
    pub fn set_kerning(&mut self, left: char, right: char, pixels: i32) {
        if pixels == 0 {
            self.pairs.remove(&(left, right));
        } else {
            self.pairs.insert((left, right), pixels);
        }
    }

    fn step<'a>(&'a self, pen: &mut Pen, c: char) -> Option<(&'a Bitmap, i32)> {
        let (glyph, advance) = self.glyph(c)?;
        let mut x = pen.advance;
        if let Some(prev) = pen.previous {
            let kern = self.pairs.get(&(prev, c)).copied().unwrap_or(0);
            x = x.saturating_add(self.tracking.saturating_add(kern));
        }
        pen.advance = x.saturating_add(advance);
        pen.width = pen.width.max(pen.advance);
        pen.previous = Some(c);
        Some((glyph, x))
    }

    // The returned remainder always starts at a UTF-8 boundary and makes progress.
    fn line<'a>(&self, text: &'a str, limit: i32, wrap: TextWrap) -> (&'a str, i32, &'a str) {
        let mut pen = Pen::default();
        let mut boundary = None;
        let mut in_space = false;
        for (i, c) in text.char_indices() {
            let old = pen;
            if wrap == TextWrap::Word && c.is_whitespace() && !in_space && old.previous.is_some() {
                boundary = Some((i, old.width));
            }
            in_space = c.is_whitespace();
            if self.step(&mut pen, c).is_none() {
                continue;
            }
            if wrap != TextWrap::None && old.previous.is_some() && pen.width > limit {
                if let Some((end, width)) = boundary {
                    return (&text[..end], width, text[end..].trim_start());
                }
                return (&text[..i], old.width, &text[i..]);
            }
        }
        (text, pen.width, "")
    }

    fn layout(
        &self,
        text: &str,
        limit: i32,
        wrap: TextWrap,
        mut line: impl FnMut(&str, i32, i32),
    ) -> (i32, i32) {
        if text.is_empty() {
            return (0, 0);
        }
        let pitch = self.height.saturating_add(self.leading).max(0);
        let (mut width, mut row) = (0, 0i32);
        let mut height = 0;
        for mut rest in text.split('\n') {
            loop {
                let (s, w, next) = self.line(rest, limit.max(0), wrap);
                line(s, w, row);
                width = width.max(w);
                height = row.saturating_add(self.height);
                row = row.saturating_add(pitch);
                if next.is_empty() {
                    break;
                }
                rest = next;
            }
        }
        (width, height)
    }

    /// Logical width and height, including explicit blank lines; empty text is `(0, 0)`.
    pub fn measure(&self, text: &str) -> (i32, i32) {
        self.measure_wrapped(text, i32::MAX, Self::NO_WRAP)
    }

    /// Logical size before clipping. Word wrapping discards break whitespace and
    /// splits oversized words by Unicode scalar. An oversized glyph occupies one row.
    pub fn measure_wrapped(&self, text: &str, width: i32, wrap: TextWrap) -> (i32, i32) {
        self.layout(text, width, wrap, |_, _, _| {})
    }

    /// Draws lines aligned horizontally in `[x, y, width, height]`, clipped on all
    /// four sides. Returns the same unclipped logical size as `measure_wrapped`.
    pub fn draw_in_rect(
        &self,
        dst: &mut Bitmap,
        text: &str,
        rect: [i32; 4],
        align: Alignment,
        wrap: TextWrap,
        mode: DrawMode,
    ) -> (i32, i32) {
        let [x, y, w, h] = rect;
        self.layout(text, w, wrap, |line, width, row| {
            let spare = w.saturating_sub(width);
            let offset = match align {
                Alignment::Left => 0,
                Alignment::Center => spare.div_euclid(2),
                Alignment::Right => spare,
            };
            let mut pen = Pen::default();
            for c in line.chars() {
                let Some((glyph, origin)) = self.step(&mut pen, c) else {
                    continue;
                };
                let gx = i64::from(x) + i64::from(offset) + i64::from(origin);
                let gy = i64::from(y) + i64::from(row);
                let left = gx.max(i64::from(x));
                let top = gy.max(i64::from(y));
                let right = (gx + i64::from(glyph.width()))
                    .min(i64::from(x) + i64::from(w))
                    .min(i64::from(i32::MAX) + 1);
                let bottom = (gy + i64::from(glyph.height()))
                    .min(i64::from(y) + i64::from(h))
                    .min(i64::from(i32::MAX) + 1);
                if left < right && top < bottom {
                    dst.draw_region(
                        glyph,
                        [
                            (left - gx) as i32,
                            (top - gy) as i32,
                            (right - left) as i32,
                            (bottom - top) as i32,
                        ],
                        [left as i32, top as i32],
                        1,
                        mode,
                    );
                }
            }
        })
    }

    /// Draws unwrapped text from the top left and returns the width from [`Self::measure`].
    /// Newlines reset the pen and kerning pair. Unknown glyphs consume no space.
    pub fn draw(&self, dst: &mut Bitmap, text: &str, x: i32, y: i32, mode: DrawMode) -> i32 {
        let pitch = self.height.saturating_add(self.leading).max(0);
        let (mut width, mut row) = (0, 0i32);
        for line in text.split('\n') {
            let mut pen = Pen::default();
            for c in line.chars() {
                let Some((glyph, origin)) = self.step(&mut pen, c) else {
                    continue;
                };
                dst.draw_bitmap(
                    glyph,
                    x.saturating_add(origin),
                    y.saturating_add(row),
                    BitmapFlip::None,
                    mode,
                );
            }
            width = width.max(pen.width);
            row = row.saturating_add(pitch);
        }
        width
    }
}
