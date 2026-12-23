//! # B03 — Show that a button feels the finger
//!
//! **Goal:** press, hover and hold effects without any state of your own.
//!
//! ```
//! use oxirea::{prelude::*, testkit::Stage};
//!
//! let mut erased = false;
//! let mut filled = Vec::new();
//! let (mut scene, mut touch) = (Scene::default(), Touch::default());
//! let mut game = |frame: &mut Frame<'_>| {
//!     touch.update(frame.input, frame.time);
//!     erased |= touch.gestures().iter().any(|gesture| gesture.kind == GestureKind::Hold);
//!     touch.consume();
//!
//!     let (button, feel) = (Rect::new(0.0, 0.0, 100.0, 40.0), touch.feel("erase"));
//!     filled.push(feel.hold);
//!     let pressed = Group {
//!         scale: 1.0 - 0.05 * feel.press,
//!         around: button.center(),
//!         ..Group::default()
//!     };
//!     scene.clear();
//!     scene.group(pressed, |scene| {
//!         scene.panel(button, 8.0, Color::hex(0x5B2B36));
//!         scene.panel(Rect { w: button.w * feel.hold, ..button }, 8.0, Color::hex(0xD5425F));
//!         scene.zone("erase", button);
//!     });
//!     let camera = frame.screen.camera();
//!     touch.draw(&mut frame.graphics.window(Color::BLACK), &scene, camera);
//!     if touch.moving() { Flow::Continue } else { Flow::Wait }
//! };
//!
//! let mut stage = Stage::blind(100.0, 40.0);
//! stage.frame(0.0, &mut game);
//! stage.finger(PointerPhase::Down, (50.0, 20.0));
//! for _ in 0..6 {
//!     assert_eq!(stage.frame(0.1, &mut game), Flow::Continue);
//! }
//! assert!(erased);
//! assert!(filled[3] > 0.0 && filled[3] < 1.0 && filled[6] == 1.0);
//! ```
//!
//! Zones follow their [`Group`](crate::Group), so what shrinks also shrinks for the finger.
//!
//! **Next:** [`b04_fixed_step`](super::b04_fixed_step).
