//! # C03 — Cache a backdrop in a render target
//!
//! **Goal:** record a backdrop into an offscreen target and display its region as a sprite.
//!
//! Create a [`Target`](crate::Target) with a size in pixels. Record the hills into its canvas
//! before drawing the window scene that samples `Target::region`. The assertion checks that
//! the displayed target contains the hills rather than only its black clear color.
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
//! Record the target in every frame that displays it. The renderer repaints it only when
//! its recording, clear color or a sampled picture changes. This example draws one frame;
//! submitting the same target contents in later frames lets the renderer reuse the cached
//! result without an application-managed dirty flag. Target canvas coordinates are pixels,
//! unlike the window canvas coordinates, which are points.
//!
//! **Next:** [`c04_effects`](super::c04_effects).
