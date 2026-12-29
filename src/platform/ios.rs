//! UIKit scene ownership, input, and display updates for the full-screen game view.
#![allow(unsafe_code)]

use super::apple::{frame, frame_now, Engine, View};
use crate::host::Start;
use crate::{
    Config, Event, Host, Key, Modifiers, Pointer, PointerId, PointerPhase, Rect, RunError, Screen,
};
use glam::Vec2;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, NSObject, NSObjectProtocol};
use objc2::{
    define_class, msg_send, sel, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, Message,
};
use objc2_foundation::{NSSet, NSString};
use objc2_quartz_core::{CADisplayLink, CAMetalLayer};
use objc2_ui_kit::{
    UIApplication, UIApplicationDelegate, UIEvent, UIKeyModifierFlags, UIPasteboard, UIPress,
    UIPressesEvent, UIResponder, UIScene, UISceneConfiguration, UISceneConnectionOptions,
    UISceneDelegate, UISceneSession, UITouch, UITraitEnvironment, UIView, UIViewController,
    UIWindow, UIWindowScene, UIWindowSceneDelegate, UIWindowSceneSessionRoleApplication,
};
use std::cell::{Cell, OnceCell, RefCell};

thread_local! {
    /// Consumed once, after the first application window lays out the view.
    static START: Cell<Option<Box<Start>>> = const { Cell::new(None) };
    /// Retain the game across scene disconnections while the app is in the background.
    static GAME: OnceCell<Retained<GameView>> = const { OnceCell::new() };
    static CONNECTION: RefCell<Option<Connection>> = const { RefCell::new(None) };
}

/// The one scene currently hosting the persistent game view. Compare delegate identity
/// so callbacks from a disconnected or ignored scene cannot suspend or detach its successor.
struct Connection {
    delegate: Retained<SceneDelegate>,
    window: Retained<UIWindow>,
}

/// Hands the main thread to UIKit. Startup waits for a window and a nonzero view width.
/// Reconnecting creates a new window without restarting the game.
pub(crate) fn run(_: Config, start: Box<Start>) -> Result<(), RunError> {
    let mtm = MainThreadMarker::new()
        .ok_or_else(|| RunError::System(String::from("`run` belongs on the main thread")))?;
    START.set(Some(start));
    UIApplication::main(None, Some(&NSString::from_class(App::class())), mtm)
}

define_class!(
    // SAFETY: `UIResponder` allows subclasses, and this one has no state.
    #[unsafe(super(UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OxireaApplication"]
    struct App;

    // SAFETY: These protocols have no requirements beyond their signatures.
    unsafe impl NSObjectProtocol for App {}

    unsafe impl UIApplicationDelegate for App {
        #[unsafe(method_id(application:configurationForConnectingSceneSession:options:))]
        fn configuration(
            &self,
            _: &UIApplication,
            session: &UISceneSession,
            _: &UISceneConnectionOptions,
        ) -> Retained<UISceneConfiguration> {
            let mtm = self.mtm();
            let role = session.role();
            let configuration =
                UISceneConfiguration::configurationWithName_sessionRole(None, &role, mtm);
            // Before iOS 27 UIKit also connects noninteractive displays automatically.
            // Leave those without content so UIKit can mirror the application window.
            if is_application(&role) {
                // SAFETY: The class is a scene delegate.
                unsafe { configuration.setDelegateClass(Some(SceneDelegate::class())) };
            }
            configuration
        }
    }
);

fn is_application(role: &NSString) -> bool {
    // SAFETY: UIKit exports this immutable constant on all supported iOS versions.
    role == unsafe { UIWindowSceneSessionRoleApplication }
}

define_class!(
    // SAFETY: `UIResponder` allows subclasses, and this one has no state.
    #[unsafe(super(UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OxireaScene"]
    struct SceneDelegate;

    // SAFETY: These protocols have no requirements beyond their signatures.
    unsafe impl NSObjectProtocol for SceneDelegate {}

    unsafe impl UISceneDelegate for SceneDelegate {
        #[unsafe(method(scene:willConnectToSession:options:))]
        fn connected(
            &self,
            scene: &UIScene,
            session: &UISceneSession,
            _: &UISceneConnectionOptions,
        ) {
            // Restored sessions can reuse an earlier delegate configuration.
            if !is_application(&session.role()) || CONNECTION.with_borrow(Option::is_some) {
                return;
            }
            let Some(scene) = scene.downcast_ref::<UIWindowScene>() else {
                return;
            };
            let mtm = self.mtm();
            let view = GAME.with(|game| game.get_or_init(|| GameView::new(mtm)).clone());
            let window = UIWindow::initWithWindowScene(UIWindow::alloc(mtm), scene);
            CONNECTION.set(Some(Connection {
                delegate: self.retain(),
                window: window.clone(),
            }));
            // SAFETY: `UIViewController` starts with `init`.
            let controller: Retained<Controller> =
                unsafe { msg_send![Controller::alloc(mtm), init] };
            controller.setView(Some(&view));
            window.setRootViewController(Some(&controller));
            window.makeKeyAndVisible();
            view.becomeFirstResponder();
        }

        #[unsafe(method(sceneDidDisconnect:))]
        fn disconnected(&self, _: &UIScene) {
            if self.owns_game() {
                let window = CONNECTION.take().expect("the owner has a window").window;
                // UIKit can keep the old controller alive through reconnection. A view
                // cannot belong to two controllers, even when one window is offscreen.
                let controller = window.rootViewController();
                window.setRootViewController(None);
                if let Some(controller) = controller {
                    controller.setView(None);
                }
            }
        }

        #[unsafe(method(sceneDidBecomeActive:))]
        fn active(&self, _: &UIScene) {
            self.with_game(|game| game.engine().push(Event::Focused(true)));
        }

        #[unsafe(method(sceneWillResignActive:))]
        fn inactive(&self, _: &UIScene) {
            self.with_game(|game| game.engine().push(Event::Focused(false)));
        }

        #[unsafe(method(sceneWillEnterForeground:))]
        fn foreground(&self, _: &UIScene) {
            self.with_game(|game| {
                if game.ivars().suspended.replace(false) {
                    game.engine().push(Event::Resumed);
                    game.engine().invalidate();
                }
            });
        }

        /// Deliver suspension immediately so the game can save before iOS stops callbacks.
        #[unsafe(method(sceneDidEnterBackground:))]
        fn background(&self, _: &UIScene) {
            self.with_game(|game| {
                game.ivars().suspended.set(true);
                game.engine().push(Event::Suspended);
                frame_now(game);
            });
        }
    }

    unsafe impl UIWindowSceneDelegate for SceneDelegate {}
);

impl SceneDelegate {
    fn owns_game(&self) -> bool {
        CONNECTION.with_borrow(|slot| {
            slot.as_ref()
                .is_some_and(|connection| std::ptr::eq(&*connection.delegate, self))
        })
    }

    fn with_game(&self, act: impl FnOnce(&GameView)) {
        if self.owns_game() {
            GAME.with(|game| act(game.get().expect("a game window has a view")));
        }
    }
}

define_class!(
    // SAFETY: `UIViewController` allows subclasses, and this one has no state.
    #[unsafe(super(UIViewController, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OxireaController"]
    struct Controller;

    impl Controller {
        #[unsafe(method(prefersStatusBarHidden))]
        fn hides_status_bar(&self) -> bool {
            true
        }

        #[unsafe(method(prefersHomeIndicatorAutoHidden))]
        fn hides_home_indicator(&self) -> bool {
            true
        }
    }
);

#[derive(Default)]
struct State {
    engine: Engine,
    suspended: Cell<bool>,
    /// Defer startup until layout provides the initial view size.
    started: Cell<bool>,
}

define_class!(
    // SAFETY: `UIView` allows subclasses, and `GameView` does not implement `Drop`.
    #[unsafe(super(UIView, UIResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OxireaView"]
    #[ivars = State]
    struct GameView;

    // SAFETY: The protocol has no requirements.
    unsafe impl NSObjectProtocol for GameView {}

    impl GameView {
        #[unsafe(method(layerClass))]
        fn layer_class() -> &'static AnyClass {
            CAMetalLayer::class()
        }

        #[unsafe(method(step:))]
        fn step(&self, link: &CADisplayLink) {
            frame(self, link.targetTimestamp());
        }

        #[unsafe(method(wake))]
        fn wake(&self) {
            self.engine().wake();
        }

        #[unsafe(method(layoutSubviews))]
        fn layout(&self) {
            // SAFETY: The signature is the one being overridden.
            unsafe { msg_send![super(self), layoutSubviews] }
            // SAFETY: Reading a trait has no requirements.
            self.setContentScaleFactor(unsafe { self.traitCollection().displayScale() });
            let ready = self.window().is_some() && self.bounds().size.width > 0.0;
            if ready && !self.ivars().started.replace(true) {
                self.start();
            }
            self.engine().wake();
        }

        #[unsafe(method(safeAreaInsetsDidChange))]
        fn safe_area_changed(&self) {
            self.engine().wake();
        }

        #[unsafe(method(canBecomeFirstResponder))]
        fn accepts_keys(&self) -> bool {
            true
        }

        #[unsafe(method(touchesBegan:withEvent:))]
        fn touches_began(&self, touches: &NSSet<UITouch>, _: Option<&UIEvent>) {
            self.touch(touches, PointerPhase::Down);
        }

        #[unsafe(method(touchesMoved:withEvent:))]
        fn touches_moved(&self, touches: &NSSet<UITouch>, _: Option<&UIEvent>) {
            self.touch(touches, PointerPhase::Move);
        }

        #[unsafe(method(touchesEnded:withEvent:))]
        fn touches_ended(&self, touches: &NSSet<UITouch>, _: Option<&UIEvent>) {
            self.touch(touches, PointerPhase::Up);
        }

        #[unsafe(method(touchesCancelled:withEvent:))]
        fn touches_cancelled(&self, touches: &NSSet<UITouch>, _: Option<&UIEvent>) {
            self.touch(touches, PointerPhase::Cancel);
        }

        #[unsafe(method(pressesBegan:withEvent:))]
        fn presses_began(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            if !self.press(presses, true) {
                // SAFETY: The signature is the one being overridden.
                unsafe { msg_send![super(self), pressesBegan: presses, withEvent: event] }
            }
        }

        #[unsafe(method(pressesEnded:withEvent:))]
        fn presses_ended(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            if !self.press(presses, false) {
                // SAFETY: As above.
                unsafe { msg_send![super(self), pressesEnded: presses, withEvent: event] }
            }
        }

        #[unsafe(method(pressesCancelled:withEvent:))]
        fn presses_cancelled(&self, presses: &NSSet<UIPress>, event: Option<&UIPressesEvent>) {
            if !self.press(presses, false) {
                // SAFETY: As above.
                unsafe { msg_send![super(self), pressesCancelled: presses, withEvent: event] }
            }
        }
    }
);

impl GameView {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(State::default());
        // SAFETY: `UIView` starts with `init`.
        let view: Retained<Self> = unsafe { msg_send![super(this), init] };
        view.setMultipleTouchEnabled(true);
        view
    }

    fn start(&self) {
        let Some(start) = START.take() else {
            return;
        };
        let layer = self.layer().downcast::<CAMetalLayer>();
        let layer = layer.expect("the view's layer class");
        let view = self.retain();
        if let Err(error) = Engine::load(&view, layer, start) {
            self.stop(Err(error));
        }
        // SAFETY: The view responds to `step:`.
        let link = unsafe { CADisplayLink::displayLinkWithTarget_selector(self, sel!(step:)) };
        self.engine().run(link);
    }

    fn touch(&self, touches: &NSSet<UITouch>, phase: PointerPhase) {
        for touch in touches {
            let at = touch.locationInView(Some(self));
            self.engine().push(Event::Pointer(Pointer {
                // The object stays the same for as long as the finger is down.
                id: PointerId::Touch(Retained::as_ptr(&touch) as u64),
                phase,
                position: Vec2::new(at.x as f32, at.y as f32),
            }));
        }
    }

    /// Reports keys of a connected keyboard. Returns `false` when none was among them.
    fn press(&self, presses: &NSSet<UIPress>, pressed: bool) -> bool {
        let mut known = false;
        for press in presses {
            let Some(pressed_key) = press.key(self.mtm()) else {
                continue;
            };
            let flags = pressed_key.modifierFlags();
            let modifiers = Modifiers {
                shift: flags.contains(UIKeyModifierFlags::Shift),
                control: flags.contains(UIKeyModifierFlags::Control),
                alt: flags.contains(UIKeyModifierFlags::Alternate),
                logo: flags.contains(UIKeyModifierFlags::Command),
            };
            if let Some(key) = key(pressed_key.keyCode().0) {
                known = true;
                self.engine().push(Event::Key {
                    key,
                    pressed,
                    repeat: false,
                    modifiers,
                });
            }
            let text = pressed_key.characters().to_string();
            // Arrows and function keys carry names such as `UIKeyInputUpArrow`.
            let named = text.starts_with("UIKeyInput");
            if pressed && !named && !modifiers.logo && !modifiers.control {
                let text: String = text.chars().filter(|c| !c.is_control()).collect();
                if !text.is_empty() {
                    self.engine().push(Event::Text(text));
                }
            }
        }
        known
    }
}

impl View for GameView {
    fn engine(&self) -> &Engine {
        &self.ivars().engine
    }

    fn screen(&self) -> Screen {
        let (size, insets) = (self.bounds().size, self.safeAreaInsets());
        let edge = |v: f64| v as f32;
        let size = Vec2::new(edge(size.width), edge(size.height));
        let corner = Vec2::new(edge(insets.left), edge(insets.top));
        let rest = size - corner - Vec2::new(edge(insets.right), edge(insets.bottom));
        Screen {
            size,
            scale: self.contentScaleFactor() as f32,
            safe_area: Rect::from_origin_size(corner, rest.max(Vec2::ZERO)),
            focused: false,
        }
    }

    fn serve(&self, host: &mut Host) {
        host.resize = None;
        // Avoid a system pasteboard lookup on frames without clipboard requests.
        if let Some(text) = host.copied.take() {
            let board = UIPasteboard::generalPasteboard();
            // SAFETY: The text is a string.
            unsafe { board.setString(Some(&NSString::from_str(&text))) };
        }
        if std::mem::take(&mut host.paste) {
            // SAFETY: Reading has no requirements. It waits while iOS asks for permission.
            let text = unsafe { UIPasteboard::generalPasteboard().string() };
            self.engine()
                .push(Event::Pasted(text.map(|text| text.to_string())));
        }
    }

    /// iOS manages app termination. Ignore normal exits and report failures as panics.
    fn stop(&self, result: Result<(), RunError>) {
        if let Err(error) = result {
            panic!("{error}");
        }
    }
}

/// Maps USB HID keyboard usages to game keys.
fn key(usage: isize) -> Option<Key> {
    use Key::*;
    const ROWS: [(isize, &[Key]); 4] = [
        (
            0x04,
            &[
                A,
                B,
                C,
                D,
                E,
                F,
                G,
                H,
                I,
                J,
                K,
                L,
                M,
                N,
                O,
                P,
                Q,
                R,
                S,
                T,
                U,
                V,
                W,
                X,
                Y,
                Z,
                Digit1,
                Digit2,
                Digit3,
                Digit4,
                Digit5,
                Digit6,
                Digit7,
                Digit8,
                Digit9,
                Digit0,
                Enter,
                Escape,
                Backspace,
                Tab,
                Space,
                Minus,
                Equal,
                LeftBracket,
                RightBracket,
                Backslash,
                Backslash,
                Semicolon,
                Quote,
                Backquote,
                Comma,
                Period,
                Slash,
                CapsLock,
                F1,
                F2,
                F3,
                F4,
                F5,
                F6,
                F7,
                F8,
                F9,
                F10,
                F11,
                F12,
            ],
        ),
        (
            0x49,
            &[
                Insert, Home, PageUp, Delete, End, PageDown, Right, Left, Down, Up,
            ],
        ),
        // Ends with the extra key beside the left shift of European keyboards.
        (
            0x54,
            &[
                PadDivide,
                PadMultiply,
                PadSubtract,
                PadAdd,
                PadEnter,
                Pad1,
                Pad2,
                Pad3,
                Pad4,
                Pad5,
                Pad6,
                Pad7,
                Pad8,
                Pad9,
                Pad0,
                PadDecimal,
                Backslash,
            ],
        ),
        (
            0xE0,
            &[
                LeftControl,
                LeftShift,
                LeftAlt,
                LeftLogo,
                RightControl,
                RightShift,
                RightAlt,
                RightLogo,
            ],
        ),
    ];
    if usage == 0x67 {
        return Some(PadEqual);
    }
    ROWS.iter().find_map(|(first, keys)| {
        let place = usize::try_from(usage - first).ok()?;
        keys.get(place).copied()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_sit_where_the_usb_page_puts_them() {
        // Numbers from the HID usage tables, page 0x07.
        let known = [
            (0x04, Key::A),
            (0x1D, Key::Z),
            (0x27, Key::Digit0),
            (0x2C, Key::Space),
            (0x31, Key::Backslash),
            (0x33, Key::Semicolon),
            (0x39, Key::CapsLock),
            (0x45, Key::F12),
            (0x4C, Key::Delete),
            (0x52, Key::Up),
            (0x58, Key::PadEnter),
            (0x63, Key::PadDecimal),
            (0xE7, Key::RightLogo),
        ];
        for (usage, expected) in known {
            assert_eq!(key(usage), Some(expected), "usage {usage:#x}");
        }
        assert_eq!([key(0), key(0x46), key(0x65), key(0xE8)], [None; 4]);
    }
}
