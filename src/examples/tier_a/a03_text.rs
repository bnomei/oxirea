//! # A03 — Measure and wrap text
//!
//! **Goal:** wrap a sentence to a width and center each line using its measured advance.
//!
//! This example loads the repository's bundled font; use your own font path in an application.
//! [`Font::wrap`](crate::Font::wrap) breaks at whitespace and preserves explicit line breaks.
//! A word wider than the requested width stays whole and can overflow. The assertions below
//! check this sentence, not a width guarantee for every possible input.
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
//! Text positions specify the left end of the baseline. Use `Font::line_height` to space
//! baselines and `Font::measure` to obtain the advance width, rather than the ink bounds.
//! This lesson records text but does not render it. When drawn, glyphs are rasterized for the
//! display scale; glyphs taller than the rasterization limit are scaled from cached bitmaps.
//!
//! **Next:** [`a04_cameras`](super::a04_cameras).
