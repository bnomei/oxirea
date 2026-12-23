//! # C01 — Let the game rest
//!
//! **Goal:** use no power while nothing changes.
//!
//! ```
//! use oxirea::{prelude::*, testkit::Stage};
//! use std::time::Duration;
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let mut minutes = 0;
//! let mut scene = Scene::new();
//! let mut clock = |frame: &mut Frame<'_>| {
//!     minutes = (frame.time.elapsed / 60.0) as u32;
//!     scene.clear();
//!     scene.panel(Rect::new(0.0, 0.0, 4.0 + minutes as f32, 8.0), 0.0, Color::WHITE);
//!     let camera = frame.screen.camera();
//!     frame.graphics.window(Color::BLACK).draw(&scene, camera);
//!     Flow::WaitFor(Duration::from_secs(1))
//! };
//!
//! let mut stage = Stage::new(16.0, 8.0)?;
//! stage.frame(0.0, &mut clock);
//! assert!(stage.painted());
//! stage.frame(1.0, &mut clock);
//! assert!(!stage.painted(), "the same picture is not painted twice");
//! stage.frame(60.0, &mut clock);
//! assert!(stage.painted());
//! # Ok(())
//! # }
//! ```
//!
//! [`Flow::Wait`](crate::Flow::Wait) rests until there is input. A
//! [`Waker`](crate::Waker) ends the rest from another thread, for example when the network has
//! news. Even a game that keeps running only pays for frames that look different.
//!
//! **Next:** [`c02_order`](super::c02_order).
