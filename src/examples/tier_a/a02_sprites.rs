//! # A02 — Pack pictures and draw sprites
//!
//! **Goal:** create a two-cell image, upload an atlas and draw the green cell as a sprite.
//!
//! Add the image to an [`AtlasBuilder`](crate::AtlasBuilder), then upload it with
//! [`Graphics::load`](crate::Graphics::load). Select cell index 1 and enlarge it with nearest
//! filtering. The pixel assertion checks that the sprite uses the green cell.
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
//! A [`Region`](crate::Region) identifies part of an atlas and is a copyable value you can keep
//! on an entity. Consecutive sprites, shapes and text can share a draw call when they use the
//! same clip and need at most one atlas and one palette. Changing effects can split the batch.
//!
//! **Next:** [`a03_text`](super::a03_text).
