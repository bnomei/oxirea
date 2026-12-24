//! # B03 — Show press and hold feedback
//!
//! **Goal:** derive a button's scale and hold indicator from tracked contact state.
//!
//! [`Touch::feel`](crate::Touch::feel) provides hover, press and hold values. Use `press` to
//! scale the button and `hold` to fill its indicator. React to the `Hold` gesture separately:
//! the feedback value describes appearance, while the gesture triggers the action.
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
//! Zones inherit their [`Group`](crate::Group) transform, so the hit area shrinks with the
//! button. `Touch::consume` clears handled gestures but retains active contacts and their
//! feedback. Keep requesting frames while `Touch::moving` is true so a stationary contact
//! can reach the hold threshold. The assertions check hold progress and the resulting action.
//!
//! **Next:** [`b04_fixed_step`](super::b04_fixed_step).
