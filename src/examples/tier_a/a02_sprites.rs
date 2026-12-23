//! # A02 — Pack pictures and draw sprites
//!
//! **Goal:** paint a sheet at startup, load it, and draw one of its cells.
//!
//! ```
//! use oxirea::{prelude::*, testkit::Stage};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let mut stage = Stage::new(64.0, 64.0)?;
//!
//! // Two cells of 8 by 8 pixels: a red one and a green one. `Image::from_png` works as well.
//! let sheet = Image::painted(16, 8, |at| {
//!     if at.x < 8.0 { Color::rgb(255, 0, 0) } else { Color::rgb(0, 255, 0) }
//! })?;
//! let mut atlas = AtlasBuilder::new(Filter::Nearest);
//! let sheet = atlas.add(&sheet)?;
//! stage.graphics().load(atlas)?;
//!
//! let mut scene = Scene::new();
//! scene.sprite((32.0, 32.0), Sprite::new(sheet.cell(8, 8, 1)).with_size((32.0, 32.0)));
//! stage.frame(0.0, &mut |frame| {
//!     let camera = frame.screen.camera();
//!     frame.graphics.window(Color::BLACK).draw(&scene, camera);
//!     Flow::Wait
//! });
//! assert_eq!(stage.picture()?.pixel(20, 20), Some(Color::rgb(0, 255, 0)));
//! # Ok(())
//! # }
//! ```
//!
//! A [`Region`](crate::Region) is a small copyable value to keep on an entity. Sprites from one
//! atlas, shapes and text share a draw call as long as they follow each other.
//!
//! **Next:** [`a03_text`](super::a03_text).
