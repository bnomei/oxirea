//! Packs images onto shared pages and names the rectangles they end up in.
//!
//! All pages of one atlas share a texture. Sprites from different pages can share a draw
//! call when they also use the same palette, effect and clip.

use crate::gpu::Filter;
use crate::graphics::palette::check_colors;
use crate::{Color, Image, Palette};
use glam::Vec2;
use std::fmt;
use std::sync::atomic::{AtomicU32, Ordering};

/// Edge of a page that is not stretched by a larger image.
const PAGE: u32 = 2048;
/// Longest image edge. Every GPU Oxirea runs on can hold it.
const LONGEST: u32 = 8192;

/// Names one texture for the whole run of the program. Never reused, so a stale name finds
/// nothing instead of someone else's picture.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub(crate) struct TextureId(u32);

impl TextureId {
    pub(crate) fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }

    /// Start of a range of versions that belongs to this texture alone.
    pub(crate) fn first_version(self) -> u64 {
        u64::from(self.0) << 32
    }
}

/// A rectangular view of a texture. Copying it neither copies pixels nor keeps them alive.
///
/// Regions come from [`AtlasBuilder`], [`Target::region`](crate::Target::region) or
/// [`DynamicTexture::region`](crate::DynamicTexture::region). After the texture is freed,
/// drawing the region has no effect.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub struct Region {
    pub(crate) texture: TextureId,
    /// Atlas-owned original table. Parts and cells inherit it.
    pub(crate) original: Option<(Palette, Filter)>,
    pub(crate) page: u16,
    /// Texels `[left, top, width, height]`.
    pub(crate) area: [u16; 4],
}

impl Region {
    /// Width and height in pixels.
    #[inline]
    pub fn size(self) -> Vec2 {
        Vec2::new(f32::from(self.area[2]), f32::from(self.area[3]))
    }

    /// A rectangle inside this region, in its own pixels. Empty, so it draws nothing, when it
    /// does not fit.
    #[must_use]
    #[inline]
    pub fn part(self, x: u16, y: u16, width: u16, height: u16) -> Self {
        let [left, top, w, h] = self.area;
        let fits = u32::from(x) + u32::from(width) <= u32::from(w)
            && u32::from(y) + u32::from(height) <= u32::from(h);
        let area = if fits {
            [left + x, top + y, width, height]
        } else {
            [left, top, 0, 0]
        };
        Self { area, ..self }
    }

    /// Selects a zero-based frame from a sprite sheet, left to right and then top to bottom.
    /// Only whole cells count. A zero cell dimension or an out-of-range index draws nothing.
    #[must_use]
    #[inline]
    pub fn cell(self, width: u16, height: u16, index: u16) -> Self {
        let [left, top, w, h] = self.area;
        let columns = w.checked_div(width).unwrap_or(0);
        // Reciprocal multiplication gives the exact quotient for a u16 index.
        // The reciprocal can be hoisted out of loops over cells in the same sheet.
        let inverse = u64::from(u32::MAX / u32::from(columns.max(1))) + 1;
        let row = ((u64::from(index) * inverse) >> 32) as u32;
        let bottom = (row + 1) * u32::from(height);
        let area = if columns > 0 && bottom <= u32::from(h) {
            let column = index - row as u16 * columns;
            let (x, y) = (column * width, bottom as u16 - height);
            [left + x, top + y, width, height]
        } else {
            [left, top, 0, 0]
        };
        Self { area, ..self }
    }

    #[inline]
    pub(crate) fn is_empty(self) -> bool {
        self.area[2] == 0 || self.area[3] == 0
    }
}

/// Names the loaded pages of one [`AtlasBuilder`], to free them together with
/// [`Graphics::unload`](crate::Graphics::unload).
///
/// Dropping it frees nothing: a game that keeps its art for good can ignore it.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub struct Atlas(pub(crate) TextureId);

/// Collects images before they are loaded. Plain pixels, so a worker thread can fill it.
///
/// Images are packed onto pages of 2048 pixels, wider or taller ones onto larger pages. Pack
/// what appears together into one atlas, because sprites from two atlases never share a draw
/// call.
///
/// # Examples
///
/// ```
/// use oxirea::prelude::*;
///
/// /// The part of a game's start that loads its art.
/// fn load(graphics: &mut Graphics) -> Result<[Region; 4], StartError> {
///     let mut atlas = AtlasBuilder::new(Filter::Nearest);
///     let walk = atlas.add(&Image::filled(64, 16, Color::WHITE)?)?;
///     graphics.load(atlas)?;
///     Ok([0, 1, 2, 3].map(|frame| walk.cell(16, 16, frame)))
/// }
/// ```
pub struct AtlasBuilder {
    pub(crate) id: TextureId,
    pub(crate) filter: Filter,
    pub(crate) pages: Vec<Page>,
    pub(crate) palettes: Vec<(Palette, Vec<Color>)>,
    /// Pixels per row of every page.
    pub(crate) stride: u32,
}

/// A picture that cannot be packed or indexed on an atlas page.
#[non_exhaustive]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AtlasError {
    /// The image is longer than 8192 pixels in one direction.
    TooLarge {
        /// Width of the image.
        width: u32,
        /// Height of the image.
        height: u32,
    },
    /// The atlas would need more than 256 pages. Split it by level or screen.
    Full,
    /// Invalid original colors, dimensions, indices or coverage.
    Palette(&'static str),
}

impl AtlasBuilder {
    /// Starts an empty atlas. Every image in it is filtered the same way.
    pub fn new(filter: Filter) -> Self {
        Self {
            id: TextureId::new(),
            filter,
            pages: Vec::new(),
            palettes: Vec::new(),
            stride: PAGE,
        }
    }

    /// Copies `image` onto a page. The region can be recorded right away and shows its picture
    /// once the atlas is loaded.
    ///
    /// # Errors
    ///
    /// Returns an error when the image is too large or the atlas has too many pages. The atlas
    /// is unchanged and can still be loaded.
    pub fn add(&mut self, image: &Image) -> Result<Region, AtlasError> {
        let region = self.reserve(image.width(), image.height())?;
        for (from, to) in image
            .pixels()
            .chunks_exact(image.width() as usize * 4)
            .zip(self.rows(region))
        {
            premultiply(from, to);
        }
        Ok(region)
    }

    /// Indexes exact RGB matches before premultiplication. Unlisted pixels keep their color.
    /// Use the same ordered colors with [`Graphics::create_palette`](crate::Graphics::create_palette).
    /// A sprite without an override draws the original image. See [`Palette`] for an
    /// example that cycles colors without changing the sprite.
    ///
    /// # Errors
    /// As for [`Self::add`], or if `originals` is not 1–256 distinct opaque colors.
    pub fn add_paletted(
        &mut self,
        image: &Image,
        originals: &[Color],
    ) -> Result<Region, AtlasError> {
        check_colors(originals, true).map_err(AtlasError::Palette)?;
        // At most 256 keys. Hash the RGB bytes into 2048 buckets and chain colliding
        // slots. Always check the full key, including for pixels outside the palette.
        let bucket = |c: Color| {
            let rgb = u32::from_be_bytes([0, c.r, c.g, c.b]);
            (rgb.wrapping_mul(0x9e37_79b9) >> 21) as usize
        };
        let mut heads = [None; 2048];
        let mut next = [None; 256];
        for (i, &key) in originals.iter().enumerate() {
            next[i] = heads[bucket(key)].replace(i as u8);
        }
        let mut region = self.add(image)?;
        region.original = Some((self.original(originals), self.filter));
        for (from, to) in image
            .pixels()
            .chunks_exact(image.width() as usize * 4)
            .zip(self.rows(region))
        {
            for (rgba, pixel) in from.chunks_exact(4).zip(to.chunks_exact_mut(4)) {
                let key = Color::rgb(rgba[0], rgba[1], rgba[2]);
                let mut current = heads[bucket(key)];
                while let Some(slot) = current {
                    if originals[slot as usize] == key {
                        // Blue with zero alpha cannot be a premultiplied color. Keep all 256 slots.
                        pixel.copy_from_slice(&[slot, rgba[3], 255, 0]);
                        break;
                    }
                    current = next[slot as usize];
                }
            }
        }
        Ok(region)
    }

    /// Imports one zero-based palette index per pixel, top row first. `coverage` supplies
    /// a separate alpha byte per pixel, or `None` for a fully opaque image.
    /// Use [`Graphics::create_indexed_palette`](crate::Graphics::create_indexed_palette)
    /// with the same slot order to edit repeated colors independently.
    ///
    /// # Examples
    ///
    /// Both lamps start red. Only the second lamp turns green, even though the
    /// original image has no RGB difference between the two pixels.
    ///
    /// ```
    /// use oxirea::prelude::*;
    ///
    /// fn lamps(g: &mut Graphics) -> Result<Sprite, StartError> {
    ///     let red = Color::rgb(255, 0, 0);
    ///     let originals = [red, red];
    ///     let mut atlas = AtlasBuilder::new(Filter::Nearest);
    ///     let region = atlas.add_indexed(2, 1, &[0, 1], None, &originals)?;
    ///     g.load(atlas)?;
    ///     let colors = g.create_indexed_palette(&originals)?;
    ///     g.set_palette_slot(colors, 1, Color::rgb(0, 255, 0))?;
    ///     Ok(Sprite::new(region).with_palette(colors))
    /// }
    /// # #[cfg(feature = "testkit")]
    /// # lamps(oxirea::testkit::Stage::blind(2., 1.).graphics()).unwrap();
    /// ```
    ///
    /// # Errors
    /// As for [`Self::add`]. Both dimensions must be positive and each supplied plane must
    /// contain `width * height` bytes. Every index must select one of 1–256 opaque colors
    /// in `originals`, even for a transparent pixel.
    pub fn add_indexed(
        &mut self,
        width: u32,
        height: u32,
        indices: &[u8],
        coverage: Option<&[u8]>,
        originals: &[Color],
    ) -> Result<Region, AtlasError> {
        check_colors(originals, false).map_err(AtlasError::Palette)?;
        if width == 0
            || height == 0
            || u64::from(width) * u64::from(height) != indices.len() as u64
            || coverage.is_some_and(|a| a.len() != indices.len())
            || indices
                .iter()
                .any(|&slot| usize::from(slot) >= originals.len())
        {
            return Err(AtlasError::Palette("invalid indexed picture"));
        }
        let mut region = self.reserve(width, height)?;
        region.original = Some((self.original(originals), self.filter));
        for (i, pixel) in self
            .rows(region)
            .flat_map(|row| row.chunks_exact_mut(4))
            .enumerate()
        {
            pixel.copy_from_slice(&[indices[i], coverage.map_or(255, |a| a[i]), 255, 0]);
        }
        Ok(region)
    }

    fn original(&mut self, colors: &[Color]) -> Palette {
        if let Some((id, _)) = self.palettes.iter().find(|(_, keys)| keys == colors) {
            return *id;
        }
        let id = Palette(TextureId::new());
        self.palettes.push((id, colors.to_vec()));
        id
    }

    fn reserve(&mut self, width: u32, height: u32) -> Result<Region, AtlasError> {
        if width > LONGEST || height > LONGEST {
            return Err(AtlasError::TooLarge { width, height });
        }
        let limit = PAGE.max(height);
        let found = (0..self.pages.len())
            .filter(|_| width <= self.stride)
            .find_map(|page| Some((page, self.pages[page].place(width, height, limit)?)));
        let (page, [x, y]) = match found {
            Some(found) => found,
            None if self.pages.len() == 256 => return Err(AtlasError::Full),
            None => {
                self.widen(width);
                let mut page = Page::new(self.stride);
                let place = page.place(width, height, limit).unwrap_or_default();
                self.pages.push(page);
                (self.pages.len() - 1, place)
            }
        };
        let bottom = (y + height) as usize * self.stride as usize * 4;
        let pixels = &mut self.pages[page].pixels;
        if pixels.len() < bottom {
            pixels.resize(bottom, 0);
        }
        Ok(Region {
            texture: self.id,
            original: None,
            page: page as u16,
            area: [x, y, width, height].map(|v| v as u16),
        })
    }

    fn rows(&mut self, region: Region) -> impl Iterator<Item = &mut [u8]> {
        let [x, y, width, height] = region.area.map(usize::from);
        let stride = self.stride as usize * 4;
        self.pages[usize::from(region.page)].pixels[y * stride..(y + height) * stride]
            .chunks_exact_mut(stride)
            .map(move |row| &mut row[x * 4..(x + width) * 4])
    }

    /// Size that holds every page.
    pub(crate) fn extent(&self) -> [u32; 2] {
        self.pages.iter().fold([1, 1], |[w, h], page| {
            [w.max(page.used[0]), h.max(page.used[1])]
        })
    }

    /// Gives every page rows of at least `width` pixels.
    fn widen(&mut self, width: u32) {
        if width <= self.stride {
            return;
        }
        for page in &mut self.pages {
            let mut pixels =
                Vec::with_capacity(page.pixels.len() / self.stride as usize * width as usize);
            for row in page.pixels.chunks_exact(self.stride as usize * 4) {
                pixels.extend_from_slice(row);
                pixels.resize(pixels.len() + (width - self.stride) as usize * 4, 0);
            }
            page.pixels = pixels;
            page.skyline.push([self.stride, 0]);
            page.width = width;
        }
        self.stride = width;
    }
}

impl fmt::Debug for AtlasBuilder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AtlasBuilder")
            .field("filter", &self.filter)
            .field("pages", &self.pages.len())
            .finish_non_exhaustive()
    }
}

impl fmt::Display for AtlasError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge { width, height } => {
                write!(f, "image of {width}x{height} pixels exceeds {LONGEST}")
            }
            Self::Full => f.write_str("atlas needs more than 256 pages"),
            Self::Palette(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for AtlasError {}

/// Atlas storage and a skyline tracking occupied space. A page can mix premultiplied
/// RGBA with `[slot, coverage, 255, 0]` markers decoded by `gpu/palette.glsl`.
pub(crate) struct Page {
    pub(crate) pixels: Vec<u8>,
    /// Right and bottom edge of everything placed.
    used: [u32; 2],
    /// Steps `[x, y]` from left to right: free space starts at `y` from `x` to the next step.
    skyline: Vec<[u32; 2]>,
    width: u32,
}

impl Page {
    fn new(width: u32) -> Self {
        Self {
            pixels: Vec::new(),
            used: [0, 0],
            skyline: vec![[0, 0]],
            width,
        }
    }

    /// Reserves the leftmost placement with the smallest y coordinate.
    fn place(&mut self, width: u32, height: u32, limit: u32) -> Option<[u32; 2]> {
        let mut best: Option<(usize, u32)> = None;
        for start in 0..self.skyline.len() {
            let x = self.skyline[start][0];
            if x + width > self.width {
                break;
            }
            // Reject a candidate as soon as a skyline step reaches the height bound.
            let bound = best.map_or(limit + 1 - height, |(_, top)| top);
            let mut under = self.skyline[start..]
                .iter()
                .take_while(|step| step[0] < x + width);
            let y = under.try_fold(0, |y, step| (step[1] < bound).then_some(y.max(step[1])));
            if let Some(y) = y {
                best = Some((start, y));
            }
        }
        let (start, y) = best?;
        let x = self.skyline[start][0];
        let end = x + width;
        let covered = self.skyline[start..]
            .iter()
            .take_while(|step| step[0] < end)
            .count();
        let after = self.skyline[start + covered - 1][1];
        let next = self
            .skyline
            .get(start + covered)
            .map_or(self.width, |step| step[0]);
        let rest = (end < next).then_some([end, after]);
        self.skyline.splice(
            start..start + covered,
            [Some([x, y + height]), rest].into_iter().flatten(),
        );
        self.skyline.dedup_by_key(|step| step[1]);
        self.used = [self.used[0].max(end), self.used[1].max(y + height)];
        Some([x, y])
    }
}

/// Premultiplies RGB by alpha, rounding to the nearest byte and preserving alpha.
/// Transparent texels contribute no color during filtering or blending.
// Keep this out of the row loop so the compiler can vectorize it independently.
#[inline(never)]
pub(crate) fn premultiply(from: &[u8], to: &mut [u8]) {
    // Process eight pixels with per-byte multipliers; multiplying alpha by 255 preserves it.
    // AArch64 uses the pixel loop below, which supports deinterleaving vector loads.
    let blocks = from.len() / 32 * 32 * usize::from(cfg!(not(target_arch = "aarch64")));
    let ((from, last_from), (to, last_to)) = (from.split_at(blocks), to.split_at_mut(blocks));
    let mut by = [255; 32];
    for (to, from) in to.chunks_exact_mut(32).zip(from.chunks_exact(32)) {
        for (by, from) in by.chunks_exact_mut(4).zip(from.chunks_exact(4)) {
            by.copy_from_slice(&[from[3], from[3], from[3], 255]);
        }
        for ((to, &from), &by) in to.iter_mut().zip(from).zip(&by) {
            *to = scale(from, by);
        }
    }
    for (to, from) in last_to.chunks_exact_mut(4).zip(last_from.chunks_exact(4)) {
        to[0] = scale(from[0], from[3]);
        to[1] = scale(from[1], from[3]);
        to[2] = scale(from[2], from[3]);
        to[3] = from[3];
    }
}

/// Returns `channel * by / 255`, rounded exactly for every pair of bytes.
#[inline]
fn scale(channel: u8, by: u8) -> u8 {
    let v = u16::from(channel) * u16::from(by) + 128;
    ((v + (v >> 8)) >> 8) as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Color;

    fn solid(width: u32, height: u32) -> Image {
        Image::filled(width, height, Color::WHITE).unwrap()
    }

    #[test]
    fn premultiplying_rounds_every_pair_to_the_nearest_byte() {
        for a in 0..=255u8 {
            for c in 0..=255u8 {
                let mut out = [0; 4];
                premultiply(&[c, 0, 255, a], &mut out);
                let exact = (f64::from(c) * f64::from(a) / 255.0).round() as u8;
                assert_eq!(out, [exact, 0, a, a]);
            }
        }
    }

    #[test]
    fn images_never_overlap_and_spill_onto_new_pages() {
        let mut atlas = AtlasBuilder::new(Filter::Nearest);
        let mut seed = 7u32;
        let mut random = |most: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) % most + 1
        };
        let regions: Vec<_> = (0..500)
            .map(|_| atlas.add(&solid(random(300), random(200))).unwrap())
            .collect();
        for (i, a) in regions.iter().enumerate() {
            let [ax, ay, aw, ah] = a.area.map(u32::from);
            assert!(ax + aw <= PAGE && ay + ah <= PAGE);
            for b in &regions[..i] {
                let [bx, by, bw, bh] = b.area.map(u32::from);
                let apart = ax + aw <= bx || bx + bw <= ax || ay + ah <= by || by + bh <= ay;
                assert!(a.page != b.page || apart, "{a:?} overlaps {b:?}");
            }
        }
        let filled: f32 = regions.iter().map(|r| r.size().element_product()).sum();
        let pages = filled / (PAGE * PAGE) as f32;
        assert!(
            (atlas.pages.len() as f32) < pages + 1.5,
            "{} pages for {pages}",
            atlas.pages.len()
        );
    }

    #[test]
    fn a_wide_image_keeps_earlier_pixels_in_place() {
        let mut atlas = AtlasBuilder::new(Filter::Linear);
        let small = atlas.add(&Image::filled(3, 2, Color::rgba(200, 100, 0, 128)).unwrap());
        let small = small.unwrap();
        let wide = atlas.add(&solid(3000, 5)).unwrap();
        assert_eq!((wide.page, atlas.stride), (1, 3000));
        let [x, y, ..] = small.area.map(usize::from);
        let at = ((y + 1) * 3000 + x + 2) * 4;
        assert_eq!(
            atlas.pages[0].pixels[at..at + 8],
            [100, 50, 0, 128, 0, 0, 0, 0]
        );
        assert_eq!(
            atlas.add(&solid(9000, 1)),
            Err(AtlasError::TooLarge {
                width: 9000,
                height: 1
            })
        );
    }

    #[test]
    fn a_full_atlas_refuses_an_image_and_stays_usable() {
        let mut atlas = AtlasBuilder::new(Filter::Nearest);
        for _ in 0..256 {
            // Taken without pixels, or this test would need four gigabytes.
            let mut page = Page::new(PAGE);
            page.place(PAGE, PAGE - 1, PAGE).unwrap();
            atlas.pages.push(page);
        }
        assert_eq!(atlas.add(&solid(1, 2)), Err(AtlasError::Full));
        assert_eq!(atlas.add(&solid(1, 1)).unwrap().area[1], PAGE as u16 - 1);
    }

    #[test]
    fn cells_count_row_by_row_and_end_with_the_sheet() {
        let mut atlas = AtlasBuilder::new(Filter::Nearest);
        atlas.add(&solid(10, 10)).unwrap();
        let sheet = atlas.add(&solid(130, 256)).unwrap();
        let [left, top, ..] = sheet.area;
        assert_eq!(sheet.cell(8, 16, 17).area, [left + 8, top + 16, 8, 16]);
        for (width, height, index) in [(8, 16, 256), (8, 16, 0x2026), (0, 16, 1), (131, 1, 0)] {
            assert!(sheet.cell(width, height, index).is_empty());
        }
        assert_eq!(sheet.part(130, 0, 1, 1).size(), Vec2::ZERO);
        assert_eq!(sheet.part(129, 255, 1, 1).size(), Vec2::ONE);
    }
}
