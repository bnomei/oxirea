//! AppKit window lifecycle, input translation, and Metal presentation on macOS.
#![allow(unsafe_code)]

use super::apple::{frame, frame_now, Engine, View};
use super::Mouse;
use crate::host::Start;
use crate::{Config, Event, Host, Image, Key, Modifiers, MouseButton, Rect, RunError, Screen};
use glam::Vec2;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{
    define_class, msg_send, sel, AnyThread, ClassType, DefinedClass, MainThreadMarker,
    MainThreadOnly,
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate,
    NSApplicationTerminateReply, NSBackingStoreType, NSEvent, NSEventModifierFlags, NSEventType,
    NSImage, NSMenu, NSMenuItem, NSPasteboard, NSPasteboardTypeString, NSResponder,
    NSTextInputClient, NSTrackingArea, NSTrackingAreaOptions, NSView,
    NSViewLayerContentsRedrawPolicy, NSWindow, NSWindowDelegate, NSWindowOcclusionState,
    NSWindowStyleMask,
};
use objc2_foundation::{
    ns_string, NSArray, NSAttributedString, NSAttributedStringKey, NSData, NSDictionary,
    NSNotFound, NSNotification, NSNumber, NSObject, NSPoint, NSRange, NSRangePointer, NSRect,
    NSSize, NSString, NSUInteger, NSUserDefaults,
};
use objc2_quartz_core::{CADisplayLink, CAMetalLayer};
use std::cell::{Cell, RefCell};

/// Points per scroll line for devices without precise scrolling deltas.
const LINE: f64 = 10.0;

/// Keeps the game view alive as both window and application delegate until the AppKit
/// loop returns. Detaches the delegates before closing the window during teardown.
pub(crate) fn run(config: Config, start: Box<Start>) -> Result<(), RunError> {
    let mtm = MainThreadMarker::new()
        .ok_or_else(|| RunError::System(String::from("`run` belongs on the main thread")))?;
    // Prefer key repeat to the macOS accent picker.
    let off = NSNumber::new_bool(false);
    let defaults = NSDictionary::<NSString, AnyObject>::from_slices(
        &[ns_string!("ApplePressAndHoldEnabled")],
        &[&off],
    );
    // SAFETY: The value is a number, as this setting expects.
    unsafe { NSUserDefaults::standardUserDefaults().registerDefaults(&defaults) };
    // SAFETY: The host must make the first `sharedApplication` call so the singleton
    // is an `App` with our `sendEvent:` override, not a plain NSApplication.
    let app: Retained<App> = unsafe { msg_send![App::class(), sharedApplication] };
    app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
    let layer = CAMetalLayer::new();
    let size = NSSize::new(config.size.x.into(), config.size.y.into());
    let view = GameView::new(mtm, &layer);
    if !view.respondsToSelector(sel!(displayLinkWithTarget:selector:)) {
        return Err(RunError::System(String::from(
            "macOS 14 or later is needed",
        )));
    }
    let window = window(mtm, size, &config.title, &view);
    app.setMainMenu(Some(&menu(mtm, &config.title, &view)));
    if let Some(icon) = config.icon.as_ref().and_then(picture) {
        // SAFETY: The picture is complete.
        unsafe { app.setApplicationIconImage(Some(&icon)) };
    }
    Engine::load(&view, layer, start)?;
    app.setDelegate(Some(ProtocolObject::from_ref(&*view)));
    // Let AppKit grant focus before the first callback without exposing the empty window.
    window.setAlphaValue(0.0);
    window.makeKeyAndOrderFront(None);
    if config.fullscreen {
        window.toggleFullScreen(None);
    }
    // SAFETY: The view responds to `step:`.
    let link = unsafe { view.displayLinkWithTarget_selector(&view, sel!(step:)) };
    view.engine().run(link);
    app.run();
    view.engine().end();
    app.setDelegate(None);
    window.setDelegate(None);
    window.close();
    view.ivars().result.take().unwrap_or(Ok(()))
}

fn window(mtm: MainThreadMarker, size: NSSize, title: &str, view: &GameView) -> Retained<NSWindow> {
    // SAFETY: Closing does not release the window, because `Retained` already does.
    let window = unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            NSRect::new(NSPoint::ZERO, size),
            NSWindowStyleMask::Titled
                | NSWindowStyleMask::Closable
                | NSWindowStyleMask::Miniaturizable
                | NSWindowStyleMask::Resizable,
            NSBackingStoreType::Buffered,
            false,
        );
        window.setReleasedWhenClosed(false);
        window
    };
    window.setTitle(&NSString::from_str(title));
    window.setContentView(Some(view));
    window.makeFirstResponder(Some(view));
    window.setDelegate(Some(ProtocolObject::from_ref(view)));
    window.center();
    window
}

fn menu(mtm: MainThreadMarker, title: &str, view: &GameView) -> Retained<NSMenu> {
    let bar = NSMenu::new(mtm);
    let add = |title: &str, items: &[(&str, Sel, &str)]| {
        let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
        for (name, action, key) in items {
            // SAFETY: Each action belongs to the application, the window or the view.
            let item = unsafe {
                menu.addItemWithTitle_action_keyEquivalent(
                    &NSString::from_str(name),
                    Some(*action),
                    &NSString::from_str(key),
                )
            };
            if *action == sel!(quit:) {
                // SAFETY: The view responds to `quit:`.
                unsafe { item.setTarget(Some(view)) };
            }
            if *action == sel!(toggleFullScreen:) {
                let keys = NSEventModifierFlags::Control | NSEventModifierFlags::Command;
                item.setKeyEquivalentModifierMask(keys);
            }
        }
        let item = NSMenuItem::new(mtm);
        item.setSubmenu(Some(&menu));
        bar.addItem(&item);
    };
    add(
        title,
        &[
            (&format!("Hide {title}"), sel!(hide:), "h"),
            ("Show All", sel!(unhideAllApplications:), ""),
            (&format!("Quit {title}"), sel!(quit:), "q"),
        ],
    );
    add(
        "Window",
        &[
            ("Minimize", sel!(performMiniaturize:), "m"),
            ("Enter Full Screen", sel!(toggleFullScreen:), "f"),
            ("Close", sel!(performClose:), "w"),
        ],
    );
    bar
}

fn picture(image: &Image) -> Option<Retained<NSImage>> {
    let png = image.to_png().ok()?;
    NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(&png))
}

define_class!(
    // SAFETY: `NSApplication` allows subclasses, and this one has no state.
    #[unsafe(super(NSApplication, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OxireaApplication"]
    struct App;

    impl App {
        /// Forward key releases that AppKit suppresses while Command is held.
        #[unsafe(method(sendEvent:))]
        fn send_event(&self, event: &NSEvent) {
            let command = event.modifierFlags().contains(NSEventModifierFlags::Command);
            match self.keyWindow() {
                Some(window) if command && event.r#type() == NSEventType::KeyUp => {
                    window.sendEvent(event);
                }
                // SAFETY: The signature is the one being overridden.
                _ => unsafe { msg_send![super(self), sendEvent: event] },
            }
        }
    }
);

pub(super) struct State {
    engine: Engine,
    mouse: RefCell<Mouse>,
    /// Length in UTF-16 units of the text an input method is still composing.
    composing: Cell<usize>,
    visible: Cell<bool>,
    /// Tracks the initial reveal independently of window occlusion.
    shown: Cell<bool>,
    result: Cell<Option<Result<(), RunError>>>,
}

define_class!(
    // SAFETY: `NSView` allows subclasses, and `GameView` does not implement `Drop`.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "OxireaView"]
    #[ivars = State]
    struct GameView;

    // SAFETY: These protocols have no requirements beyond their signatures.
    unsafe impl NSObjectProtocol for GameView {}

    unsafe impl NSApplicationDelegate for GameView {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn launched(&self, _: &NSNotification) {
            // A game started from a terminal otherwise stays behind it.
            #[allow(deprecated)]
            NSApplication::sharedApplication(self.mtm()).activateIgnoringOtherApps(true);
        }

        #[unsafe(method(applicationSupportsSecureRestorableState:))]
        fn restores_securely(&self, _: &NSApplication) -> bool {
            true
        }

        /// AppKit can terminate the process without returning from `run` on logout or Dock quit.
        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _: &NSApplication) -> NSApplicationTerminateReply {
            self.ask_to_close();
            let result = self.ivars().result.take();
            let ends = result.is_some();
            self.ivars().result.set(result);
            if !ends {
                return NSApplicationTerminateReply::TerminateCancel;
            }
            self.engine().end();
            NSApplicationTerminateReply::TerminateNow
        }
    }

    unsafe impl NSWindowDelegate for GameView {
        #[unsafe(method(windowShouldClose:))]
        fn should_close(&self, _: &NSWindow) -> bool {
            self.ask_to_close();
            false // `run` closes it on its way out.
        }

        #[unsafe(method(windowDidBecomeKey:))]
        fn focused(&self, _: &NSNotification) {
            self.engine().push(Event::Focused(true));
        }

        #[unsafe(method(windowDidResignKey:))]
        fn unfocused(&self, _: &NSNotification) {
            self.ivars().mouse.borrow_mut().release();
            self.engine().push(Event::Focused(false));
        }

        /// Hidden, minimized, covered or on another desktop: refreshes stop in all these cases.
        #[unsafe(method(windowDidChangeOcclusionState:))]
        fn covered(&self, _: &NSNotification) {
            let state = self.window().map(|window| window.occlusionState());
            let visible = state.is_some_and(|s| s.contains(NSWindowOcclusionState::Visible));
            if self.ivars().visible.replace(visible) == visible {
                return;
            }
            if visible {
                self.engine().push(Event::Resumed);
                self.engine().invalidate();
            } else {
                self.engine().push(Event::Suspended);
                frame_now(self);
            }
        }
    }

    impl GameView {
        #[unsafe(method(step:))]
        fn step(&self, link: &CADisplayLink) {
            frame(self, link.targetTimestamp());
            if !self.ivars().shown.replace(true) {
                // Submitting the frame alone can still expose a white window for one refresh.
                self.engine().finish();
                if let Some(window) = self.window() {
                    window.setAlphaValue(1.0);
                }
            }
        }

        #[unsafe(method(wake))]
        fn wake(&self) {
            self.engine().wake();
        }

        #[unsafe(method(quit:))]
        fn quit(&self, _: Option<&AnyObject>) {
            self.ask_to_close();
        }

        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_keys(&self) -> bool {
            true
        }

        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            // SAFETY: The signature is the one being overridden.
            unsafe { msg_send![super(self), setFrameSize: size] }
            self.redraw();
        }

        #[unsafe(method(viewDidChangeBackingProperties))]
        fn scale_changed(&self) {
            self.redraw();
        }

        #[unsafe(method(viewDidEndLiveResize))]
        fn resized(&self) {
            // SAFETY: The signature is the one being overridden.
            unsafe { msg_send![super(self), viewDidEndLiveResize] }
            if let Some(layer) = self.metal_layer() {
                layer.setPresentsWithTransaction(false);
            }
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            self.button(MouseButton::Left, true, event);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, event: &NSEvent) {
            self.button(MouseButton::Left, false, event);
        }

        #[unsafe(method(rightMouseDown:))]
        fn right_mouse_down(&self, event: &NSEvent) {
            self.button(MouseButton::Right, true, event);
        }

        #[unsafe(method(rightMouseUp:))]
        fn right_mouse_up(&self, event: &NSEvent) {
            self.button(MouseButton::Right, false, event);
        }

        #[unsafe(method(otherMouseDown:))]
        fn other_mouse_down(&self, event: &NSEvent) {
            if event.buttonNumber() == 2 {
                self.button(MouseButton::Middle, true, event);
            }
        }

        #[unsafe(method(otherMouseUp:))]
        fn other_mouse_up(&self, event: &NSEvent) {
            if event.buttonNumber() == 2 {
                self.button(MouseButton::Middle, false, event);
            }
        }

        #[unsafe(method(mouseMoved:))]
        fn mouse_moved(&self, event: &NSEvent) {
            self.moved(event);
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            self.moved(event);
        }

        #[unsafe(method(rightMouseDragged:))]
        fn right_mouse_dragged(&self, event: &NSEvent) {
            self.moved(event);
        }

        #[unsafe(method(otherMouseDragged:))]
        fn other_mouse_dragged(&self, event: &NSEvent) {
            self.moved(event);
        }

        #[unsafe(method(mouseEntered:))]
        fn mouse_entered(&self, event: &NSEvent) {
            self.moved(event);
        }

        #[unsafe(method(mouseExited:))]
        fn mouse_exited(&self, _: &NSEvent) {
            self.with_mouse(|mouse, events| mouse.left(events));
        }

        #[unsafe(method(scrollWheel:))]
        fn scroll(&self, event: &NSEvent) {
            let unit = if event.hasPreciseScrollingDeltas() { 1.0 } else { LINE };
            let distance = [event.scrollingDeltaX(), event.scrollingDeltaY()];
            let delta = Vec2::from(distance.map(|v| (-v * unit) as f32));
            if delta != Vec2::ZERO {
                let position = self.point(event);
                self.engine().push(Event::Scroll { position, delta });
            }
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            self.key(event, true, event.isARepeat());
            if !event.modifierFlags().contains(NSEventModifierFlags::Command) {
                self.interpretKeyEvents(&NSArray::from_slice(&[event]));
            }
        }

        #[unsafe(method(keyUp:))]
        fn key_up(&self, event: &NSEvent) {
            self.key(event, false, false);
        }

        #[unsafe(method(flagsChanged:))]
        fn modifier(&self, event: &NSEvent) {
            if let Some(down) = is_down(event.keyCode(), event.modifierFlags().0) {
                self.key(event, down, false);
            }
        }
    }

    // SAFETY: The signatures are those of the protocol. Text being composed is never handed
    // out, only its length.
    unsafe impl NSTextInputClient for GameView {
        #[unsafe(method(insertText:replacementRange:))]
        fn insert_text(&self, text: &AnyObject, _: NSRange) {
            self.ivars().composing.set(0);
            // Arrows and function keys arrive as characters from a private range.
            let typed = |c: &char| !c.is_control() && !('\u{F700}'..='\u{F8FF}').contains(c);
            let text: String = plain(text).chars().filter(typed).collect();
            if !text.is_empty() {
                self.engine().push(Event::Text(text));
            }
        }

        /// Return, arrows and shortcuts are keys here, not editing commands.
        #[unsafe(method(doCommandBySelector:))]
        fn do_command(&self, _: Sel) {}

        #[unsafe(method(setMarkedText:selectedRange:replacementRange:))]
        fn set_marked_text(&self, text: &AnyObject, _: NSRange, _: NSRange) {
            self.ivars().composing.set(plain(text).encode_utf16().count());
        }

        #[unsafe(method(unmarkText))]
        fn unmark_text(&self) {
            self.ivars().composing.set(0);
        }

        #[unsafe(method(selectedRange))]
        fn selected_range(&self) -> NSRange {
            NSRange::new(NSNotFound as NSUInteger, 0)
        }

        #[unsafe(method(markedRange))]
        fn marked_range(&self) -> NSRange {
            match self.ivars().composing.get() {
                0 => NSRange::new(NSNotFound as NSUInteger, 0),
                length => NSRange::new(0, length),
            }
        }

        #[unsafe(method(hasMarkedText))]
        fn has_marked_text(&self) -> bool {
            self.ivars().composing.get() > 0
        }

        #[unsafe(method_id(attributedSubstringForProposedRange:actualRange:))]
        fn substring(&self, _: NSRange, _: NSRangePointer) -> Option<Retained<NSAttributedString>> {
            None
        }

        #[unsafe(method_id(validAttributesForMarkedText))]
        fn valid_attributes(&self) -> Retained<NSArray<NSAttributedStringKey>> {
            NSArray::new()
        }

        /// Where candidates appear: the lower edge of the window.
        #[unsafe(method(firstRectForCharacterRange:actualRange:))]
        fn first_rect(&self, _: NSRange, _: NSRangePointer) -> NSRect {
            let mut rect = self.convertRect_toView(self.bounds(), None);
            rect.size.height = 0.0;
            self.window()
                .map_or(rect, |window| window.convertRectToScreen(rect))
        }

        #[unsafe(method(characterIndexForPoint:))]
        fn character_index(&self, _: NSPoint) -> NSUInteger {
            NSNotFound as NSUInteger
        }
    }
);

/// The characters of a string with or without attributes.
fn plain(text: &AnyObject) -> String {
    if let Some(text) = text.downcast_ref::<NSAttributedString>() {
        return text.string().to_string();
    }
    let text = text.downcast_ref::<NSString>();
    text.map_or(String::new(), |text| text.to_string())
}

impl View for GameView {
    fn engine(&self) -> &Engine {
        &self.ivars().engine
    }

    fn screen(&self) -> Screen {
        let (size, insets) = (self.bounds().size, self.safeAreaInsets());
        let scale = self
            .window()
            .map_or(1.0, |window| window.backingScaleFactor());
        let edge = |v: f64| v as f32;
        let size = Vec2::new(edge(size.width), edge(size.height));
        let corner = Vec2::new(edge(insets.left), edge(insets.top));
        let rest = size - corner - Vec2::new(edge(insets.right), edge(insets.bottom));
        Screen {
            size,
            scale: scale as f32,
            safe_area: Rect::from_origin_size(corner, rest.max(Vec2::ZERO)),
            focused: false,
        }
    }

    fn serve(&self, host: &mut Host) {
        let board = NSPasteboard::generalPasteboard();
        // SAFETY: The constant names plain text.
        let kind = unsafe { NSPasteboardTypeString };
        if let Some(text) = host.copied.take() {
            board.clearContents();
            board.setString_forType(&NSString::from_str(&text), kind);
        }
        if std::mem::take(&mut host.paste) {
            let text = board.stringForType(kind).map(|text| text.to_string());
            self.engine().push(Event::Pasted(text));
        }
        if let (Some(size), Some(window)) = (host.resize.take(), self.window()) {
            window.setContentSize(NSSize::new(size.x.into(), size.y.into()));
        }
    }

    fn stop(&self, result: Result<(), RunError>) {
        self.ivars().result.set(Some(result));
        let app = NSApplication::sharedApplication(self.mtm());
        app.stop(None);
        // AppKit checks the stop request after dispatching an event.
        let event = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
            NSEventType::ApplicationDefined,
            NSPoint::ZERO,
            NSEventModifierFlags::empty(),
            0.0,
            0,
            None,
            0,
            0,
            0,
        );
        if let Some(event) = event {
            app.postEvent_atStart(&event, true);
        }
    }
}

impl GameView {
    fn new(mtm: MainThreadMarker, layer: &CAMetalLayer) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(State {
            engine: Engine::default(),
            mouse: RefCell::default(),
            composing: Cell::new(0),
            visible: Cell::new(true),
            shown: Cell::new(false),
            result: Cell::new(None),
        });
        // SAFETY: `NSView` starts with `initWithFrame:`.
        let view: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] };
        view.setLayer(Some(layer));
        view.setWantsLayer(true);
        view.setLayerContentsRedrawPolicy(NSViewLayerContentsRedrawPolicy::Never);
        let options = NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::MouseMoved
            | NSTrackingAreaOptions::ActiveInKeyWindow
            | NSTrackingAreaOptions::InVisibleRect;
        // SAFETY: The view responds to mouse events and removes the area when it goes.
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                NSRect::ZERO,
                options,
                Some(&view),
                None,
            )
        };
        view.addTrackingArea(&area);
        view
    }

    fn metal_layer(&self) -> Option<Retained<CAMetalLayer>> {
        self.layer()?.downcast().ok()
    }

    /// During live resize, present the frame in the same transaction as the window change.
    fn redraw(&self) {
        if let (Some(layer), Some(window)) = (self.metal_layer(), self.window()) {
            layer.setContentsScale(window.backingScaleFactor());
            if self.inLiveResize() {
                layer.setPresentsWithTransaction(true);
                return frame_now(self);
            }
        }
        self.engine().wake();
    }

    /// Give the game a chance to call `Host::keep_open` before AppKit needs a reply,
    /// even when the window is hidden and display link callbacks have stopped.
    fn ask_to_close(&self) {
        self.engine().push(Event::CloseRequested);
        frame_now(self);
    }

    fn point(&self, event: &NSEvent) -> Vec2 {
        let at = self.convertPoint_fromView(event.locationInWindow(), None);
        Vec2::new(at.x as f32, at.y as f32)
    }

    fn with_mouse(&self, act: impl FnOnce(&mut Mouse, &mut Vec<Event>)) {
        let mut events = Vec::new();
        act(&mut self.ivars().mouse.borrow_mut(), &mut events);
        for event in events {
            self.engine().push(event);
        }
    }

    fn button(&self, button: MouseButton, down: bool, event: &NSEvent) {
        let at = self.point(event);
        self.with_mouse(|mouse, events| mouse.button(button, down, at, events));
    }

    fn moved(&self, event: &NSEvent) {
        let at = self.point(event);
        self.with_mouse(|mouse, events| mouse.moved(at, events));
    }

    fn key(&self, event: &NSEvent, pressed: bool, repeat: bool) {
        let flags = event.modifierFlags();
        if let Some(key) = key(event.keyCode()) {
            self.engine().push(Event::Key {
                key,
                pressed,
                repeat,
                modifiers: Modifiers {
                    shift: flags.contains(NSEventModifierFlags::Shift),
                    control: flags.contains(NSEventModifierFlags::Control),
                    alt: flags.contains(NSEventModifierFlags::Option),
                    logo: flags.contains(NSEventModifierFlags::Command),
                },
            });
        }
    }
}

/// Whether the modifier key at `code` is down, or `None` for other keys.
fn is_down(code: u16, flags: usize) -> Option<bool> {
    const SHIFT: usize = 1 << 17;
    const CONTROL: usize = 1 << 18;
    const OPTION: usize = 1 << 19;
    const COMMAND: usize = 1 << 20;
    let (either, this, other) = match code {
        0x38 => (SHIFT, 0x02, 0x04),
        0x3C => (SHIFT, 0x04, 0x02),
        0x3B => (CONTROL, 0x01, 0x2000),
        0x3E => (CONTROL, 0x2000, 0x01),
        0x3A => (OPTION, 0x20, 0x40),
        0x3D => (OPTION, 0x40, 0x20),
        0x37 => (COMMAND, 0x08, 0x10),
        0x36 => (COMMAND, 0x10, 0x08),
        0x39 => return Some(flags & 1 << 16 != 0),
        _ => return None,
    };
    // Remote and scripted keyboards do not say which side it is.
    let sided = flags & (this | other) != 0;
    Some(flags & if sided { this } else { either } != 0)
}

/// Maps virtual key codes from `Carbon/HIToolbox/Events.h`.
fn key(code: u16) -> Option<Key> {
    use Key::*;
    Some(match code {
        0x00 => A,
        0x01 => S,
        0x02 => D,
        0x03 => F,
        0x04 => H,
        0x05 => G,
        0x06 => Z,
        0x07 => X,
        0x08 => C,
        0x09 => V,
        0x0B => B,
        0x0C => Q,
        0x0D => W,
        0x0E => E,
        0x0F => R,
        0x10 => Y,
        0x11 => T,
        0x12 => Digit1,
        0x13 => Digit2,
        0x14 => Digit3,
        0x15 => Digit4,
        0x16 => Digit6,
        0x17 => Digit5,
        0x18 => Equal,
        0x19 => Digit9,
        0x1A => Digit7,
        0x1B => Minus,
        0x1C => Digit8,
        0x1D => Digit0,
        0x1E => RightBracket,
        0x1F => O,
        0x20 => U,
        0x21 => LeftBracket,
        0x22 => I,
        0x23 => P,
        0x24 => Enter,
        0x25 => L,
        0x26 => J,
        0x27 => Quote,
        0x28 => K,
        0x29 => Semicolon,
        // The extra key beside the left shift of European keyboards comes second.
        0x2A | 0x0A => Backslash,
        0x2B => Comma,
        0x2C => Slash,
        0x2D => N,
        0x2E => M,
        0x2F => Period,
        0x30 => Tab,
        0x31 => Space,
        0x32 => Backquote,
        0x33 => Backspace,
        0x35 => Escape,
        0x36 => RightLogo,
        0x37 => LeftLogo,
        0x38 => LeftShift,
        0x39 => CapsLock,
        0x3A => LeftAlt,
        0x3B => LeftControl,
        0x3C => RightShift,
        0x3D => RightAlt,
        0x3E => RightControl,
        0x41 => PadDecimal,
        0x43 => PadMultiply,
        0x45 => PadAdd,
        0x4B => PadDivide,
        0x4C => PadEnter,
        0x4E => PadSubtract,
        0x51 => PadEqual,
        0x52 => Pad0,
        0x53 => Pad1,
        0x54 => Pad2,
        0x55 => Pad3,
        0x56 => Pad4,
        0x57 => Pad5,
        0x58 => Pad6,
        0x59 => Pad7,
        0x5B => Pad8,
        0x5C => Pad9,
        0x60 => F5,
        0x61 => F6,
        0x62 => F7,
        0x63 => F3,
        0x64 => F8,
        0x65 => F9,
        0x67 => F11,
        0x6D => F10,
        0x6F => F12,
        0x72 => Insert,
        0x73 => Home,
        0x74 => PageUp,
        0x75 => Delete,
        0x76 => F4,
        0x77 => End,
        0x78 => F2,
        0x79 => PageDown,
        0x7A => F1,
        0x7B => Left,
        0x7C => Right,
        0x7D => Down,
        0x7E => Up,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers_tell_left_from_right_when_the_keyboard_does() {
        const SHIFT: usize = 1 << 17;
        let (left, right) = (0x38, 0x3C);
        assert_eq!(is_down(left, SHIFT | 0x02), Some(true));
        assert_eq!(is_down(left, 0), Some(false));
        assert_eq!(
            is_down(left, SHIFT | 0x04),
            Some(false),
            "only the right one is left"
        );
        assert_eq!(is_down(right, SHIFT | 0x06), Some(true));
        assert_eq!(is_down(left, SHIFT), Some(true), "a scripted key");
        assert_eq!(is_down(0x00, SHIFT), None);
    }
}
