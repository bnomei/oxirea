//! Windows, input and frame pacing of each system.
//!
//! Each system owns its event loop and hands events and frames to a
//! [`Runner`](crate::host::Runner). Nothing outside this module knows which one is running.

#[cfg(any(target_os = "macos", target_os = "ios"))]
mod apple;
#[cfg(target_os = "ios")]
mod ios;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;

#[cfg(target_os = "ios")]
pub(crate) use ios::run;
#[cfg(target_os = "linux")]
pub(crate) use linux::run;
#[cfg(target_os = "macos")]
pub(crate) use macos::run;

#[cfg(all(feature = "testkit", any(target_os = "macos", target_os = "ios")))]
pub(crate) use crate::gpu::metal::offscreen;
#[cfg(all(feature = "testkit", target_os = "linux"))]
pub(crate) use linux::offscreen;

#[cfg(any(target_os = "linux", target_os = "macos"))]
use crate::{Event, MouseButton, Pointer, PointerId, PointerPhase};
#[cfg(any(target_os = "linux", target_os = "macos"))]
use glam::Vec2;

/// Turns a mouse's buttons and movements into pointer events.
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[derive(Default)]
struct Mouse {
    pressed: Vec<MouseButton>,
    at: Vec2,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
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
