//! Windows, input and frame pacing of each system.
//!
//! Each event loop supplies input and window geometry in points to the
//! [`Runner`](crate::host::Runner). After the callback it applies host requests and
//! follows [`Next`](crate::host::Next) even when no repaint was needed.

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple;
#[cfg(target_os = "ios")]
mod ios;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
mod web;

#[cfg(target_os = "ios")]
pub(crate) use ios::run;
#[cfg(target_os = "linux")]
pub(crate) use linux::run;
#[cfg(target_os = "macos")]
pub(crate) use macos::run;
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub(crate) use web::run;

#[cfg(all(feature = "testkit", any(target_os = "macos", target_os = "ios")))]
pub(crate) use crate::gpu::metal::offscreen;
#[cfg(all(feature = "testkit", target_os = "linux"))]
pub(crate) use linux::offscreen;
#[cfg(all(feature = "testkit", target_arch = "wasm32", target_os = "unknown"))]
pub(crate) use web::offscreen;

#[cfg(not(target_os = "ios"))]
use crate::{Event, MouseButton, Pointer, PointerId, PointerPhase};
#[cfg(not(target_os = "ios"))]
use glam::Vec2;

/// Tracks one contact per pressed button. Motion updates every active contact;
/// without a press, hover and leave use the left button's pointer ID.
#[cfg(not(target_os = "ios"))]
#[derive(Default)]
struct Mouse {
    pressed: Vec<MouseButton>,
    at: Vec2,
}

#[cfg(not(target_os = "ios"))]
impl Mouse {
    fn event(&self, button: MouseButton, phase: PointerPhase) -> Event {
        Event::Pointer(Pointer {
            id: PointerId::Mouse(button),
            phase,
            position: self.at,
        })
    }

    fn button(&mut self, button: MouseButton, down: bool, at: Vec2, events: &mut Vec<Event>) {
        self.at = at;
        let known = self.pressed.iter().position(|&pressed| pressed == button);
        match (down, known) {
            (true, None) => {
                self.pressed.push(button);
                events.push(self.event(button, PointerPhase::Down));
            }
            (false, Some(index)) => {
                self.pressed.remove(index);
                events.push(self.event(button, PointerPhase::Up));
            }
            _ => {}
        }
    }

    fn moved(&mut self, at: Vec2, events: &mut Vec<Event>) {
        self.at = at;
        if self.pressed.is_empty() {
            events.push(self.event(MouseButton::Left, PointerPhase::Hover));
        }
        for &button in &self.pressed {
            events.push(self.event(button, PointerPhase::Move));
        }
    }

    /// The mouse left the window. A pressed button keeps following it outside.
    fn left(&mut self, events: &mut Vec<Event>) {
        if self.pressed.is_empty() {
            events.push(self.event(MouseButton::Left, PointerPhase::Leave));
        }
    }

    /// The window lost the mouse. [`Input`](crate::Input) cancels its contacts by itself.
    fn release(&mut self) {
        self.pressed.clear();
    }
}
