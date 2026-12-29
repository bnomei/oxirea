//! Monotron display shaders for pixel art: [`CRT`], [`LCD`] and [`PRINT`].
//!
//! These constants contain source code for both Metal and OpenGL ES. Load only the
//! effects you need with [`Graphics::load_effect`](crate::Graphics::load_effect) at
//! startup. Keep the returned [`Effect`](crate::Effect) with that graphics context.
//!
//! # Choose a grid
//!
//! Pass `[width, height, 0., 0.]` in game pixels. For a 160 × 144 game shown at
//! 800 × 720, each LCD cell covers 5 × 5 physical pixels. The grid controls the
//! pattern, not the render resolution. The last two values are unused.
//! If either dimension is nonpositive, both default to the input picture's size.
//!
//! # Choose what to filter
//!
//! Use [`Camera::with_effect`](crate::Camera::with_effect) to span a tile map.
//! Consecutive draws with the same camera share one layer the size of the visible
//! viewport in physical pixels. Draw the HUD afterward with the original camera.
//! Effects change the image only; pointer coordinates and hit zones stay put.
//!
//! ```
//! use oxirea::{monotron, prelude::*};
//! # fn setup(graphics: &mut Graphics, camera: Camera) -> Result<Camera, GraphicsError> {
//! let lcd = graphics.load_effect("lcd", monotron::LCD)?;
//! let handheld = camera.with_effect(lcd, [160., 144., 0., 0.]);
//! # Ok(handheld) }
//! ```
//!
//! For one picture, [`Sprite::with_effect`](crate::Sprite::with_effect) needs no
//! extra camera layer. Its input size is the source region in texels, even when
//! the sprite is stretched. Each sprite starts its own pattern.
//!
//! ```
//! # use oxirea::{monotron, prelude::*};
//! # fn poster(graphics: &mut Graphics, region: Region) -> Result<Sprite, GraphicsError> {
//! let print = graphics.load_effect("print", monotron::PRINT)?;
//! let poster = Sprite::new(region).with_effect(print, [0.; 4]);
//! # Ok(poster) }
//! ```

/// Curved glass with horizontal color bleed. Scanlines and the RGB mask fade
/// in between 1.5 and 4 input pixels per game row.
pub const CRT: &str = include_str!("crt.glsl");

/// Four dithered shades of green under uneven light. Cell gaps fade in between 2
/// and 5 input pixels per game row. To limit the output to four colors instead,
/// use a four-color [`ScreenPalette::Nearest`](crate::ScreenPalette::Nearest).
pub const LCD: &str = include_str!("lcd.glsl");

/// Four angled halftone screens with slightly offset inks on warm paper.
/// Transparent areas stay transparent; draw a background for a solid page.
pub const PRINT: &str = include_str!("print.glsl");
