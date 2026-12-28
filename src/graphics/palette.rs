//! Editable color tables for indexed sprites and post-composited views.
//!
//! Original RGB keys and slot order stay fixed. Edits change the displayed row and
//! its version, so retained draws can pick up new colors without repacking the atlas.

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
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub struct Palette(pub(crate) TextureId);

/// Mapping for one [camera](crate::Camera::with_palette) or the
/// [finished window](Graphics::set_screen_palette).
///
/// Matching uses the blended pixel's straight RGB and preserves its alpha. To
/// address an original color before blending, use [`crate::Sprite::with_palette`].
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub enum ScreenPalette {
    /// Replace exact original RGB keys. All other pixels pass through.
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

    /// Creates an independently editable copy, including any swaps and rotations so far.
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

    /// Checks a sprite binding without recording a frame.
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
        let desc = table.desc();
        self.backend.create_pictures(
            slot,
            desc,
            desc.width,
            std::slice::from_ref(&table.pixels),
        )?;
        table.dirty = false;
        Ok(())
    }

    /// Frees the table and disables its screen pass, if any. Sprites still referencing
    /// it stop drawing on subsequent recordings. Destroying a stale handle does nothing.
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

#[derive(Clone, Copy, Default)]
struct Candidate {
    at: Vec3,
    slot: u8,
}

// The squared-distance difference between two colors is affine in the sample.
// Its minimum is at a corner. Drop a color only if it loses even there to the
// center winner. Keep ties in slot order, including on the inclusive cell boundary.
fn candidates(colors: &[Candidate], low: Vec3, span: Vec3) -> impl Iterator<Item = Candidate> + '_ {
    let center = low + span * 0.5;
    let score = |c: Vec3| c.distance_squared(center);
    let pivot = colors
        .iter()
        .min_by_key(|c| score(c.at).to_bits())
        .unwrap()
        .at;
    let best = score(pivot);
    colors.iter().copied().filter(move |c| {
        // Keep a small margin for float rounding. RGB scores differ by whole units.
        c.at.distance_squared(center) - best <= span.dot((c.at - pivot).abs()) + 0.125
    })
}

// Row zero holds the complete palette. RGB cells store up to 64 colors directly.
// OKLab uses finer cells with up to 31 slot numbers and three rows of coordinates.
fn nearest_cells(bytes: &[u8], pixels: &mut [u8], perceptual: bool) {
    pixels[..bytes.len()].copy_from_slice(bytes);
    let mut colors = [Candidate::default(); 256];
    let colors = &mut colors[..bytes.len() / 4];
    for (slot, (c, rgb)) in colors.iter_mut().zip(bytes.chunks_exact(4)).enumerate() {
        c.slot = slot as u8;
        c.at = if perceptual {
            let lab = oklab(rgb);
            // One byte of each component per RGBA8 row, most significant first.
            for (k, v) in lab.to_array().into_iter().enumerate() {
                let fixed = (v * 16_777_215.).round() as u32;
                for (row, byte) in fixed.to_be_bytes().into_iter().enumerate().skip(1) {
                    pixels[row * 1024 + slot * 4 + k] = byte;
                }
            }
            lab * 256.
        } else {
            Vec3::new(rgb[0].into(), rgb[1].into(), rgb[2].into())
        };
    }
    // Concentrate the OKLab grid on the chroma range reachable from sRGB.
    let (side, step, origin, trim) = if perceptual {
        (16, Vec3::new(16., 10., 10.), Vec3::new(0., 48., 32.), 0.)
    } else {
        (8, Vec3::splat(32.), Vec3::ZERO, 1.)
    };
    let half = side / 2;
    let mut local = [Candidate::default(); 256];
    for parent in 0..half * half * half {
        let start = IVec3::new(parent % half, parent / half % half, parent / (half * half)) * 2;
        let mut len = 0;
        for c in candidates(colors, origin + start.as_vec3() * step, step * 2. - trim) {
            local[len] = c;
            len += 1;
        }
        for child in 0..8 {
            let cell = start + IVec3::new(child & 1, (child >> 1) & 1, child >> 2);
            let index = cell.dot(IVec3::new(1, side, side * side)) as usize;
            let mut list = candidates(&local[..len], origin + cell.as_vec3() * step, step - trim);
            if perceptual {
                let row = &mut pixels[4 * 1024 + 32 * index..][..32];
                let mut count = 0;
                for c in list.by_ref().take(31) {
                    count += 1;
                    row[count] = c.slot;
                }
                row[0] = if list.next().is_none() {
                    count as u8
                } else {
                    0
                };
            } else {
                let row = &mut pixels[1024 + 256 * index..][..256];
                let mut count = 0;
                for c in list.by_ref().take(64) {
                    row[count * 4..][..3].copy_from_slice(&c.at.to_array().map(|v| v as u8));
                    count += 1;
                }
                row[3] = if list.next().is_none() {
                    count as u8
                } else {
                    0
                };
            }
        }
    }
}

impl Graphics {
    /// Selects the final window mapping. `None` restores direct rendering. Targets are
    /// unaffected. Record the window as usual each frame, even for a palette-only change.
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
            self.backend.create_pictures(
                binding,
                texture.desc,
                texture.desc.width,
                std::slice::from_ref(&texture.pixels),
            )?;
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
