//! Editable color tables for indexed sprites and post-composited views.
//!
//! Original RGB keys and slot order stay fixed. Edits change the displayed row and
//! its version, so retained draws can pick up new colors without repacking the atlas.
//! Cameras and the window share nearest-color grids by palette and distance metric.

use super::{DynamicTexture, Graphics, GraphicsError, Target, Texture};
use crate::atlas::TextureId;
use crate::gpu::{
    Attachment, BackendError, Filter, Recording, TextureDesc, TextureSlot, TextureUse,
};
use crate::{Color, Effect, Region};
use glam::{DVec3, IVec3, Vec3};
use std::ops::Range;

/// A GPU color table owned by [`Graphics`]. Copying the handle shares edits;
/// [`Graphics::clone_palette`] takes an independent copy of the current colors.
///
/// A recorded scene stores the handle. All draws using it see the latest colors
/// when submitted, even if recorded before an edit. Release the table with
/// [`Graphics::destroy_palette`] when it is no longer needed.
///
/// # Flash the sky and cycle the water
///
/// Give [`AtlasBuilder::add_paletted`](crate::AtlasBuilder::add_paletted) and
/// [`Graphics::create_palette`] the same ordered RGB keys. Only exact matches
/// in the source image become editable. Other colors and per-pixel alpha survive.
/// A second sprite using the same region without a palette keeps its original colors.
///
/// ```
/// use oxirea::prelude::*;
///
/// const SKY: Color = Color::hex(0x87ceeb);
///
/// fn load(g: &mut Graphics, coast: &Image) -> Result<(Scene, Palette), StartError> {
///     let keys = [SKY, Color::hex(0x175088), Color::hex(0x268ac0), Color::hex(0x64bedd)];
///     let mut atlas = AtlasBuilder::new(Filter::Nearest);
///     let region = atlas.add_paletted(coast, &keys)?;
///     g.load(atlas)?;
///     let colors = g.create_palette(&keys)?;
///     let mut scene = Scene::new();
///     scene.sprite(region.size() * 0.5, Sprite::new(region).with_palette(colors));
///     Ok((scene, colors))
/// }
///
/// fn tick(g: &mut Graphics, colors: Palette, flash: bool) -> Result<(), GraphicsError> {
///     let sky = if flash { Color::hex(0xff3020) } else { SKY };
///     g.set_palette_color(colors, SKY, sky)?;
///     g.rotate_palette(colors, 1..4, 1) // Only the three water slots move.
/// }
/// # #[cfg(feature = "testkit")]
/// # {
/// # let mut stage = oxirea::testkit::Stage::new(2., 1.).unwrap();
/// # let mut coast = Image::filled(2, 1, SKY).unwrap();
/// # coast.set_pixel(1, 0, Color::hex(0x175088));
/// # let (scene, colors) = load(stage.graphics(), &coast).unwrap();
/// # for (flash, sky, water) in [(true, Color::hex(0xff3020), 0x64bedd), (false, SKY, 0x268ac0)] {
/// #     tick(stage.graphics(), colors, flash).unwrap();
/// #     stage.frame(0.1, &mut |f| {
/// #         f.graphics.window(Color::BLACK).draw(&scene, f.screen.camera());
/// #         Flow::Wait
/// #     });
/// #     let image = stage.picture().unwrap();
/// #     assert_eq!(image.pixel(0, 0), Some(sky));
/// #     assert_eq!(image.pixel(1, 0), Some(Color::hex(water)));
/// # }
/// # }
/// ```
///
/// Call `load` once and `tick` once per animation step, then draw the same scene.
/// `SKY` always means the original blue, even when that slot displays red.
/// Use [indexed slots](crate::AtlasBuilder::add_indexed) if two parts of the
/// image start with identical colors but should animate independently.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub struct Palette(pub(crate) TextureId);

/// Mapping for one [camera](crate::Camera::with_palette) or the
/// [finished window](Graphics::set_screen_palette).
///
/// Matching uses the blended pixel's straight RGB and preserves its alpha. To
/// address an original color before blending, use [`crate::Sprite::with_palette`].
///
/// # Choose the scope and the distance metric
///
/// A window mapping includes the clear color, every camera and the HUD. Use
/// [`Camera::with_palette`](crate::Camera::with_palette) instead to limit one view.
/// [`Replace`](Self::Replace) leaves unlisted colors alone. The nearest modes
/// map every color to a displayed slot. With only black and white, pure green
/// is closer to black in sRGB bytes but closer to white in OKLab.
///
/// ```
/// use oxirea::prelude::*;
///
/// fn limit_window(g: &mut Graphics, inks: Palette, perceptual: bool) -> Result<(), GraphicsError> {
///     let mapping = if perceptual {
///         ScreenPalette::NearestOklab(inks)
///     } else {
///         ScreenPalette::Nearest(inks)
///     };
///     g.set_screen_palette(Some(mapping))
/// }
/// # #[cfg(feature = "testkit")]
/// # {
/// # let mut stage = oxirea::testkit::Stage::new(1., 1.).unwrap();
/// # let inks = stage.graphics().create_palette(&[Color::BLACK, Color::WHITE]).unwrap();
/// # for (perceptual, expected) in [(false, Color::BLACK), (true, Color::WHITE)] {
/// #     limit_window(stage.graphics(), inks, perceptual).unwrap();
/// #     stage.frame(0., &mut |f| { f.graphics.window(Color::hex(0x00ff00)); Flow::Wait });
/// #     assert_eq!(stage.picture().unwrap().pixel(0, 0), Some(expected));
/// # }
/// # }
/// ```
///
/// Pass `None` to [`Graphics::set_screen_palette`] to remove the pass. Moving
/// sprites and cameras reuse the nearest-color lookup grid. Editing the palette
/// rebuilds it on the next draw. Small sRGB palettes (under 16 colors) skip the grid.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub enum ScreenPalette {
    /// Replace exact original RGB keys. All other pixels pass through. The original
    /// keys must be unique, even if every displayed slot now has a different color.
    Replace(Palette),
    /// Choose the nearest displayed RGB by squared sRGB byte distance. First slot wins ties.
    Nearest(Palette),
    /// Choose the closest displayed color by perceptual distance in OKLab.
    /// The first slot wins equal scores. Very close matches can vary across GPUs.
    NearestOklab(Palette),
}

impl ScreenPalette {
    fn palette(self) -> Palette {
        match self {
            Self::Replace(p) | Self::Nearest(p) | Self::NearestOklab(p) => p,
        }
    }
}

pub(crate) fn check_colors(colors: &[Color], distinct: bool) -> Result<(), &'static str> {
    if !(1..=256).contains(&colors.len()) || colors.iter().any(|c| c.a != 255) {
        return Err("a palette needs 1 to 256 opaque colors");
    }
    if distinct
        && colors
            .iter()
            .enumerate()
            .any(|(i, c)| colors[..i].contains(c))
    {
        return Err("RGB keys must be unique; use indexed slots for repeated colors");
    }
    Ok(())
}

#[derive(Clone)]
pub(super) struct Table {
    pub(super) owner: Option<TextureId>,
    originals: Vec<Color>,
    unique: bool,
    // Row 0: displayed RGBA in slot order. Row 1: sorted RGB keys with the slot in alpha.
    pixels: Vec<u8>,
    dirty: bool,
}

impl Table {
    pub(super) fn new(originals: Vec<Color>, owner: Option<TextureId>) -> Self {
        let mut keys: Vec<_> = originals
            .iter()
            .enumerate()
            .map(|(i, c)| [c.r, c.g, c.b, i as u8])
            .collect();
        keys.sort_unstable();
        let unique = keys.windows(2).all(|pair| pair[0][..3] != pair[1][..3]);
        let mut pixels = Vec::with_capacity(originals.len() * 8);
        pixels.extend(originals.iter().flat_map(|color| color.bytes()));
        pixels.extend(keys.into_iter().flatten());
        Self {
            owner,
            originals,
            unique,
            pixels,
            dirty: false,
        }
    }

    fn desc(&self) -> TextureDesc {
        TextureDesc {
            width: self.originals.len() as u32,
            height: 2,
            layers: 1,
            filter: Filter::Nearest,
        }
    }
}

impl Graphics {
    /// Creates one editable slot per original RGB key. The initial colors are the originals.
    ///
    /// # Errors
    /// Returns an error for anything other than 1–256 distinct opaque colors or a failed upload.
    pub fn create_palette(&mut self, originals: &[Color]) -> Result<Palette, GraphicsError> {
        check_colors(originals, true).map_err(GraphicsError::Palette)?;
        self.create_indexed_palette(originals)
    }

    /// Creates a palette for [`AtlasBuilder::add_indexed`](crate::AtlasBuilder::add_indexed).
    /// Unlike [`Self::create_palette`], repeated starting colors are allowed.
    ///
    /// # Errors
    /// Returns an error for anything other than 1–256 opaque colors or a failed upload.
    pub fn create_indexed_palette(
        &mut self,
        originals: &[Color],
    ) -> Result<Palette, GraphicsError> {
        check_colors(originals, false).map_err(GraphicsError::Palette)?;
        self.load_palette(
            Palette(TextureId::new()),
            Table::new(originals.to_vec(), None),
        )
    }

    pub(super) fn load_palette(
        &mut self,
        id: Palette,
        mut table: Table,
    ) -> Result<Palette, GraphicsError> {
        let slot = self.free_slot();
        let desc = table.desc();
        self.backend.create_pictures(
            slot,
            desc,
            desc.width,
            std::slice::from_ref(&table.pixels),
        )?;
        let mut texture = Texture::new(id.0, None);
        table.dirty = false;
        texture.palette = Some(Box::new(table));
        self.put(slot, texture);
        Ok(id)
    }

    fn table(&self, id: Palette) -> Result<(TextureSlot, &Table), GraphicsError> {
        let slot = self.slot(id.0).ok_or(GraphicsError::Palette(
            "palette is gone or belongs to another context",
        ))?;
        Ok((
            slot,
            self.textures[slot as usize]
                .palette
                .as_deref()
                .expect("a palette slot"),
        ))
    }

    /// Copies the original slot order and current displayed colors, including swaps
    /// and rotations. Both palettes remain compatible with the same regions and
    /// can be edited or destroyed independently.
    ///
    /// # Errors
    /// Returns an error for a missing palette or a failed upload.
    pub fn clone_palette(&mut self, palette: Palette) -> Result<Palette, GraphicsError> {
        let (_, table) = self.table(palette)?;
        self.load_palette(Palette(TextureId::new()), table.clone())
    }

    pub(crate) fn check_display_palette(&self, palette: Palette) -> Result<(), GraphicsError> {
        if self.table(palette)?.1.originals.len() != 2 {
            return Err(GraphicsError::Palette("a one-bit display needs two colors"));
        }
        Ok(())
    }

    /// Checks a sprite binding after [`Self::load`] without recording a frame.
    /// Only the original colors and their order matter. Edits to displayed colors
    /// do not invalidate a binding.
    ///
    /// # Errors
    /// Rejects a missing table, ordinary RGBA region, or different original slot order.
    pub fn validate_palette(&self, region: Region, palette: Palette) -> Result<(), GraphicsError> {
        self.palette_binding(region.original.map(|(id, _)| id), Some(palette))
            .map(|_| ())
    }

    pub(super) fn palette_binding(
        &self,
        original: Option<Palette>,
        palette: Option<Palette>,
    ) -> Result<Option<TextureUse>, GraphicsError> {
        let Some(id) = palette.or(original) else {
            return Ok(None);
        };
        let (slot, table) = self.table(id)?;
        if let Some(original) = original {
            if id == original || self.table(original)?.1.originals == table.originals {
                return Ok(Some(TextureUse { slot, version: 0 }));
            }
        }
        Err(GraphicsError::Palette(
            "region and palette must share their original colors in slot order",
        ))
    }

    /// Changes only pixels authored with `original`, even if another slot now displays it.
    /// Set it back to the original color to restore it. Alpha comes from each source pixel.
    ///
    /// # Errors
    /// Rejects missing or ambiguous keys, nonopaque replacements and invalid handles.
    pub fn set_palette_color(
        &mut self,
        palette: Palette,
        original: Color,
        color: Color,
    ) -> Result<(), GraphicsError> {
        let keys = &self.table(palette)?.1.originals;
        let mut matches = keys.iter().enumerate().filter(|(_, c)| **c == original);
        let (index, _) = matches
            .next()
            .ok_or(GraphicsError::Palette("unknown original color"))?;
        if matches.next().is_some() {
            return Err(GraphicsError::Palette(
                "ambiguous original color; edit the slot instead",
            ));
        }
        self.set_palette_slot(palette, index, color)
    }

    /// Changes a displayed color by zero-based slot, including a repeated starting color.
    ///
    /// # Errors
    /// Rejects a missing palette or slot or a nonopaque color.
    pub fn set_palette_slot(
        &mut self,
        palette: Palette,
        index: usize,
        color: Color,
    ) -> Result<(), GraphicsError> {
        if color.a != 255 {
            return Err(GraphicsError::Palette("palette colors must be opaque"));
        }
        self.edit_palette(palette, index..index.saturating_add(1), |slot| {
            slot.copy_from_slice(&color.bytes())
        })
    }

    /// Rotates the current colors in a half-open slot range. Positive steps move right;
    /// negative steps move left. Original keys never move.
    ///
    /// # Errors
    /// Rejects a missing palette or an empty or out-of-bounds range.
    pub fn rotate_palette(
        &mut self,
        palette: Palette,
        slots: Range<usize>,
        steps: i32,
    ) -> Result<(), GraphicsError> {
        self.edit_palette(palette, slots, |bytes| {
            let shift = steps.rem_euclid((bytes.len() / 4) as i32) as usize;
            bytes.rotate_right(shift * 4);
        })
    }

    fn edit_palette(
        &mut self,
        palette: Palette,
        slots: Range<usize>,
        edit: impl FnOnce(&mut [u8]),
    ) -> Result<(), GraphicsError> {
        let (slot, table) = self.table(palette)?;
        if slots.is_empty() || slots.end > table.originals.len() {
            return Err(GraphicsError::Palette(
                "palette slot range is empty or out of bounds",
            ));
        }
        let texture = &mut self.textures[slot as usize];
        let table = texture.palette.as_deref_mut().unwrap();
        let range = slots.start * 4..slots.end * 4;
        let mut before = [0; 256 * 4];
        let before = &mut before[..range.len()];
        let colors = &mut table.pixels[range];
        before.copy_from_slice(colors);
        edit(colors);
        if before != colors {
            table.dirty = true;
            texture.version += 1;
        }
        Ok(())
    }

    // Coalesce edits until a draw or capture actually samples the table. A nearest
    // pass with a grid reads the CPU colors directly and never needs this upload.
    pub(super) fn upload_palette(&mut self, slot: TextureSlot) -> Result<(), BackendError> {
        let Some(table) = self.textures[slot as usize].palette.as_deref_mut() else {
            // An already resolved camera may bind a nearest-color grid during capture.
            return Ok(());
        };
        if !table.dirty {
            return Ok(());
        }
        self.backend.update_rows(slot, 0, &table.pixels)?;
        table.dirty = false;
        Ok(())
    }

    /// Frees the table and disables its screen pass, if any. Sprites still referencing
    /// it stop drawing on subsequent recordings. Cameras skip the missing mapping but
    /// keep their shader effect. Destroying a stale handle does nothing.
    pub fn destroy_palette(&mut self, palette: Palette) {
        if self
            .screen_pass
            .as_ref()
            .is_some_and(|pass| pass.mode.palette() == palette)
        {
            self.disable_screen_pass();
        }
        self.free(palette.0);
    }
}

/// An optional final pass. The normal window recording caches the unmapped composition.
pub(super) struct ScreenPass {
    mode: ScreenPalette,
    target: Option<Target>,
    output: Recording,
    valid: bool,
}

/// Candidate lists shared by views using the same palette and distance metric.
/// Rebuilt on the first use after an edit and freed after a frame without a user.
pub(super) struct Grid {
    mode: ScreenPalette,
    version: Option<u64>,
    texture: DynamicTexture,
    used: bool,
}

// Match the sRGB transfer and D65 matrices in screen.glsl. The offset places both
// signed axes in [0, 1] without changing distances. Convert only on palette edits.
fn oklab(rgb: &[u8]) -> Vec3 {
    let [r, g, b] = [rgb[0], rgb[1], rgb[2]].map(|byte| {
        let x = f64::from(byte) / 255.;
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    });
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    DVec3::new(
        0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s + 0.5,
        0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s + 0.5,
    )
    .as_vec3()
}

/// Candidate coordinates grouped by axis for vectorized distance tests.
struct Colors {
    axes: [[f32; 256]; 3],
    slots: [u8; 256],
    len: usize,
}

impl Colors {
    const NONE: Self = Self {
        axes: [[0.; 256]; 3],
        slots: [0; 256],
        len: 0,
    };

    fn push(&mut self, at: [f32; 3], slot: u8) {
        for (axis, value) in self.axes.iter_mut().zip(at) {
            axis[self.len] = value;
        }
        self.slots[self.len] = slot;
        self.len += 1;
    }

    fn at(&self, place: usize) -> [f32; 3] {
        self.axes.each_ref().map(|axis| axis[place])
    }

    /// Returns candidate indices in palette order, preserving first-slot ties.
    ///
    /// The difference of two squared distances is affine, so its minimum over
    /// a cell is at a corner. Discard a color only if the center winner beats
    /// it even at the corner most favorable to that color.
    fn near<'a>(
        &self,
        low: Vec3,
        span: Vec3,
        scores: &mut [f32; 256],
        places: &'a mut [u8; 256],
    ) -> &'a [u8] {
        let center = low + span * 0.5;
        let [xs, ys, zs] = self.axes.each_ref().map(|axis| &axis[..self.len]);
        let scores = &mut scores[..self.len];
        // Distances are never negative, so their bits sort like the numbers.
        let mut best = i32::MAX;
        for i in 0..scores.len() {
            let (x, y, z) = (xs[i] - center.x, ys[i] - center.y, zs[i] - center.z);
            scores[i] = x * x + y * y + z * z;
            best = best.min(scores[i].to_bits() as i32);
        }
        let best = f32::from_bits(best as u32);
        let pivot = scores.iter().position(|&score| score == best).unwrap();
        let [px, py, pz] = self.at(pivot);
        for i in 0..scores.len() {
            let (x, y, z) = ((xs[i] - px).abs(), (ys[i] - py).abs(), (zs[i] - pz).abs());
            // Keep a small margin for float rounding. RGB scores differ by whole units.
            let reach = span.x * x + span.y * y + span.z * z + 0.125;
            scores[i] = scores[i] - best - reach;
        }
        let mut count = 0;
        for (i, &excess) in scores.iter().enumerate() {
            places[count] = i as u8;
            count += usize::from(excess <= 0.);
        }
        &places[..count]
    }
}

/// Occupancy of the OKLab grid in `screen.glsl`. For every 24-bit sRGB color,
/// set bit `L` in entry `a + 16*b` using the shader's clamped cell coordinates.
/// Skipped cells retain length zero, so rounding into one triggers a full search.
#[rustfmt::skip]
const GAMUT: [u16; 256] = [
    0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000,
    0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x00c0, 0x0080, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000,
    0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x01c0, 0x01c0, 0x01c0, 0x0180, 0x0100, 0x0000, 0x0000, 0x0000, 0x0000,
    0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0300, 0x03e0, 0x03e0, 0x03e0, 0x03c0, 0x0380, 0x0300, 0x0200, 0x0000, 0x0000,
    0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0700, 0x07f0, 0x07f0, 0x07f0, 0x07e0, 0x07c0, 0x0780, 0x0700, 0x0400, 0x0000,
    0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0800, 0x0f80, 0x0ff8, 0x0ff8, 0x0ff0, 0x0ff0, 0x0fe0, 0x0fc0, 0x0f00, 0x0e00, 0x0c00,
    0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x1c00, 0x1fc0, 0x1ffc, 0x1ffc, 0x1ff8, 0x1ff0, 0x1fe0, 0x1fc0, 0x1f80, 0x0e00, 0x0c00,
    0x0000, 0x0000, 0x0000, 0x0000, 0x3000, 0x3f00, 0x3fe0, 0x3ffe, 0x3ffe, 0x7ffc, 0x7ff8, 0x3ff0, 0x1fc0, 0x1f80, 0x0e00, 0x0400,
    0x0000, 0x0000, 0x0000, 0x0000, 0x7800, 0xff80, 0xfff0, 0xffff, 0xffff, 0xfffe, 0x7ff8, 0x3ff0, 0x1fc0, 0x0f80, 0x0e00, 0x0000,
    0x0000, 0x0000, 0x0000, 0x6000, 0x7e00, 0xffc0, 0xfffc, 0xffff, 0xffff, 0xfffe, 0x7ff8, 0x3ff0, 0x1fc0, 0x0f80, 0x0600, 0x0000,
    0x0000, 0x0000, 0x0000, 0x7800, 0x7f00, 0xfff0, 0xfffc, 0xfffe, 0xfffe, 0x7ffe, 0x3ff8, 0x1ff0, 0x1fc0, 0x0f80, 0x0600, 0x0000,
    0x0000, 0x0000, 0x6000, 0x7c00, 0x7fc0, 0xfff0, 0xfff0, 0xfff0, 0xfff0, 0x7ff0, 0x3ff0, 0x1fe0, 0x0fc0, 0x0f00, 0x0600, 0x0000,
    0x0000, 0x0000, 0x7000, 0x7e00, 0x7f80, 0xff80, 0xff80, 0xff80, 0x7f80, 0x3f80, 0x1f80, 0x1f80, 0x0f80, 0x0700, 0x0400, 0x0000,
    0x0000, 0x0000, 0x7800, 0x7c00, 0x7c00, 0xfc00, 0xfc00, 0xfc00, 0x7c00, 0x3c00, 0x1c00, 0x0c00, 0x0c00, 0x0000, 0x0000, 0x0000,
    0x0000, 0x0000, 0x6000, 0x6000, 0x6000, 0xe000, 0xe000, 0x6000, 0x2000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000,
    0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000, 0x0000,
];

/// Packs candidate lists for `screen.glsl`. Row zero holds the full palette for
/// overflow cells. RGB cells store up to 64 colors directly; OKLab cells index
/// up to 31 slots whose coordinates occupy rows one through three.
fn nearest_cells(bytes: &[u8], pixels: &mut [u8], perceptual: bool) {
    pixels[..bytes.len()].copy_from_slice(bytes);
    let mut colors = Colors::NONE;
    for (slot, rgb) in bytes.chunks_exact(4).enumerate() {
        let at = if perceptual {
            let lab = oklab(rgb);
            // One byte of each component per RGBA8 row, most significant first.
            for (k, v) in lab.to_array().into_iter().enumerate() {
                let fixed = (v * 16_777_215.).round() as u32;
                for (row, byte) in fixed.to_be_bytes().into_iter().enumerate().skip(1) {
                    pixels[row * 1024 + slot * 4 + k] = byte;
                }
            }
            (lab * 256.).to_array()
        } else {
            [rgb[0], rgb[1], rgb[2]].map(f32::from)
        };
        colors.push(at, slot as u8);
    }
    // Concentrate the OKLab grid on the chroma range reachable from sRGB.
    let (side, step, origin, trim) = if perceptual {
        (16, Vec3::new(16., 10., 10.), Vec3::new(0., 48., 32.), 0.)
    } else {
        (8, Vec3::splat(32.), Vec3::ZERO, 1.)
    };
    let half = side / 2;
    let (mut scores, mut places) = ([0.; 256], [0; 256]);
    let mut local = Colors::NONE;
    for parent in 0..half * half * half {
        let start = IVec3::new(parent % half, parent / half % half, parent / (half * half)) * 2;
        let cells: [IVec3; 8] = std::array::from_fn(|child| {
            let child = child as i32;
            start + IVec3::new(child & 1, (child >> 1) & 1, child >> 2)
        });
        let empty = |c: &IVec3| perceptual && GAMUT[(c.y + 16 * c.z) as usize] >> c.x & 1 == 0;
        if cells.iter().all(empty) {
            continue;
        }
        local.len = 0;
        let low = origin + start.as_vec3() * step;
        for &place in colors.near(low, step * 2. - trim, &mut scores, &mut places) {
            let place = usize::from(place);
            local.push(colors.at(place), colors.slots[place]);
        }
        for cell in cells {
            if empty(&cell) {
                continue;
            }
            let index = cell.dot(IVec3::new(1, side, side * side)) as usize;
            let low = origin + cell.as_vec3() * step;
            let list = local.near(low, step - trim, &mut scores, &mut places);
            let length = |room: usize| {
                if list.len() <= room {
                    list.len() as u8
                } else {
                    0
                }
            };
            if perceptual {
                let row = &mut pixels[4 * 1024 + 32 * index..][..32];
                row[0] = length(31);
                for (slot, &place) in row[1..].iter_mut().zip(list) {
                    *slot = local.slots[usize::from(place)];
                }
            } else {
                let row = &mut pixels[1024 + 256 * index..][..256];
                for (color, &place) in row.chunks_exact_mut(4).zip(list) {
                    color[..3].copy_from_slice(&local.at(usize::from(place)).map(|v| v as u8));
                }
                row[3] = length(64);
            }
        }
    }
}

impl Graphics {
    /// Selects the final window mapping. `None` restores direct rendering. Targets are
    /// unaffected. Record the window as usual each frame, even for a palette-only change.
    ///
    /// # Examples
    ///
    /// Turn every pure red pixel black, including red in the HUD. A red sprite
    /// blended into pink no longer matches the key. To change that sprite before
    /// blending, use a [sprite palette](crate::Sprite::with_palette) instead.
    ///
    /// ```
    /// use oxirea::prelude::*;
    ///
    /// fn hide_red(g: &mut Graphics) -> Result<Palette, GraphicsError> {
    ///     let red = Color::rgb(255, 0, 0);
    ///     let swaps = g.create_palette(&[red])?;
    ///     g.set_palette_color(swaps, red, Color::BLACK)?;
    ///     g.set_screen_palette(Some(ScreenPalette::Replace(swaps)))?;
    ///     Ok(swaps)
    /// }
    /// # #[cfg(feature = "testkit")]
    /// # hide_red(oxirea::testkit::Stage::blind(1., 1.).graphics()).unwrap();
    /// ```
    ///
    /// # Errors
    /// Rejects a missing palette, ambiguous replacement keys or shader compilation failure.
    pub fn set_screen_palette(&mut self, mode: Option<ScreenPalette>) -> Result<(), GraphicsError> {
        let Some(mode) = mode else {
            self.disable_screen_pass();
            return Ok(());
        };
        if self
            .screen_pass
            .as_ref()
            .is_some_and(|pass| pass.mode == mode)
        {
            return Ok(());
        }
        self.mapping_table(mode)?;
        self.mapping_effect()?;
        if let Some(pass) = &mut self.screen_pass {
            pass.mode = mode;
            pass.valid = false;
        } else {
            self.screen_pass = Some(Box::new(ScreenPass {
                mode,
                target: None,
                output: Recording::default(),
                valid: false,
            }));
            self.window.valid = false;
        }
        Ok(())
    }

    fn disable_screen_pass(&mut self) {
        if let Some(pass) = self.screen_pass.take() {
            if let Some(target) = pass.target {
                self.destroy_target(target);
            }
            self.window.valid = false;
        }
    }

    fn mapping_effect(&mut self) -> Result<Effect, GraphicsError> {
        if let Some(effect) = self.palette_effect {
            return Ok(effect);
        }
        let effect = self.load_effect("screen palette", include_str!("../gpu/screen.glsl"))?;
        self.palette_effect = Some(effect);
        Ok(effect)
    }

    pub(super) fn mapping_table(&self, mode: ScreenPalette) -> Result<TextureSlot, GraphicsError> {
        let (slot, table) = self.table(mode.palette())?;
        if matches!(mode, ScreenPalette::Replace(_)) && !table.unique {
            return Err(GraphicsError::Palette("replacement needs unique RGB keys"));
        }
        Ok(slot)
    }

    pub(super) fn mapping(
        &mut self,
        mode: ScreenPalette,
        slot: TextureSlot,
    ) -> Result<(Effect, [f32; 4], TextureUse), GraphicsError> {
        let effect = self.mapping_effect()?;
        let texture = &self.textures[slot as usize];
        let version = texture.version;
        let count = texture.palette.as_ref().unwrap().originals.len();
        let method = match mode {
            ScreenPalette::Replace(_) => 0.,
            ScreenPalette::Nearest(_) if count < 16 => 1.,
            ScreenPalette::Nearest(_) => 2.,
            ScreenPalette::NearestOklab(_) => 3.,
        };
        let params = [count as f32, method, 0., 0.];
        if method < 2. {
            self.upload_palette(slot)?;
            return Ok((effect, params, TextureUse { slot, version }));
        }
        let index = match self.grids.iter().position(|grid| grid.mode == mode) {
            Some(i) => i,
            None => {
                // 128 rows of lists and up to four rows of palette data.
                let texture = self.create_dynamic_texture(256, 132, Filter::Nearest)?;
                self.grids.push(Grid {
                    mode,
                    version: None,
                    texture,
                    used: false,
                });
                self.grids.len() - 1
            }
        };
        let binding = self.slot(self.grids[index].texture.region.texture).unwrap();
        let grid = &mut self.grids[index];
        grid.used = true;
        if grid.version != Some(version) {
            let table = self.textures[slot as usize].palette.as_ref().unwrap();
            let texture = &mut grid.texture;
            nearest_cells(
                &table.pixels[..count * 4],
                &mut texture.pixels,
                matches!(mode, ScreenPalette::NearestOklab(_)),
            );
            self.backend.update_rows(binding, 0, &texture.pixels)?;
            grid.version = Some(version);
        }
        Ok((
            effect,
            params,
            TextureUse {
                slot: binding,
                version,
            },
        ))
    }

    pub(super) fn release_unused_grids(&mut self) {
        for i in (0..self.grids.len()).rev() {
            if !std::mem::take(&mut self.grids[i].used) {
                let grid = self.grids.swap_remove(i);
                self.destroy_dynamic_texture(grid.texture);
            }
        }
    }

    /// Allocate only on a real draw, once per physical window size, before submission.
    pub(super) fn window_attachment(
        &mut self,
        direct: Attachment,
    ) -> Result<Attachment, GraphicsError> {
        let Some(pass) = &self.screen_pass else {
            return Ok(direct);
        };
        let mut target = pass.target;
        let slot = self.intermediate(&mut target, self.size)?;
        let pass = self.screen_pass.as_mut().unwrap();
        if pass.target != target {
            pass.target = target;
            self.window.valid = false;
        }
        Ok(Attachment::Texture(slot))
    }

    /// Resolve a full-size texture exactly once. A palette-only change skips the scene pass.
    pub(super) fn resolve_screen(
        &mut self,
        composition: Attachment,
        onto: Attachment,
        changed: bool,
        begun: &mut bool,
    ) -> Result<bool, GraphicsError> {
        let (Some(pass), Attachment::Texture(slot)) = (&self.screen_pass, composition) else {
            return Ok(changed);
        };
        let (effect, params, binding) = self.mapping(pass.mode, self.mapping_table(pass.mode)?)?;
        let pass = self.screen_pass.as_mut().unwrap();
        let out = &mut pass.output;
        if !changed && pass.valid && out.batches[0].palette == Some(binding) {
            return Ok(false);
        }
        let [w, h] = self.size;
        out.restart(self.size, [0.; 4]);
        out.composite([0, 0, w, h]);
        out.bind(
            0,
            TextureUse { slot, version: 0 },
            Some((effect, params)),
            Some(binding),
        );
        if !std::mem::replace(begun, true) {
            self.backend.begin();
        }
        pass.valid = false;
        pass.valid = self.backend.paint(onto, out)?;
        self.missed |= !pass.valid;
        Ok(pass.valid)
    }
}
