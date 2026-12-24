//! # C02 — Sort by depth in any recording order
//!
//! **Goal:** draw objects with larger vertical positions in front, regardless of recording order.
//!
//! Wrap each object in `Group::ordered` and use its vertical position as the integer order.
//! Higher orders draw later. Reserve a higher order for overlays; here `i32::MAX` places a
//! white marker above both objects. The pixel assertions check the overlap and overlay.
//!
//! ```
//! use oxirea::{prelude::*, testkit::Stage};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let (near, far) = (Color::rgb(255, 0, 0), Color::rgb(0, 0, 255));
//! let mut scene = Scene::new();
//! // Recorded front to back, the wrong way round for painting.
//! for (at, color) in [(vec2(16.0, 20.0), near), (vec2(16.0, 12.0), far)] {
//!     scene.group(Group::ordered(at.y as i32), |scene| {
//!         scene.shape(at, Shape::rect((16.0, 16.0), color));
//!     });
//! }
//! // Whatever comes after the groups lies above or below them by the same rule.
//! scene.group(Group::ordered(i32::MAX), |scene| {
//!     scene.shape((16.0, 16.0), Shape::rect((2.0, 2.0), Color::WHITE));
//! });
//!
//! let mut stage = Stage::new(32.0, 32.0)?;
//! stage.frame(0.0, &mut |frame| {
//!     let camera = frame.screen.camera();
//!     frame.graphics.window(Color::BLACK).draw(&scene, camera);
//!     Flow::Wait
//! });
//! let picture = stage.picture()?;
//! assert_eq!(picture.pixel(10, 16), Some(near));
//! assert_eq!(picture.pixel(10, 6), Some(far));
//! assert_eq!(picture.pixel(16, 16), Some(Color::WHITE));
//! # Ok(())
//! # }
//! ```
//!
//! Explicit order is useful when an ECS query visits entities in an unspecified order.
//! Equal orders preserve recording order. After sorting, consecutive compatible items can
//! still share a draw call when their atlas, clip and drawing pipeline allow it.
//!
//! **Next:** [`c03_targets`](super::c03_targets).
