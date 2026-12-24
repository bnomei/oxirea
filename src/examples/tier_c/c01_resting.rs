//! # C01 — Schedule frames and skip unchanged rendering
//!
//! **Goal:** request periodic updates without repainting an unchanged scene.
//!
//! Return `Flow::WaitFor` to ask the windowed host to wait for input or a timeout. This clock
//! requests a one-second timeout, but its scene changes only with the minute count.
//! The stage advances time explicitly; it does not wait for the returned timeout.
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
//! [`Flow::Wait`](crate::Flow::Wait) waits for input, a window change or a
//! [`Waker`](crate::Waker). A worker thread can use a waker to request a frame, then pass its
//! result through an application-owned channel. Waiting avoids running the frame closure
//! continuously. Independently, the renderer skips unchanged output, as the `painted`
//! assertions demonstrate; the closure still runs when a frame is requested.
//!
//! **Next:** [`c02_order`](super::c02_order).
