//! # A01 — Draw your first frame
//!
//! **Goal:** record a scene and show it on the window.
//!
//! ```
//! use oxirea::{prelude::*, testkit::Stage};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let mut scene = Scene::new();
//! let mut game = |frame: &mut Frame<'_>| {
//!     scene.clear();
//!     scene.panel(Rect::new(8.0, 8.0, 48.0, 48.0), 0.0, Color::hex(0x3D6FD9));
//!     scene.shape((32.0, 32.0), Shape::circle(12.0, Color::WHITE));
//!     let camera = frame.screen.camera();
//!     frame.graphics.window(Color::BLACK).draw(&scene, camera);
//!     Flow::Wait
//! };
//!
//! let mut stage = Stage::new(64.0, 64.0)?;
//! stage.frame(1.0 / 60.0, &mut game);
//! let picture = stage.picture()?;
//! assert_eq!(picture.pixel(2, 2), Some(Color::BLACK));
//! assert_eq!(picture.pixel(12, 12), Some(Color::hex(0x3D6FD9)));
//! assert_eq!(picture.pixel(32, 32), Some(Color::WHITE));
//! # Ok(())
//! # }
//! ```
//!
//! A [`Scene`](crate::Scene) is plain data. It needs no window and no GPU, so any part of a
//! game can record into one. Later items lie above earlier ones.
//!
//! **Next:** [`a02_sprites`](super::a02_sprites).
