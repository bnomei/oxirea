//! # B01 — Tap a button
//!
//! **Goal:** name a touchable area and react to it.
//!
//! ```
//! use oxirea::{prelude::*, testkit::Stage};
//!
//! #[derive(Copy, Clone, PartialEq)]
//! enum Zone { Coin, Exit }
//!
//! let mut coins = 0;
//! let (mut scene, mut touch) = (Scene::default(), Touch::default());
//! let mut game = |frame: &mut Frame<'_>| {
//!     touch.update(frame.input, frame.time);
//!     if touch.tapped(Zone::Coin) {
//!         coins += 1;
//!     }
//!     let leaves = touch.tapped(Zone::Exit);
//!     touch.consume();
//!
//!     scene.clear();
//!     scene.zone(Zone::Coin, Rect::new(10.0, 10.0, 80.0, 40.0));
//!     scene.zone(Zone::Exit, Rect::new(10.0, 60.0, 80.0, 40.0));
//!     let camera = frame.screen.camera();
//!     touch.draw(&mut frame.graphics.window(Color::BLACK), &scene, camera);
//!     if leaves { Flow::Exit } else { Flow::Wait }
//! };
//!
//! let mut stage = Stage::blind(100.0, 110.0);
//! stage.frame(0.0, &mut game);
//! stage.tap((50.0, 30.0));
//! assert_eq!(stage.frame(0.1, &mut game), Flow::Wait);
//! stage.tap((50.0, 80.0));
//! assert_eq!(stage.frame(0.1, &mut game), Flow::Exit);
//! assert_eq!(coins, 1);
//! ```
//!
//! [`Touch::draw`](crate::Touch::draw) remembers where the zones were shown. A finger is matched
//! to what the player saw when it went down, even if the page changes under it.
//!
//! **Next:** [`b02_drags`](super::b02_drags).
