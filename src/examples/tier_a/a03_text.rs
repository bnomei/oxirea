//! # A03 — Measure and wrap text
//!
//! **Goal:** break a sentence into lines and center each of them.
//!
//! ```
//! use oxirea::prelude::*;
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let font = Font::from_bytes(include_bytes!(concat!(
//!     env!("CARGO_MANIFEST_DIR"),
//!     "/assets/Cantarell-Regular.ttf"
//! )))?;
//! let words = "The well is dry. Come back after the rain.";
//! let (size, width) = (16.0, 160.0);
//!
//! let mut scene = Scene::new();
//! let mut y = 20.0;
//! for line in font.wrap(words, size, width) {
//!     let measured = font.measure(line, size).width;
//!     assert!(measured <= width);
//!     scene.text(&font, line, ((width - measured) / 2.0, y), size, Color::WHITE);
//!     y += font.line_height(size);
//! }
//! assert!(y > 20.0 + font.line_height(size), "more than one line");
//! # Ok(())
//! # }
//! ```
//!
//! Positions name the left end of the baseline. Letters are rasterized for the pixels they
//! cover, so text stays sharp at every scale of the screen and the camera.
//!
//! **Next:** [`a04_cameras`](super::a04_cameras).
