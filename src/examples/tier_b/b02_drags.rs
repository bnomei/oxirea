//! # B02 — Drag an item onto a slot
//!
//! **Goal:** move an item by drag deltas and identify the zone under its release position.
//!
//! Use `Scene::drag_zone` for the item and `Scene::zone` for the destination. A gesture's
//! `zone` identifies the contact's original zone; `over` identifies the topmost zone under
//! its current position. Recording the slot last makes it the drop destination on overlap.
//!
//! ```
//! use oxirea::{prelude::*, testkit::Stage};
//!
//! #[derive(Copy, Clone, Debug, PartialEq)]
//! enum Zone { Item, Slot(u8) }
//!
//! let mut item = vec2(20.0, 20.0);
//! let mut placed = None;
//! let (mut scene, mut touch) = (Scene::default(), Touch::default());
//! let mut game = |frame: &mut Frame<'_>| {
//!     touch.update(frame.input, frame.time);
//!     for gesture in touch.gestures() {
//!         match gesture.kind {
//!             GestureKind::Drag(by) => item += by,
//!             GestureKind::Drop => placed = gesture.over,
//!             _ => {}
//!         }
//!     }
//!     touch.consume();
//!     scene.clear();
//!     // The slot lies above the item here, so that a drop names the slot.
//!     scene.drag_zone(Zone::Item, Rect::centered(item, (30.0, 30.0)));
//!     scene.zone(Zone::Slot(3), Rect::new(100.0, 0.0, 40.0, 40.0));
//!     let camera = frame.screen.camera();
//!     touch.draw(&mut frame.graphics.window(Color::BLACK), &scene, camera);
//!     Flow::Wait
//! };
//!
//! let mut stage = Stage::blind(160.0, 40.0);
//! stage.frame(0.0, &mut game);
//! stage.finger(PointerPhase::Down, (22.0, 20.0));
//! stage.frame(0.1, &mut game);
//! stage.finger(PointerPhase::Move, (80.0, 20.0));
//! stage.finger(PointerPhase::Up, (122.0, 20.0));
//! stage.frame(0.1, &mut game);
//! assert_eq!(item, vec2(120.0, 20.0));
//! assert_eq!(placed, Some(Zone::Slot(3)));
//! ```
//!
//! A drag starts after movement exceeds eight window points. The first
//! [`Drag`](crate::GestureKind::Drag) includes movement from the press position; later deltas
//! continue from the last reported position. These deltas use window points, so convert them
//! before applying them to a world with a differently scaled camera. Here the screen camera
//! uses the same units as the item position. The assertions check its final position and slot.
//!
//! **Next:** [`b03_feel`](super::b03_feel).
