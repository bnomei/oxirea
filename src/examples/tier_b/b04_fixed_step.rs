//! # B04 — Feed a game that has its own clock
//!
//! **Goal:** run rules thirty times a second and never lose a tap in between.
//!
//! ```
//! use oxirea::{prelude::*, testkit::Stage};
//!
//! const STEP: f32 = 1.0 / 30.0;
//! let (mut waiting, mut jumps) = (0.0, 0);
//! let (mut scene, mut touch) = (Scene::default(), Touch::default());
//! let mut game = |frame: &mut Frame<'_>| {
//!     touch.update(frame.input, frame.time);
//!     waiting += frame.time.delta;
//!     while waiting >= STEP {
//!         waiting -= STEP;
//!         jumps += u32::from(touch.tapped("jump") || touch.pressed(Key::Space));
//!         touch.consume(); // Inside the step: until one runs, the tap waits.
//!     }
//!     scene.clear();
//!     scene.zone("jump", Rect::new(0.0, 0.0, 50.0, 50.0));
//!     let camera = frame.screen.camera();
//!     touch.draw(&mut frame.graphics.window(Color::BLACK), &scene, camera);
//!     Flow::Continue
//! };
//!
//! let mut stage = Stage::blind(50.0, 50.0);
//! stage.frame(0.0, &mut game);
//! stage.tap((25.0, 25.0));
//! for _ in 0..8 {
//!     stage.frame(1.0 / 120.0, &mut game); // Four frames for every step.
//! }
//! assert_eq!(jumps, 1);
//! ```
//!
//! The same place feeds an ECS schedule or a signal graph: read [`Touch`](crate::Touch) where
//! the step begins, and consume it there.
//!
//! **Next:** [`c01_resting`](crate::examples::tier_c::c01_resting).
