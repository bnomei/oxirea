//! Ordered input events and the state derived from them once per frame.
//!
//! Every backend reports the same [`Event`] vocabulary in arrival order. [`Input`] preserves
//! that order and derives key and pointer state. Losing focus or suspending the app releases
//! held keys and cancels active contacts.

use glam::Vec2;
use std::collections::HashSet;

/// A platform event received since the previous frame.
///
/// Positions are window points with the origin at the top left, the same units the
/// window canvas draws in.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A physical key changed.
    Key {
        /// Key position, named after a US layout. Use [`Event::Text`] for typing.
        key: Key,
        /// Whether the key went down or up.
        pressed: bool,
        /// Whether the system repeated a held key.
        repeat: bool,
        /// Modifiers held when the event arrived.
        modifiers: Modifiers,
    },
    /// Committed text from the keyboard layout or input method. Never a control character.
    Text(String),
    /// A mouse button, a hovering mouse or a finger.
    Pointer(Pointer),
    /// Wheel or trackpad movement in points. Positive `y` scrolls content down.
    Scroll {
        /// Pointer position during the scroll.
        position: Vec2,
        /// Distance scrolled.
        delta: Vec2,
    },
    /// Answers [`Host::request_paste`](crate::Host::request_paste). `None` if text was
    /// unavailable, the transfer was unsupported or the user declined.
    Pasted(Option<String>),
    /// The window gained or lost keyboard focus.
    Focused(bool),
    /// The app is about to stop receiving frames. Save now; on iOS the process may never
    /// run again. A frame that ends suspended is not shown.
    Suspended,
    /// Frames start again after [`Event::Suspended`].
    Resumed,
    /// The user asked to close the window or quit. The app exits after this frame unless it
    /// calls [`Host::keep_open`](crate::Host::keep_open).
    CloseRequested,
}

/// One pointer event.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Pointer {
    /// Contact or mouse button associated with this event.
    pub id: PointerId,
    /// Contact or hover transition.
    pub phase: PointerPhase,
    /// Position in window points.
    pub position: Vec2,
}

/// Identifies a pointer from [`PointerPhase::Down`] until it is released or cancelled.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub enum PointerId {
    /// The mouse with the button that drives this contact.
    Mouse(MouseButton),
    /// One finger. The number may be reused after the finger lifts.
    Touch(u64),
}

/// A mouse button.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub enum MouseButton {
    /// Primary button. A mouse that hovers with nothing pressed also reports as `Left`.
    Left,
    /// Secondary button.
    Right,
    /// Wheel button.
    Middle,
}

/// A pointer contact or hover transition.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
pub enum PointerPhase {
    /// The mouse moved with no button pressed. Fingers never hover.
    Hover,
    /// Contact began.
    Down,
    /// The contact moved.
    Move,
    /// Contact ended normally.
    Up,
    /// The system cancelled the contact. Undo its effect instead of completing it.
    Cancel,
    /// The mouse left the window with no button pressed, ending hover tracking.
    Leave,
}

/// Modifier keys held during an event.
#[derive(Copy, Clone, Debug, Default, Eq, PartialEq, Hash)]
pub struct Modifiers {
    /// Either Shift key.
    pub shift: bool,
    /// Either Control key.
    pub control: bool,
    /// Either Alt or Option key.
    pub alt: bool,
    /// Command on Apple platforms, Super on Linux.
    pub logo: bool,
}

impl Modifiers {
    /// Whether the platform's shortcut modifier is held: Command on Apple platforms,
    /// Control elsewhere. Control with Alt does not count because some layouts type with it.
    pub fn shortcut(self) -> bool {
        let apple = cfg!(any(target_os = "macos", target_os = "ios"));
        apple && self.logo || !apple && self.control && !self.alt
    }
}

macro_rules! keys {
    ($($(#[$meta:meta])* $name:ident),+ $(,)?) => {
        /// A physical key, named after its position on a US keyboard.
        #[non_exhaustive]
        #[derive(Copy, Clone, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
        #[allow(missing_docs)]
        pub enum Key { $($(#[$meta])* $name),+ }

        #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
        impl Key {
            pub(crate) fn named(name: &str) -> Option<Self> {
                match name {
                    $(stringify!($name) => Some(Self::$name),)+
                    _ => None,
                }
            }
        }
    };
}

keys! {
    A, B, C, D, E, F, G, H, I, J, K, L, M, N, O, P, Q, R, S, T, U, V, W, X, Y, Z,
    Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
    F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12,
    Up, Down, Left, Right, Home, End, PageUp, PageDown, Insert, Delete,
    Escape, Enter, Tab, Space, Backspace, CapsLock,
    LeftShift, RightShift, LeftControl, RightControl, LeftAlt, RightAlt, LeftLogo, RightLogo,
    Backquote, Minus, Equal, LeftBracket, RightBracket, Backslash, Semicolon, Quote,
    Comma, Period, Slash,
    Pad0, Pad1, Pad2, Pad3, Pad4, Pad5, Pad6, Pad7, Pad8, Pad9,
    PadDecimal, PadDivide, PadMultiply, PadSubtract, PadAdd, PadEnter, PadEqual,
}

/// This frame's events and the resulting key and pointer state.
///
/// Events, key transitions, text and scroll reset each frame. Held keys, active contacts
/// and the last mouse position carry over. For a fixed step, [`Touch`](crate::Touch)
/// retains gestures and key presses until a step consumes them.
#[derive(Debug, Default)]
pub struct Input {
    events: Vec<Event>,
    held: HashSet<Key>,
    pressed: HashSet<Key>,
    released: HashSet<Key>,
    contacts: Vec<Pointer>,
    hover: Option<Vec2>,
    scroll: Vec2,
    text: String,
    close_requested: bool,
}

impl Input {
    /// Every event since the previous frame, oldest first.
    ///
    /// Immediately after `Focused(false)` or [`Event::Suspended`], the list includes
    /// releases for held keys in [`Key`] order with no modifiers, then cancellations for
    /// active contacts in press order. Later events in the same frame still follow.
    pub fn events(&self) -> &[Event] {
        &self.events
    }

    /// Whether `key` is held at the end of this frame's events.
    pub fn held(&self, key: Key) -> bool {
        self.held.contains(&key)
    }

    /// Whether `key` went down this frame. System repeats do not count. A press and release
    /// within one frame still reports here.
    pub fn pressed(&self, key: Key) -> bool {
        self.pressed.contains(&key)
    }

    /// Whether `key` went up this frame.
    pub fn released(&self, key: Key) -> bool {
        self.released.contains(&key)
    }

    /// This frame's [`Event::Text`] strings joined in order. Clipboard replies remain
    /// separate [`Event::Pasted`] events.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Total scroll distance this frame, in points.
    pub fn scroll(&self) -> Vec2 {
        self.scroll
    }

    /// Pointers still in contact, oldest first, at their latest positions.
    pub fn contacts(&self) -> &[Pointer] {
        &self.contacts
    }

    /// Pointer events this frame, in order.
    pub fn pointers(&self) -> impl Iterator<Item = &Pointer> {
        self.events.iter().filter_map(|event| match event {
            Event::Pointer(pointer) => Some(pointer),
            _ => None,
        })
    }

    /// The latest mouse position, which can be outside the window during a drag.
    /// Returns `None` before the first mouse event or after [`PointerPhase::Leave`].
    /// Finger events do not change it.
    pub fn mouse(&self) -> Option<Vec2> {
        self.hover
    }

    /// Whether the user asked to close the window or quit this frame.
    pub fn close_requested(&self) -> bool {
        self.close_requested
    }

    /// Replaces the frame's events and updates the derived state. `events` comes back empty
    /// with its capacity intact.
    pub(crate) fn advance(&mut self, events: &mut Vec<Event>) {
        self.events.clear();
        self.pressed.clear();
        self.released.clear();
        self.scroll = Vec2::ZERO;
        self.text.clear();
        self.close_requested = false;
        for event in events.drain(..) {
            let interrupts = matches!(event, Event::Focused(false) | Event::Suspended);
            self.apply(&event);
            self.events.push(event);
            if interrupts {
                self.release_all();
            }
        }
    }

    fn apply(&mut self, event: &Event) {
        match event {
            Event::Key {
                key,
                pressed,
                repeat,
                ..
            } => match (pressed, repeat) {
                (true, false) => {
                    if self.held.insert(*key) {
                        self.pressed.insert(*key);
                    }
                }
                (true, true) => {}
                (false, _) => {
                    if self.held.remove(key) {
                        self.released.insert(*key);
                    }
                }
            },
            Event::Text(text) => self.text.push_str(text),
            Event::Pointer(pointer) => self.point(*pointer),
            Event::Scroll { delta, .. } => self.scroll += *delta,
            Event::CloseRequested => self.close_requested = true,
            Event::Pasted(_) | Event::Focused(_) | Event::Suspended | Event::Resumed => {}
        }
    }

    fn point(&mut self, pointer: Pointer) {
        if matches!(pointer.id, PointerId::Mouse(_)) {
            self.hover = (pointer.phase != PointerPhase::Leave).then_some(pointer.position);
        }
        let contact = self.contacts.iter().position(|c| c.id == pointer.id);
        match (pointer.phase, contact) {
            (PointerPhase::Hover | PointerPhase::Leave, _) => {}
            (PointerPhase::Down, None) => self.contacts.push(pointer),
            (PointerPhase::Down | PointerPhase::Move, Some(index)) => {
                self.contacts[index] = pointer;
            }
            (PointerPhase::Up | PointerPhase::Cancel, Some(index)) => {
                self.contacts.remove(index);
            }
            (PointerPhase::Move | PointerPhase::Up | PointerPhase::Cancel, None) => {}
        }
    }

    fn release_all(&mut self) {
        // Sorted so replaying the same events yields the same releases.
        let mut held: Vec<_> = self.held.drain().collect();
        held.sort_unstable();
        for key in held {
            self.released.insert(key);
            self.events.push(Event::Key {
                key,
                pressed: false,
                repeat: false,
                modifiers: Modifiers::default(),
            });
        }
        for contact in self.contacts.drain(..) {
            self.events.push(Event::Pointer(Pointer {
                phase: PointerPhase::Cancel,
                ..contact
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: Key, pressed: bool, repeat: bool) -> Event {
        Event::Key {
            key,
            pressed,
            repeat,
            modifiers: Modifiers::default(),
        }
    }

    fn touch(id: u64, phase: PointerPhase, x: f32) -> Event {
        Event::Pointer(Pointer {
            id: PointerId::Touch(id),
            phase,
            position: Vec2::new(x, 0.0),
        })
    }

    #[test]
    fn a_tap_within_one_frame_reports_both_edges() {
        let mut input = Input::default();
        input.advance(&mut vec![
            key(Key::Space, true, false),
            key(Key::Space, false, false),
        ]);
        assert!(input.pressed(Key::Space) && input.released(Key::Space));
        assert!(!input.held(Key::Space));
        input.advance(&mut vec![]);
        assert!(!input.pressed(Key::Space) && !input.released(Key::Space));
    }

    #[test]
    fn repeats_do_not_press_again() {
        let mut input = Input::default();
        input.advance(&mut vec![key(Key::Left, true, false)]);
        input.advance(&mut vec![key(Key::Left, true, true)]);
        assert!(input.held(Key::Left) && !input.pressed(Key::Left));
        // A second keyboard holds the same key: neither its press nor its late release counts.
        input.advance(&mut vec![key(Key::Left, true, false)]);
        assert!(input.held(Key::Left) && !input.pressed(Key::Left));
        input.advance(&mut vec![key(Key::Left, false, false)]);
        input.advance(&mut vec![key(Key::Left, false, false)]);
        assert!(!input.held(Key::Left) && !input.released(Key::Left));
    }

    #[test]
    fn text_scrolling_and_pointers_add_up_within_a_frame_only() {
        let scroll = |x, y| Event::Scroll {
            position: Vec2::ZERO,
            delta: Vec2::new(x, y),
        };
        let mut input = Input::default();
        input.advance(&mut vec![
            Event::Text("n".into()),
            scroll(1.0, 20.0),
            touch(1, PointerPhase::Down, 3.0),
            Event::Text("ö".into()),
            scroll(2.0, -5.0),
            touch(1, PointerPhase::Up, 4.0),
        ]);
        assert_eq!(input.text(), "nö");
        assert_eq!(input.scroll(), Vec2::new(3.0, 15.0));
        let phases = input.pointers().map(|pointer| pointer.phase);
        assert!(phases.eq([PointerPhase::Down, PointerPhase::Up]));
        input.advance(&mut vec![]);
        assert_eq!((input.text(), input.scroll()), ("", Vec2::ZERO));
        assert_eq!(input.pointers().count(), 0);
    }

    #[test]
    fn shortcuts_use_the_modifier_of_the_platform() {
        let none = Modifiers::default();
        let (control, logo) = (
            Modifiers {
                control: true,
                ..none
            },
            Modifiers { logo: true, ..none },
        );
        let apple = cfg!(any(target_os = "macos", target_os = "ios"));
        assert_eq!((control.shortcut(), logo.shortcut()), (!apple, apple));
        // Control and Alt together type letters on many layouts.
        let typing = Modifiers {
            alt: true,
            ..control
        };
        assert!(!typing.shortcut() && !none.shortcut());
    }

    #[test]
    fn losing_focus_releases_keys_and_cancels_contacts_in_order() {
        let mut input = Input::default();
        input.advance(&mut vec![
            key(Key::W, true, false),
            key(Key::A, true, false),
            touch(4, PointerPhase::Down, 1.0),
            touch(4, PointerPhase::Move, 9.0),
        ]);
        input.advance(&mut vec![
            Event::Focused(false),
            touch(4, PointerPhase::Up, 9.0),
        ]);
        assert!(input.released(Key::A) && input.released(Key::W));
        assert!(input.contacts().is_empty());
        assert_eq!(
            input.events(),
            [
                Event::Focused(false),
                key(Key::A, false, false),
                key(Key::W, false, false),
                touch(4, PointerPhase::Cancel, 9.0),
                touch(4, PointerPhase::Up, 9.0),
            ]
        );
    }

    #[test]
    fn a_mouse_that_left_the_window_is_nowhere() {
        let mouse = |phase| {
            Event::Pointer(Pointer {
                id: PointerId::Mouse(MouseButton::Left),
                phase,
                position: Vec2::new(4.0, 5.0),
            })
        };
        let mut input = Input::default();
        input.advance(&mut vec![mouse(PointerPhase::Hover)]);
        assert_eq!(input.mouse(), Some(Vec2::new(4.0, 5.0)));
        input.advance(&mut vec![mouse(PointerPhase::Leave)]);
        assert_eq!(input.mouse(), None);
    }

    #[test]
    fn contacts_track_fingers_independently() {
        let mut input = Input::default();
        input.advance(&mut vec![
            touch(1, PointerPhase::Down, 1.0),
            touch(2, PointerPhase::Down, 2.0),
            touch(1, PointerPhase::Up, 1.0),
            touch(2, PointerPhase::Move, 5.0),
        ]);
        let left = input.contacts().iter().map(|c| (c.id, c.position.x));
        assert!(left.eq([(PointerId::Touch(2), 5.0)]));
        assert_eq!(input.mouse(), None);
    }
}
