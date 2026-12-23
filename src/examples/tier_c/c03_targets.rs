//! # C03 — Paint a backdrop once
//!
//! **Goal:** keep an expensive picture in a target and show it as a sprite.
//!
//! ```
//! use oxirea::{prelude::*, testkit::Stage};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let mut stage = Stage::new(64.0, 64.0)?;
//! let backdrop = stage.graphics().create_target(64, 64, Filter::Linear)?;
//!
//! let mut hills = Scene::new();
//! for hill in 0..200u8 {
//!     let at = vec2(f32::from(hill % 20) * 3.0, f32::from(hill));
//!     hills.shape(at, Shape::circle(9.0, Color::rgb(20, 60 + hill / 2, 40)));
//! }
//! let mut scene = Scene::new();
//! stage.frame(0.0, &mut |frame| {
//!     let camera = frame.screen.camera();
//!     frame.graphics.target(backdrop, Color::BLACK).draw(&hills, camera);
//!     scene.clear();
//!     scene.sprite((32.0, 32.0), Sprite::new(backdrop.region()));
//!     frame.graphics.window(Color::BLACK).draw(&scene, camera);
//!     Flow::Continue
//! });
//! assert_ne!(stage.picture()?.pixel(32, 32), Some(Color::BLACK));
//! # Ok(())
//! # }
//! ```
//!
//! Draw the target in every frame that shows it. The GPU paints it again only when the
//! recording changed, so there is no flag to forget.
//!
//! **Next:** [`c04_effects`](super::c04_effects).
