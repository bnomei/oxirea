//! # A04 — Look at a world through cameras
//!
//! **Goal:** draw a world and a heads-up display with separate cameras.
//!
//! Fit the world rectangle into the screen, then draw the display with the screen camera in
//! window points. Draw the display second so it overlays the world. The assertions check a
//! coordinate conversion and the pixels from both scenes.
//!
//! ```
//! use oxirea::{prelude::*, testkit::Stage};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let (mut world, mut display) = (Scene::new(), Scene::new());
//! world.panel(Rect::new(1000.0, 500.0, 10.0, 10.0), 0.0, Color::rgb(0, 255, 0));
//! display.panel(Rect::new(0.0, 0.0, 100.0, 8.0), 0.0, Color::WHITE);
//!
//! let mut stage = Stage::new(100.0, 50.0)?;
//! stage.frame(0.0, &mut |frame| {
//!     let camera = Camera::fit(Rect::new(990.0, 500.0, 40.0, 20.0), frame.screen.bounds());
//!     assert_eq!(camera.to_world((25.0, 0.0)), vec2(1000.0, 500.0));
//!     let points = frame.screen.camera();
//!     let mut window = frame.graphics.window(Color::BLACK);
//!     window.draw(&world, camera);
//!     window.draw(&display, points);
//!     Flow::Wait
//! });
//! let picture = stage.picture()?;
//! assert_eq!(picture.pixel(30, 20), Some(Color::rgb(0, 255, 0)));
//! assert_eq!(picture.pixel(30, 4), Some(Color::WHITE));
//! # Ok(())
//! # }
//! ```
//!
//! A [`Camera`](crate::Camera) maps a world rectangle into a canvas viewport.
//! `Camera::fit` preserves the aspect ratio and centers the result in the available area.
//! `Camera::to_world` converts pointer positions back to world coordinates. For a split-screen
//! view, give each camera a separate viewport.
//!
//! **Next:** [`b01_taps`](crate::examples::tier_b::b01_taps).
