//! # A01 — Draw your first frame
//!
//! **Goal:** record a panel and a circle, then verify the rendered pixels without a window.
//!
//! Create a [`Scene`](crate::Scene), record its contents in a frame closure and draw it with
//! the screen camera. [`Stage::new`](crate::testkit::Stage::new) provides an offscreen graphics
//! backend; it returns an error if no usable backend is available.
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
//! Recording a scene needs neither a window nor a GPU. Drawing it uses the graphics backend.
//! With the default draw order, later items appear above earlier ones, so the white circle
//! covers the blue panel. The pixel assertions check the background and both shapes.
//! `Flow::Wait` asks the windowed host to wait instead of requesting continuous frames.
//!
//! **Next:** [`a02_sprites`](super::a02_sprites).
