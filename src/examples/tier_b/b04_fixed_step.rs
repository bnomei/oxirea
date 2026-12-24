//! # B04 — Handle input in a fixed simulation step
//!
//! **Goal:** retain input between rendered frames until a 30 Hz simulation step handles it.
//!
//! Update `Touch` every frame, but call `Touch::consume` inside the simulation loop after
//! reading input. Pending gestures and key presses remain available when no step runs.
//! Consuming them after the first step prevents a second catch-up step from reusing them.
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
//! The test queues one tap and advances at 120 frames per second. Its assertion checks that
//! the tap causes one jump across multiple simulation steps. `Touch::tapped` is a boolean
//! query, so this pattern does not count multiple taps accumulated before the same step.
//! Read `Touch::gestures` if each individual gesture matters. The same consume boundary can
//! feed an ECS schedule or another application-owned simulation.
//!
//! **Next:** [`c01_resting`](crate::examples::tier_c::c01_resting).
