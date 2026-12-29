//! An X11 window on Linux, also under XWayland and on the Steam Deck.
#![allow(unsafe_code)]

use super::Mouse;
use crate::gpu::egl::{Context, X11};
use crate::gpu::gl::Gl;
#[cfg(feature = "testkit")]
use crate::gpu::{Backend, BackendError};
use crate::host::{Next, Runner, Start};
use crate::{
    Config, Event, Graphics, Host, Image, Key, Modifiers, MouseButton, Pointer, PointerId,
    PointerPhase, Rect, RunError, Screen, Waker,
};
use glam::Vec2;
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_long, c_uchar, c_uint, c_ulong, c_void, CStr, CString};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::ptr;
use std::time::{Duration, Instant};
use x11_dl::{xinput2, xlib, xrandr};

/// Points one notch of a wheel scrolls.
const NOTCH: f32 = 40.0;

/// Renders test stages into textures without opening an X11 window.
#[cfg(feature = "testkit")]
pub(crate) fn offscreen() -> Result<Box<dyn Backend>, BackendError> {
    Ok(Box::new(Gl::new(Context::offscreen()?)?))
}

/// Drives frames on the X11 thread. Worker wake-ups use a socket so they can interrupt
/// the same wait as X events without calling Xlib or touching the GL context.
pub(crate) fn run(config: Config, start: Box<Start>) -> Result<(), RunError> {
    // Declare the window first so EGL releases its surface and display before XCloseDisplay,
    // including on early returns from startup or rendering.
    let mut window = Window::open(&config)?;
    let context = Context::window(X11 {
        display: window.display.cast(),
        window: window.id,
        visual: window.visual,
    });
    let backend = context
        .and_then(Gl::new)
        .map_err(|error| RunError::System(error.0))?;
    let mut graphics = Graphics::new(Box::new(backend));
    let mut game = start(&mut graphics).map_err(RunError::Start)?;
    let (mut woken, wake) = UnixStream::pair().map_err(system)?;
    for end in [&woken, &wake] {
        end.set_nonblocking(true).map_err(system)?;
    }
    // A full socket already holds a wake-up, so the writer need not block for space.
    let waker = Waker::new(move || drop((&wake).write(&[0])));
    let host = Host::new(waker, window.id as *mut c_void);
    let mut runner = Runner::new(graphics, host, window.screen());
    let clock = Instant::now();
    // A deadline ends a timed rest. Input can end it sooner, but neither can bypass
    // `earliest`, the refresh limit on a frame that is already due.
    let (mut due, mut earliest, mut deadline) = (true, clock, None);
    loop {
        window.read_events(&mut runner.events);
        if std::mem::take(&mut window.exposed) {
            runner.graphics.invalidate_window();
            due = true;
        }
        due |= matches!(woken.read(&mut [0; 64]), Ok(count) if count > 0);
        due |= deadline.is_some_and(|deadline| Instant::now() >= deadline);
        due |= !runner.events.is_empty();
        if !due || runner.is_asleep() {
            window.wait(deadline, &woken);
            continue;
        }
        let early = earliest.saturating_duration_since(Instant::now());
        if !early.is_zero() {
            std::thread::sleep(early);
            continue;
        }
        let began = Instant::now();
        runner.screen = Screen {
            focused: runner.screen.focused,
            ..window.screen()
        };
        let (next, painted) = runner
            .frame(clock.elapsed().as_secs_f64(), &mut *game)
            .map_err(RunError::Graphics)?;
        window.serve(&mut runner);
        due = next == Next::Continue;
        deadline = match next {
            Next::Exit => return Ok(()),
            Next::Rest(time) => time.map(|time| began + time),
            Next::Continue => None,
        };
        // Rate-limit frames when presentation does not block for display refresh, so frequent
        // pointer events cannot exceed the display's refresh rate.
        earliest = began;
        if !painted || began.elapsed() < window.refresh / 2 {
            earliest += window.refresh;
        }
    }
}

fn system(error: impl std::fmt::Display) -> RunError {
    RunError::System(error.to_string())
}

/// Interned X11 protocol and property names.
struct Atoms {
    protocols: c_ulong,
    delete: c_ulong,
    clipboard: c_ulong,
    targets: c_ulong,
    utf8: c_ulong,
    pasted: c_ulong,
    state: c_ulong,
    hidden: c_ulong,
}

struct Window {
    x: xlib::Xlib,
    touchscreen: Option<Touchscreen>,
    display: *mut xlib::Display,
    id: c_ulong,
    visual: c_ulong,
    atoms: Atoms,
    /// Turns keys into text, with dead keys and input methods where the system has them.
    typing: Option<xlib::XIC>,
    /// Timestamps of key presses and releases filtered by the input method, for deduplication
    /// if the same event is returned later.
    taken: HashMap<(c_uint, bool), xlib::Time>,
    /// Pixels.
    size: [u32; 2],
    scale: f32,
    refresh: Duration,
    mouse: Mouse,
    held: Vec<Key>,
    /// Last text copied by the game. This does not imply current X11 selection ownership.
    copied: Option<String>,
    visible: bool,
    /// Whether the window contents need repainting.
    exposed: bool,
}

struct Touchscreen {
    /// Stays loaded because Xlib calls back into it to decode touches.
    _library: xinput2::XInput2,
    /// Marks the extension's events.
    opcode: c_int,
}

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: The display is open and nothing uses it afterwards.
        unsafe {
            (self.x.XDestroyWindow)(self.display, self.id);
            (self.x.XCloseDisplay)(self.display);
        }
    }
}

/// Process-wide Xlib error handler. A clipboard requestor can disappear before the reply;
/// the default handler would exit the game on that protocol error.
unsafe extern "C" fn ignore_error(_: *mut xlib::Display, _: *mut xlib::XErrorEvent) -> c_int {
    0
}

impl Window {
    fn open(config: &Config) -> Result<Self, RunError> {
        let x = xlib::Xlib::open().map_err(system)?;
        let title = CString::new(config.title.replace('\0', "")).unwrap_or_default();
        // SAFETY: The display is checked before use, and every pointer passed to Xlib refers to
        // a live local for the duration of its call.
        unsafe {
            let display = (x.XOpenDisplay)(ptr::null());
            if display.is_null() {
                return Err(system("no X11 display; is DISPLAY set?"));
            }
            (x.XSetErrorHandler)(Some(ignore_error));
            let screen = (x.XDefaultScreen)(display);
            let root = (x.XDefaultRootWindow)(display);
            let visual = (x.XDefaultVisual)(display, screen);
            let scale = scale(&x, display);
            let size = (config.size * scale).round().to_array().map(|v| v as u32);
            let mut attributes: xlib::XSetWindowAttributes = std::mem::zeroed();
            attributes.event_mask = xlib::KeyPressMask
                | xlib::KeyReleaseMask
                | xlib::ButtonPressMask
                | xlib::ButtonReleaseMask
                | xlib::PointerMotionMask
                | xlib::LeaveWindowMask
                | xlib::StructureNotifyMask
                | xlib::FocusChangeMask
                | xlib::PropertyChangeMask
                | xlib::ExposureMask;
            let id = (x.XCreateWindow)(
                display,
                root,
                0,
                0,
                size[0],
                size[1],
                0,
                (x.XDefaultDepth)(display, screen),
                xlib::InputOutput as u32,
                visual,
                xlib::CWEventMask,
                &mut attributes,
            );
            let atom = |name: &CStr| (x.XInternAtom)(display, name.as_ptr(), xlib::False);
            let atoms = Atoms {
                protocols: atom(c"WM_PROTOCOLS"),
                delete: atom(c"WM_DELETE_WINDOW"),
                clipboard: atom(c"CLIPBOARD"),
                targets: atom(c"TARGETS"),
                utf8: atom(c"UTF8_STRING"),
                pasted: atom(c"OXIREA_PASTED"),
                state: atom(c"_NET_WM_STATE"),
                hidden: atom(c"_NET_WM_STATE_HIDDEN"),
            };
            // Task bars group windows by class.
            let mut class = xlib::XClassHint {
                res_name: title.as_ptr().cast_mut(),
                res_class: title.as_ptr().cast_mut(),
            };
            (x.Xutf8SetWMProperties)(
                display,
                id,
                title.as_ptr(),
                title.as_ptr(),
                ptr::null_mut(),
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                &mut class,
            );
            // The property above holds only what old encodings can express.
            (x.XChangeProperty)(
                display,
                id,
                atom(c"_NET_WM_NAME"),
                atoms.utf8,
                8,
                xlib::PropModeReplace,
                title.as_ptr().cast(),
                title.as_bytes().len() as c_int,
            );
            let mut protocols = [atoms.delete];
            (x.XSetWMProtocols)(display, id, protocols.as_mut_ptr(), 1);
            if let Some(icon) = &config.icon {
                let data = icon_data(icon);
                (x.XChangeProperty)(
                    display,
                    id,
                    atom(c"_NET_WM_ICON"),
                    xlib::XA_CARDINAL,
                    32,
                    xlib::PropModeReplace,
                    data.as_ptr().cast(),
                    data.len() as c_int,
                );
            }
            // Repeats then come without a release in between.
            (x.XkbSetDetectableAutoRepeat)(display, xlib::True, ptr::null_mut());
            let typing = typing(&x, display, id);
            let touchscreen = touchscreen(&x, display, id);
            let refresh = refresh(display, root);
            if config.fullscreen {
                let fullscreen = atom(c"_NET_WM_STATE_FULLSCREEN");
                (x.XChangeProperty)(
                    display,
                    id,
                    atoms.state,
                    xlib::XA_ATOM,
                    32,
                    xlib::PropModeReplace,
                    (&fullscreen as *const xlib::Atom).cast(),
                    1,
                );
            }
            (x.XMapWindow)(display, id);
            (x.XFlush)(display);
            Ok(Self {
                touchscreen,
                display,
                id,
                visual: (x.XVisualIDFromVisual)(visual),
                atoms,
                typing,
                taken: HashMap::new(),
                size,
                scale,
                refresh,
                mouse: Mouse::default(),
                held: Vec::new(),
                copied: None,
                visible: true,
                exposed: false,
                x,
            })
        }
    }

    fn screen(&self) -> Screen {
        let size = Vec2::new(self.size[0] as f32, self.size[1] as f32) / self.scale;
        Screen {
            size,
            scale: self.scale,
            safe_area: Rect::from_origin_size(Vec2::ZERO, size),
            focused: false,
        }
    }

    /// Blocks until an event, a wake-up or `deadline`. Events already read must be handled.
    fn wait(&self, deadline: Option<Instant>, woken: &UnixStream) {
        // SAFETY: The display is open, and both descriptors outlive the call.
        unsafe {
            let poll = |fd| libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            };
            let connection = (self.x.XConnectionNumber)(self.display);
            let mut sources = [poll(connection), poll(woken.as_raw_fd())];
            let left = deadline.map(|at| at.saturating_duration_since(Instant::now()));
            let limit = left.map(|time| libc::timespec {
                tv_sec: time.as_secs() as _,
                tv_nsec: time.subsec_nanos() as _,
            });
            let limit = limit.as_ref().map_or(ptr::null(), ptr::from_ref);
            libc::ppoll(sources.as_mut_ptr(), 2, limit, ptr::null());
        }
    }

    /// Carries out what the game asked for during its frame.
    fn serve(&mut self, runner: &mut Runner) {
        // SAFETY: The display and window are alive.
        unsafe {
            if let Some(text) = runner.host.copied.take() {
                self.copied = Some(text);
                let clipboard = self.atoms.clipboard;
                (self.x.XSetSelectionOwner)(self.display, clipboard, self.id, xlib::CurrentTime);
            }
            if std::mem::take(&mut runner.host.paste) {
                let owner = (self.x.XGetSelectionOwner)(self.display, self.atoms.clipboard);
                if owner == 0 || owner == self.id {
                    let own = self.copied.clone().filter(|_| owner == self.id);
                    runner.events.push(Event::Pasted(own));
                } else {
                    (self.x.XConvertSelection)(
                        self.display,
                        self.atoms.clipboard,
                        self.atoms.utf8,
                        self.atoms.pasted,
                        self.id,
                        xlib::CurrentTime,
                    );
                }
            }
            if let Some(size) = runner.host.resize.take() {
                let [width, height] = (size * self.scale).round().to_array().map(|v| v as u32);
                (self.x.XResizeWindow)(self.display, self.id, width.max(1), height.max(1));
            }
            (self.x.XFlush)(self.display);
        }
    }

    fn read_events(&mut self, events: &mut Vec<Event>) {
        // SAFETY: The zeroed union receives one event. All variants start with `type_`;
        // only key events use the other fields of the copy saved before filtering.
        unsafe {
            while (self.x.XPending)(self.display) > 0 {
                let mut event: xlib::XEvent = std::mem::zeroed();
                (self.x.XNextEvent)(self.display, &mut event);
                // Preserve the key code before the input method filters and modifies the event.
                let key = event.key;
                if (self.x.XFilterEvent)(&mut event, 0) == xlib::False {
                    self.read_event(&mut event, events);
                } else if let kind @ (xlib::KeyPress | xlib::KeyRelease) = key.type_ {
                    // Filtered text-composition events still report physical key changes.
                    let down = kind == xlib::KeyPress;
                    self.taken.insert((key.keycode, down), key.time);
                    self.key(&key, down, events);
                }
            }
        }
    }

    /// # Safety
    ///
    /// `event` must be the last event read from this display, with any cookie still unclaimed.
    unsafe fn read_event(&mut self, event: &mut xlib::XEvent, events: &mut Vec<Event>) {
        let point = |x: c_int, y: c_int| Vec2::new(x as f32, y as f32) / self.scale;
        // SAFETY: Match the Xlib event type before interpreting the corresponding union member.
        unsafe {
            match event.get_type() {
                kind @ (xlib::KeyPress | xlib::KeyRelease) => {
                    let (key, down) = (&mut event.key, kind == xlib::KeyPress);
                    let taken = self.taken.remove(&(key.keycode, down));
                    if taken != Some(key.time) {
                        self.key(key, down, events);
                    }
                    if down {
                        self.text(key, events);
                    }
                }
                kind @ (xlib::ButtonPress | xlib::ButtonRelease) => {
                    let button = event.button;
                    let at = point(button.x, button.y);
                    let down = kind == xlib::ButtonPress;
                    let scroll = match button.button {
                        1 => return self.mouse.button(MouseButton::Left, down, at, events),
                        2 => return self.mouse.button(MouseButton::Middle, down, at, events),
                        3 => return self.mouse.button(MouseButton::Right, down, at, events),
                        4 => Vec2::new(0.0, -NOTCH),
                        5 => Vec2::new(0.0, NOTCH),
                        6 => Vec2::new(-NOTCH, 0.0),
                        7 => Vec2::new(NOTCH, 0.0),
                        _ => return,
                    };
                    if down {
                        events.push(Event::Scroll {
                            position: at,
                            delta: scroll,
                        });
                    }
                }
                xlib::MotionNotify => {
                    let at = point(event.motion.x, event.motion.y);
                    self.mouse.moved(at, events);
                }
                // Letting go of a button outside the window ends a grab, and the mouse is gone.
                xlib::LeaveNotify if event.crossing.mode != xlib::NotifyGrab => {
                    self.mouse.left(events);
                }
                kind @ (xlib::FocusIn | xlib::FocusOut) => {
                    let mode = event.focus_change.mode;
                    if mode != xlib::NotifyGrab && mode != xlib::NotifyUngrab {
                        let focused = kind == xlib::FocusIn;
                        if !focused {
                            self.held.clear();
                            self.mouse.release();
                        }
                        events.push(Event::Focused(focused));
                        let Some(typing) = self.typing else { return };
                        if focused {
                            (self.x.XSetICFocus)(typing);
                        } else {
                            (self.x.XUnsetICFocus)(typing);
                        }
                    }
                }
                xlib::ConfigureNotify => {
                    let size = [event.configure.width, event.configure.height];
                    let size = size.map(|edge| edge.max(1) as u32);
                    self.exposed |= size != self.size;
                    self.size = size;
                }
                xlib::Expose => self.exposed = true,
                xlib::UnmapNotify => self.show(false, events),
                xlib::MapNotify => self.show(true, events),
                // Desktops with live previews report minimization through window state
                // while keeping the window mapped.
                xlib::PropertyNotify if event.property.atom == self.atoms.state => {
                    let hidden = self.has_state(self.atoms.hidden);
                    self.show(!hidden, events);
                }
                xlib::ClientMessage => {
                    let message = event.client_message;
                    let asks = message.message_type == self.atoms.protocols;
                    if asks && message.data.get_long(0) as c_ulong == self.atoms.delete {
                        events.push(Event::CloseRequested);
                    }
                }
                xlib::SelectionRequest => self.offer(&event.selection_request),
                xlib::SelectionNotify => {
                    let text = (event.selection.property != 0).then(|| self.pasted());
                    events.push(Event::Pasted(text.flatten()));
                }
                xlib::GenericEvent if self.fetch(&mut event.generic_event_cookie) => {
                    let cookie = &mut event.generic_event_cookie;
                    // SAFETY: `touchscreen` selects only XI motion and touch events, all
                    // XIDeviceEvent payloads. The borrow ends before XFreeEventData.
                    self.touch(cookie.evtype, &*cookie.data.cast(), events);
                    (self.x.XFreeEventData)(self.display, cookie);
                }
                _ => {}
            }
        }
    }

    /// Loads XInput event data. Returns whether data was loaded and must be freed.
    ///
    /// # Safety
    ///
    /// `cookie` must be the generic event read last.
    unsafe fn fetch(&self, cookie: &mut xlib::XGenericEventCookie) -> bool {
        let touchscreen = self.touchscreen.as_ref();
        let ours = touchscreen.is_some_and(|touch| touch.opcode == cookie.extension);
        // SAFETY: The caller vouches for the event, and the display is open.
        ours && unsafe { (self.x.XGetEventData)(self.display, cookie) } != 0
    }

    fn touch(&mut self, kind: c_int, input: &xinput2::XIDeviceEvent, events: &mut Vec<Event>) {
        let position = Vec2::new(input.event_x as f32, input.event_y as f32) / self.scale;
        let phase = match kind {
            xinput2::XI_TouchBegin => PointerPhase::Down,
            xinput2::XI_TouchUpdate => PointerPhase::Move,
            xinput2::XI_TouchEnd => PointerPhase::Up,
            // Ignore pointer motion emulated from touch to avoid duplicate mouse events.
            _ if input.flags & xinput2::XIPointerEmulated != 0 => return,
            _ => return self.mouse.moved(position, events),
        };
        events.push(Event::Pointer(Pointer {
            id: PointerId::Touch(input.detail as u64),
            phase,
            position,
        }));
    }

    fn show(&mut self, visible: bool, events: &mut Vec<Event>) {
        if std::mem::replace(&mut self.visible, visible) == visible {
            return;
        }
        if visible {
            self.exposed = true;
            events.push(Event::Resumed);
        } else {
            self.mouse.release();
            self.held.clear();
            events.push(Event::Suspended);
        }
    }

    fn key(&mut self, event: &xlib::XKeyEvent, down: bool, events: &mut Vec<Event>) {
        // X servers add eight to the kernel's codes, which name positions, not letters.
        if let Some(key) = event.keycode.checked_sub(8).and_then(key) {
            let known = self.held.iter().position(|&held| held == key);
            match (down, known) {
                (true, None) => self.held.push(key),
                (false, Some(index)) => drop(self.held.remove(index)),
                _ => {}
            }
            events.push(Event::Key {
                key,
                pressed: down,
                repeat: down && known.is_some(),
                modifiers: modifiers(event),
            });
        }
    }

    /// Looks up what a pressed key types.
    ///
    /// # Safety
    ///
    /// `event` must be a key event of this window.
    unsafe fn text(&self, event: &mut xlib::XKeyEvent, events: &mut Vec<Event>) {
        let Some(typing) = self.typing else { return };
        // Control with Alt is how some layouts type, so only the plain shortcut is no text.
        let modifiers = modifiers(event);
        if modifiers.logo || modifiers.control && !modifiers.alt {
            return;
        }
        let mut bytes = [0u8; 128];
        let (buffer, room) = (bytes.as_mut_ptr().cast::<c_char>(), bytes.len() as c_int);
        let (mut symbol, mut status) = (0, 0);
        let look_up = self.x.Xutf8LookupString;
        // SAFETY: The buffer is as large as stated, and the input context is alive.
        let written = unsafe { look_up(typing, event, buffer, room, &mut symbol, &mut status) };
        // On buffer overflow, `written` is the required size; discard text that does not fit.
        let bytes = bytes.get(..written as usize).unwrap_or(&[]);
        let text = String::from_utf8_lossy(bytes);
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        if !text.is_empty() {
            events.push(Event::Text(text));
        }
    }

    /// Hands the copied text to a program that pastes it.
    ///
    /// # Safety
    ///
    /// `request` must come from this window's display.
    unsafe fn offer(&self, request: &xlib::XSelectionRequestEvent) {
        // SAFETY: The fields are integers and a raw pointer. A zero property means refusal.
        let mut answer: xlib::XSelectionEvent = unsafe { std::mem::zeroed() };
        answer.type_ = xlib::SelectionNotify;
        answer.requestor = request.requestor;
        answer.selection = request.selection;
        answer.target = request.target;
        answer.time = request.time;
        // Old programs leave the property empty and expect the target's name.
        let property = if request.property == 0 {
            request.target
        } else {
            request.property
        };
        let known = [self.atoms.targets, self.atoms.utf8];
        let (kind, format, data, length) = match &self.copied {
            Some(_) if request.target == self.atoms.targets => {
                (xlib::XA_ATOM, 32, known.as_ptr().cast(), known.len())
            }
            Some(text) if request.target == self.atoms.utf8 => {
                (self.atoms.utf8, 8, text.as_ptr(), text.len())
            }
            _ => (0, 0, ptr::null::<c_uchar>(), 0),
        };
        // SAFETY: Xlib reads `length` bytes for UTF-8 or C longs for 32-bit atoms.
        // The text and atom array both outlive the property write.
        unsafe {
            if format != 0 {
                (self.x.XChangeProperty)(
                    self.display,
                    request.requestor,
                    property,
                    kind,
                    format,
                    xlib::PropModeReplace,
                    data,
                    length as c_int,
                );
                answer.property = property;
            }
            let mut event = xlib::XEvent { selection: answer };
            (self.x.XSendEvent)(self.display, request.requestor, xlib::False, 0, &mut event);
            (self.x.XFlush)(self.display);
        }
    }

    /// Reads the text another program left on this window.
    ///
    /// # Safety
    ///
    /// The display and window must be alive.
    unsafe fn pasted(&self) -> Option<String> {
        // Very long texts arrive in pieces under another type. They are declined.
        let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
        // SAFETY: Items of eight bits are bytes.
        unsafe { self.property(self.atoms.pasted, self.atoms.utf8, 8, true, text) }
    }

    /// Whether the window manager lists `state` for this window.
    ///
    /// # Safety
    ///
    /// The display and window must be alive.
    unsafe fn has_state(&self, state: c_ulong) -> bool {
        let listed = |states: &[c_ulong]| states.contains(&state);
        // SAFETY: Xlib hands out items of 32 bits as C longs.
        let found = unsafe { self.property(self.atoms.state, xlib::XA_ATOM, 32, false, listed) };
        found == Some(true)
    }

    /// Hands the items of a property to `read`, or returns `None` when it has another type.
    ///
    /// # Safety
    ///
    /// The display and window must be alive, and `T` must be how Xlib stores items of `bits`.
    unsafe fn property<T, R>(
        &self,
        name: c_ulong,
        wanted: c_ulong,
        bits: c_int,
        delete: bool,
        read: impl FnOnce(&[T]) -> R,
    ) -> Option<R> {
        let (mut kind, mut format, mut length, mut rest) = (0, 0, 0, 0);
        let mut data = ptr::null_mut();
        // SAFETY: Check the returned type and format before borrowing Xlib's `length`
        // items as `T`. The slice is valid only during `read`, before XFree.
        unsafe {
            (self.x.XGetWindowProperty)(
                self.display,
                self.id,
                name,
                0,
                c_long::from(i32::MAX / 4),
                delete.into(),
                xlib::AnyPropertyType as c_ulong,
                &mut kind,
                &mut format,
                &mut length,
                &mut rest,
                &mut data,
            );
            if data.is_null() {
                return None;
            }
            let fits = kind == wanted && format == bits;
            let result =
                fits.then(|| read(std::slice::from_raw_parts(data.cast(), length as usize)));
            (self.x.XFree)(data.cast());
            result
        }
    }
}

/// Subscribes to touch and pointer motion events when the server supports XInput 2.2.
///
/// # Safety
///
/// The display and window must be alive.
unsafe fn touchscreen(
    x: &xlib::Xlib,
    display: *mut xlib::Display,
    window: c_ulong,
) -> Option<Touchscreen> {
    let input = xinput2::XInput2::open().ok()?;
    let (mut opcode, mut event, mut error) = (0, 0, 0);
    let (mut major, mut minor) = (2, 2);
    let mut bits = [0u8; 4];
    for kind in [
        xinput2::XI_TouchBegin,
        xinput2::XI_TouchUpdate,
        xinput2::XI_TouchEnd,
        // Tells apart whether the mouse or a finger moved the cursor.
        xinput2::XI_Motion,
    ] {
        bits[kind as usize / 8] |= 1 << (kind % 8);
    }
    let mut mask = xinput2::XIEventMask {
        deviceid: xinput2::XIAllMasterDevices,
        mask_len: bits.len() as c_int,
        mask: bits.as_mut_ptr(),
    };
    // SAFETY: All pointers refer to live locals.
    unsafe {
        let name = c"XInputExtension".as_ptr();
        let known = (x.XQueryExtension)(display, name, &mut opcode, &mut event, &mut error);
        if known == xlib::False
            || (input.XIQueryVersion)(display, &mut major, &mut minor) != 0
            || (major, minor) < (2, 2)
        {
            return None;
        }
        (input.XISelectEvents)(display, window, &mut mask, 1);
    }
    Some(Touchscreen {
        _library: input,
        opcode,
    })
}

/// Pixels per point derived from the desktop's `Xft.dpi` resource.
///
/// # Safety
///
/// The display must be open.
unsafe fn scale(x: &xlib::Xlib, display: *mut xlib::Display) -> f32 {
    // SAFETY: The string belongs to the open display.
    let resources = unsafe {
        let text = (x.XResourceManagerString)(display);
        if text.is_null() {
            return 1.0;
        }
        CStr::from_ptr(text).to_string_lossy()
    };
    let dpi = resources
        .lines()
        .find_map(|line| line.strip_prefix("Xft.dpi:")?.trim().parse::<f32>().ok());
    dpi.map_or(1.0, |dpi| (dpi / 96.0).clamp(1.0, 4.0))
}

/// Time between two refreshes of the display, or a sixtieth of a second when unknown.
///
/// # Safety
///
/// The display must be open.
unsafe fn refresh(display: *mut xlib::Display, root: c_ulong) -> Duration {
    let rate = xrandr::Xrandr::open().ok().map_or(0, |x| {
        // SAFETY: The configuration is checked and freed.
        unsafe {
            let (mut event, mut error, mut config) = (0, 0, ptr::null_mut());
            // Querying screen information without server support for XRandR can crash.
            if (x.XRRQueryExtension)(display.cast(), &mut event, &mut error) != xlib::False {
                config = (x.XRRGetScreenInfo)(display.cast(), root);
            }
            if config.is_null() {
                return 0;
            }
            let rate = (x.XRRConfigCurrentRate)(config);
            (x.XRRFreeScreenConfigInfo)(config);
            rate
        }
    });
    let rate = if (24..=1000).contains(&rate) {
        rate
    } else {
        60
    };
    Duration::from_secs(1) / rate as u32
}

/// An input context for typing, from the input method the user chose or else the one in Xlib.
/// Selecting the user's locale changes `LC_CTYPE` for the whole process.
///
/// # Safety
///
/// The display and window must be alive.
unsafe fn typing(
    x: &xlib::Xlib,
    display: *mut xlib::Display,
    window: c_ulong,
) -> Option<xlib::XIC> {
    // SAFETY: Each handle is checked, and the argument list ends with a null name.
    unsafe {
        libc::setlocale(libc::LC_CTYPE, c"".as_ptr());
        let open = |modifiers: &CStr| {
            (x.XSetLocaleModifiers)(modifiers.as_ptr());
            (x.XOpenIM)(display, ptr::null_mut(), ptr::null_mut(), ptr::null_mut())
        };
        let mut methods = [c"", c"@im=none"].into_iter().map(open);
        let method = methods.find(|method| !method.is_null())?;
        let context = (x.XCreateIC)(
            method,
            c"inputStyle".as_ptr(),
            xlib::XIMPreeditNothing | xlib::XIMStatusNothing,
            c"clientWindow".as_ptr(),
            window,
            ptr::null_mut::<c_void>(),
        );
        (!context.is_null()).then_some(context)
    }
}

fn modifiers(event: &xlib::XKeyEvent) -> Modifiers {
    let mask = |bit| event.state & bit != 0;
    Modifiers {
        shift: mask(xlib::ShiftMask),
        control: mask(xlib::ControlMask),
        alt: mask(xlib::Mod1Mask),
        logo: mask(xlib::Mod4Mask),
    }
}

/// Width, height and ARGB pixels, one per C long as the property demands.
fn icon_data(icon: &Image) -> Vec<c_ulong> {
    let size = [icon.width(), icon.height()].map(c_ulong::from);
    let pixels = icon
        .pixels()
        .chunks_exact(4)
        .map(|p| c_ulong::from(u32::from_be_bytes([p[3], p[0], p[1], p[2]])));
    size.into_iter().chain(pixels).collect()
}

/// The key at a position of the Linux kernel's keyboard map.
fn key(code: u32) -> Option<Key> {
    use Key::*;
    const ROWS: [(u32, &[Key]); 9] = [
        (
            1,
            &[
                Escape,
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
                Minus,
                Equal,
                Backspace,
                Tab,
                Q,
                W,
                E,
                R,
                T,
                Y,
                U,
                I,
                O,
                P,
                LeftBracket,
                RightBracket,
                Enter,
                LeftControl,
                A,
                S,
                D,
                F,
                G,
                H,
                J,
                K,
                L,
                Semicolon,
                Quote,
                Backquote,
                LeftShift,
                Backslash,
                Z,
                X,
                C,
                V,
                B,
                N,
                M,
                Comma,
                Period,
                Slash,
                RightShift,
                PadMultiply,
                LeftAlt,
                Space,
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
            ],
        ),
        (
            71,
            &[
                Pad7,
                Pad8,
                Pad9,
                PadSubtract,
                Pad4,
                Pad5,
                Pad6,
                PadAdd,
                Pad1,
                Pad2,
                Pad3,
                Pad0,
                PadDecimal,
            ],
        ),
        (87, &[F11, F12]),
        (96, &[PadEnter, RightControl, PadDivide]),
        (100, &[RightAlt]),
        (
            102,
            &[
                Home, Up, PageUp, Left, Right, End, Down, PageDown, Insert, Delete,
            ],
        ),
        (117, &[PadEqual]),
        (125, &[LeftLogo, RightLogo]),
        // The extra key beside the left shift of European keyboards.
        (86, &[Backslash]),
    ];
    ROWS.iter().find_map(|(first, keys)| {
        let place = code.checked_sub(*first)?;
        keys.get(place as usize).copied()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_sit_where_the_kernel_puts_them() {
        // Codes from linux/input-event-codes.h.
        let known = [
            (1, Key::Escape),
            (11, Key::Digit0),
            (14, Key::Backspace),
            (16, Key::Q),
            (28, Key::Enter),
            (30, Key::A),
            (41, Key::Backquote),
            (44, Key::Z),
            (54, Key::RightShift),
            (57, Key::Space),
            (68, Key::F10),
            (71, Key::Pad7),
            (83, Key::PadDecimal),
            (88, Key::F12),
            (97, Key::RightControl),
            (103, Key::Up),
            (106, Key::Right),
            (111, Key::Delete),
            (126, Key::RightLogo),
        ];
        for (code, expected) in known {
            assert_eq!(key(code), Some(expected), "code {code}");
        }
        assert_eq!([key(0), key(69), key(99), key(500)], [None; 4]);
    }
}
