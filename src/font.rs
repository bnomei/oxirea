//! Font metrics and line wrapping in scene units, with a glyph cache in physical pixels.

use crate::gpu::{Backend, BackendError, GlyphPage};
use std::fmt;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

/// Glyphs taller than this are rasterized once and scaled up.
const MAX_RASTER: f32 = 256.0;
const FIRST_PAGE: u32 = 512;
const LAST_PAGE: u32 = 4096;

/// A parsed TrueType or OpenType font. Cloning shares the parsed data.
///
/// Measurement and [`Scene::text`](crate::Scene::text) use the same per-character
/// advances, without kerning or ligature substitution. The renderer rasterizes glyphs
/// once it knows the camera scale and the display's pixels per point.
#[derive(Clone)]
pub struct Font(Arc<Face>);

struct Face {
    id: u32,
    outlines: fontdue::Font,
    /// Glyph of every ASCII character, the common case.
    ascii: [u16; 128],
    /// Measures of every glyph for a font size of one.
    extents: Vec<Extent>,
    line_height: f32,
}

#[derive(Copy, Clone)]
struct Extent {
    advance: f32,
    above: f32,
    below: f32,
    inked: bool,
}

/// The font data could not be parsed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FontError {
    detail: String,
}

/// Size of one line of text. Distances are in the unit of the font size.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct TextMetrics {
    /// Distance the pen moves, which is where following text starts.
    pub width: f32,
    /// How far ink reaches above the baseline.
    pub above: f32,
    /// How far ink reaches below the baseline. Negative when all ink sits above it.
    pub below: f32,
}

impl TextMetrics {
    /// Height of the inked area.
    pub fn height(&self) -> f32 {
        self.above + self.below
    }
}

impl Font {
    /// Parses font data.
    ///
    /// # Errors
    ///
    /// Returns an error when the data is not a supported font.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, FontError> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let settings = fontdue::FontSettings {
            // Glyph lookup uses character mappings, not substitution-only glyphs.
            load_substitutions: false,
            ..Default::default()
        };
        let outlines = fontdue::Font::from_bytes(bytes, settings).map_err(|detail| FontError {
            detail: detail.to_owned(),
        })?;
        let extents = (0..outlines.glyph_count())
            .map(|glyph| {
                let metrics = outlines.metrics_indexed(glyph, 1.0);
                Extent {
                    advance: metrics.advance_width,
                    above: metrics.bounds.ymin + metrics.bounds.height,
                    below: -metrics.bounds.ymin,
                    inked: metrics.bounds.width > 0.0 && metrics.bounds.height > 0.0,
                }
            })
            .collect();
        Ok(Self(Arc::new(Face {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            ascii: std::array::from_fn(|c| outlines.lookup_glyph_index(c as u8 as char)),
            extents,
            line_height: outlines
                .horizontal_line_metrics(1.0)
                .map_or(1.0, |line| line.new_line_size),
            outlines,
        })))
    }

    /// Measures one line without wrapping. Control characters are skipped, as when drawing.
    pub fn measure(&self, text: &str, size: f32) -> TextMetrics {
        let mut metrics = TextMetrics::default();
        let mut inked = false;
        for extent in self.glyphs(text).map(|glyph| self.extent(glyph)) {
            metrics.width += extent.advance;
            if !extent.inked {
                continue;
            }
            if inked {
                metrics.above = metrics.above.max(extent.above);
                metrics.below = metrics.below.max(extent.below);
            } else {
                (metrics.above, metrics.below) = (extent.above, extent.below);
                inked = true;
            }
        }
        TextMetrics {
            width: metrics.width * size,
            above: metrics.above * size,
            below: metrics.below * size,
        }
    }

    /// Recommended distance between the baselines of two lines.
    pub fn line_height(&self, size: f32) -> f32 {
        self.0.line_height * size
    }

    /// Yields slices of `text` wrapped at whitespace. A word wider than `width` stays whole.
    /// Explicit line breaks preserve interior blank lines. Trailing whitespace and the
    /// spaces at a wrap point are omitted. Use [`Self::line_height`] to space the baselines.
    pub fn wrap<'t>(
        &'t self,
        text: &'t str,
        size: f32,
        width: f32,
    ) -> impl Iterator<Item = &'t str> + 't {
        let width = width / size;
        text.lines().flat_map(move |line| {
            let mut rest = Some(line);
            std::iter::from_fn(move || {
                let line = rest?;
                let end = self.fitting(line, width);
                let after = line[end..].trim_start();
                rest = (!after.is_empty()).then_some(after);
                Some(&line[..end])
            })
        })
    }

    /// Bytes of `line` that fit `width` at a font size of one, ending after a word.
    fn fitting(&self, line: &str, width: f32) -> usize {
        let (mut pen, mut end, mut in_word) = (0.0, 0, false);
        for (at, character) in line.char_indices() {
            if character.is_whitespace() {
                if in_word {
                    end = at;
                }
                in_word = false;
            } else {
                in_word = true;
            }
            if let Some(glyph) = self.glyph(character) {
                pen += self.extent(glyph).advance;
            }
            // Without an earlier break the word stays whole and overflows.
            if in_word && pen > width && end > 0 {
                return end;
            }
        }
        line.trim_end().len()
    }

    /// Glyph indices of the printable characters.
    pub(crate) fn glyphs<'t>(&'t self, text: &'t str) -> impl Iterator<Item = u16> + 't {
        text.chars().filter_map(|character| self.glyph(character))
    }

    fn glyph(&self, character: char) -> Option<u16> {
        match self.0.ascii.get(character as usize) {
            _ if character.is_control() => None,
            Some(&glyph) => Some(glyph),
            None => Some(self.0.outlines.lookup_glyph_index(character)),
        }
    }

    fn extent(&self, glyph: u16) -> Extent {
        self.0.extents[usize::from(glyph)]
    }

    /// Pen movement for a font size of one, and whether there is anything to draw.
    pub(crate) fn step(&self, glyph: u16) -> (f32, bool) {
        let extent = self.extent(glyph);
        (extent.advance, extent.inked)
    }

    pub(crate) fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl fmt::Debug for Font {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Font")
            .field("name", &self.0.outlines.name())
            .finish_non_exhaustive()
    }
}

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "font could not be parsed: {}", self.detail)
    }
}

impl std::error::Error for FontError {}

/// Where a rasterized glyph lies on the page, and its offset in pixels from the pen.
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct Glyph {
    pub area: [u16; 4],
    pub left: f32,
    pub top: f32,
}

/// Every glyph of one font at one pixel size.
struct Strike {
    font: u32,
    raster: u16,
    /// Indexed by glyph: zero if uncached, otherwise one plus its index in [`Glyphs::found`].
    known: Vec<u32>,
}

/// A row of glyphs, filled from the left.
struct Shelf {
    y: u32,
    height: u32,
    used: u32,
    /// Uploaded width in texels; `sent..used` needs uploading.
    sent: u32,
}

/// Coverage of every glyph drawn so far, for all fonts and sizes.
///
/// The page grows in place, so texel positions stay valid until [`Glyphs::begin_frame`] clears
/// a full page and raises `generation`.
pub(crate) struct Glyphs {
    strikes: Vec<Strike>,
    found: Vec<Glyph>,
    shelves: Vec<Shelf>,
    size: u32,
    pixels: Vec<u8>,
    /// Whether the GPU page needs allocation or replacement after a resize or reset.
    new: bool,
    full: bool,
    pub(crate) generation: u32,
}

impl Default for Glyphs {
    fn default() -> Self {
        Self {
            strikes: Vec::new(),
            found: Vec::new(),
            shelves: Vec::new(),
            size: FIRST_PAGE,
            pixels: vec![0; (FIRST_PAGE * FIRST_PAGE) as usize],
            new: true,
            full: false,
            generation: 0,
        }
    }
}

/// Whole pixels a glyph is rasterized at when drawn `pixels` tall.
pub(crate) fn raster_size(pixels: f32) -> u16 {
    pixels.round().clamp(1.0, MAX_RASTER) as u16
}

impl Glyphs {
    /// Starts over when the previous frame ran out of room.
    pub(crate) fn begin_frame(&mut self) {
        if self.full {
            *self = Self {
                generation: self.generation + 1,
                ..Self::default()
            };
        }
    }

    /// Whether glyphs are missing from the frame being recorded.
    pub(crate) fn is_full(&self) -> bool {
        self.full
    }

    /// Finds the glyphs of `font` rasterized `raster` pixels tall, for [`Glyphs::find`].
    pub(crate) fn strike(&mut self, font: &Font, raster: u16) -> usize {
        let wanted = (font.0.id, raster);
        let known = self
            .strikes
            .iter()
            .position(|s| (s.font, s.raster) == wanted);
        known.unwrap_or_else(|| {
            self.strikes.push(Strike {
                font: font.0.id,
                raster,
                known: Vec::new(),
            });
            self.strikes.len() - 1
        })
    }

    /// Finds or rasterizes a glyph that has ink. `None` when it no longer fits.
    #[inline]
    pub(crate) fn find(&mut self, strike: usize, font: &Font, glyph: u16) -> Option<&Glyph> {
        let known = self.strikes[strike].known.get(usize::from(glyph));
        let place = match known {
            Some(&place) if place > 0 => place,
            _ => self.rasterize(strike, font, glyph)?,
        };
        self.found.get(place as usize - 1)
    }

    /// Returns one more than the glyph's position in `found`, or `None` without room for it.
    #[cold]
    fn rasterize(&mut self, strike: usize, font: &Font, glyph: u16) -> Option<u32> {
        let raster = f32::from(self.strikes[strike].raster);
        let (metrics, coverage) = font.0.outlines.rasterize_indexed(glyph, raster);
        let (width, height) = (metrics.width as u32, metrics.height as u32);
        let Some([x, y]) = self.place(width, height) else {
            self.full = true;
            return None;
        };
        self.write([x, y, width], &coverage);
        self.found.push(Glyph {
            area: [x, y, width, height].map(|v| v as u16),
            left: metrics.xmin as f32,
            top: -(metrics.ymin as f32 + metrics.height as f32),
        });
        let known = &mut self.strikes[strike].known;
        if known.len() <= usize::from(glyph) {
            known.resize(usize::from(glyph) + 1, 0);
        }
        known[usize::from(glyph)] = self.found.len() as u32;
        Some(self.found.len() as u32)
    }

    /// Sends new texels to the GPU.
    pub(crate) fn upload(&mut self, backend: &mut dyn Backend) -> Result<(), BackendError> {
        let unseen = self
            .shelves
            .iter_mut()
            .filter(|shelf| shelf.sent < shelf.used);
        let parts = unseen.map(|shelf| {
            let left = std::mem::replace(&mut shelf.sent, shelf.used);
            [left, shelf.y, shelf.used - left, shelf.height]
        });
        let parts: Vec<_> = parts.collect();
        if parts.is_empty() {
            return Ok(());
        }
        backend.upload_glyphs(GlyphPage {
            size: self.size,
            pixels: &self.pixels,
            parts: &parts,
            new: std::mem::take(&mut self.new),
        })
    }

    /// Reserves space with a one-texel gap, doubling the page until it fits.
    fn place(&mut self, width: u32, height: u32) -> Option<[u32; 2]> {
        loop {
            if let Some(position) = self.shelve(width + 1, height + 1) {
                return Some(position);
            }
            if self.size == LAST_PAGE {
                return None;
            }
            self.grow();
        }
    }

    fn shelve(&mut self, width: u32, height: u32) -> Option<[u32; 2]> {
        let size = self.size;
        // Tall shelves would waste space on small glyphs.
        let fits = |shelf: &&mut Shelf| {
            shelf.height >= height && shelf.height <= height * 2 && shelf.used + width <= size
        };
        let shelf = self.shelves.iter_mut().filter(fits);
        if let Some(shelf) = shelf.min_by_key(|shelf| shelf.height) {
            let position = [shelf.used, shelf.y];
            shelf.used += width;
            return Some(position);
        }
        let y = self.shelves.last().map_or(0, |last| last.y + last.height);
        if y + height > size || width > size {
            return None;
        }
        self.shelves.push(Shelf {
            y,
            height,
            used: width,
            sent: 0,
        });
        Some([0, y])
    }

    fn grow(&mut self) {
        let old = self.size as usize;
        self.size *= 2;
        let mut pixels = Vec::with_capacity(old * old * 4);
        for row in self.pixels.chunks_exact(old) {
            pixels.extend_from_slice(row);
            pixels.resize(pixels.len() + old, 0);
        }
        pixels.resize(old * old * 4, 0);
        self.pixels = pixels;
        self.new = true;
        for shelf in &mut self.shelves {
            shelf.sent = 0;
        }
    }

    fn write(&mut self, [x, y, width]: [u32; 3], coverage: &[u8]) {
        let start = (y * self.size + x) as usize;
        let rows = coverage.chunks_exact(width as usize);
        for (to, from) in self.pixels[start..]
            .chunks_mut(self.size as usize)
            .zip(rows)
        {
            to[..from.len()].copy_from_slice(from);
        }
    }
}
