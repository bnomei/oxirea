//! Frame scheduling and lifecycle events shared by all platforms.
//!
//! Each platform owns its event loop, queues events in a [`Runner`], runs a frame when the
//! display is ready, and applies the returned [`Next`] action. The runner handles timing,
//! suspension, close requests and waits consistently across platforms.

use crate::{Camera, Event, Graphics, GraphicsError, Image, Input, Rect};
use glam::Vec2;
use std::error::Error;
use std::ffi::c_void;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

/// Error returned by the startup callback. Use `?` with errors that implement `Send` and `Sync`.
pub type StartError = Box<dyn Error + Send + Sync>;

/// Initial window title, size, and optional icon. iOS manages its own full-screen window.
#[derive(Clone, Debug)]
pub struct Config {
    #[cfg_attr(target_os = "ios", allow(dead_code))]
    pub(crate) title: String,
    #[cfg_attr(target_os = "ios", allow(dead_code))]
    pub(crate) size: Vec2,
    #[cfg_attr(target_os = "ios", allow(dead_code))]
    pub(crate) fullscreen: bool,
    #[cfg_attr(any(target_os = "ios", target_arch = "wasm32"), allow(dead_code))]
    pub(crate) icon: Option<Image>,
}

impl Config {
    /// A window with this title and size in points, with each dimension at least one point.
    /// iOS fills the screen instead.
    pub fn new(title: &str, width: u32, height: u32) -> Self {
        Self {
            title: title.to_owned(),
            size: Vec2::new(width.max(1) as f32, height.max(1) as f32),
            fullscreen: false,
            icon: None,
        }
    }

    /// Requests a native fullscreen desktop window at startup. iOS already owns its window.
    #[must_use]
    pub fn fullscreen(mut self) -> Self {
        self.fullscreen = true;
        self
    }

    /// Shows `icon` in the Dock or task bar while the game runs. Apps in a bundle bring their
    /// own.
    #[must_use]
    pub fn with_icon(self, icon: Image) -> Self {
        Self {
            icon: Some(icon),
            ..self
        }
    }
}

/// Requests when the host should run the next frame callback.
///
/// Scheduling is independent of repainting. An incomplete render can require another frame
/// even when the game requests a wait. A close request overrides the callback's return value
/// unless the game calls [`Host::keep_open`].
///
/// While suspended, the host waits for [`Event::Resumed`] or [`Event::CloseRequested`].
/// Other events stay queued and a wake-up alone cannot resume the game.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Flow {
    /// Request a callback at the next display refresh.
    Continue,
    /// Wait for input, a window change, or a call to [`Waker::wake`].
    Wait,
    /// Wait for the same events as [`Flow::Wait`] or until the duration expires.
    WaitFor(Duration),
    /// End the game. On iOS this behaves like [`Flow::Wait`].
    Exit,
}

/// Ends a wait from any thread, such as a network worker with new data.
///
/// Obtain and clone it through [`Host::waker`]. It only requests a frame; transfer data
/// through a separate channel.
///
/// # Examples
///
/// ```no_run
/// use oxirea::prelude::*;
/// use std::sync::mpsc;
///
/// fn main() -> Result<(), RunError> {
///     oxirea::run(Config::new("News", 320, 200), |_graphics| {
///         let mut news = None;
///         Ok(move |frame: &mut Frame<'_>| {
///             let news = news.get_or_insert_with(|| {
///                 let ((send, receive), waker) = (mpsc::channel(), frame.host.waker());
///                 std::thread::spawn(move || {
///                     let _ = send.send("The well is full again.");
///                     waker.wake();
///                 });
///                 receive
///             });
///             for text in news.try_iter() {
///                 println!("{text}");
///             }
///             Flow::Wait
///         })
///     })
/// }
/// ```
#[derive(Clone)]
pub struct Waker(Arc<dyn Fn() + Send + Sync>);

impl Waker {
    pub(crate) fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self(Arc::new(wake))
    }

    /// Requests a frame even if the current callback is still running. Several wake-ups
    /// can share a single frame.
    pub fn wake(&self) {
        (self.0)();
    }
}

impl fmt::Debug for Waker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Waker")
    }
}

/// Simulation delta and elapsed time, in seconds. Both start at zero.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Time {
    /// Time since the last callback, capped at 0.1 seconds during continuous updates.
    /// The first step after a wait or suspension is capped at 1/60 second instead.
    /// Use this to advance animations.
    pub delta: f32,
    /// Time since the first frame, including the full duration of stalls and waits, not
    /// the sum of the capped steps. Only the capped step counts for a suspended interval.
    pub elapsed: f64,
}

/// The visible area.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Screen {
    /// Size in points.
    pub size: Vec2,
    /// Pixels per point.
    pub scale: f32,
    /// The part in points that no notch, corner or system bar covers.
    pub safe_area: Rect,
    /// Whether the window receives keys after this frame's focus changes.
    pub focused: bool,
}

impl Screen {
    /// The whole screen in points.
    pub fn bounds(&self) -> Rect {
        Rect::from_origin_size(Vec2::ZERO, self.size)
    }

    /// Maps window points directly to the screen bounds.
    pub fn camera(&self) -> Camera {
        Camera::new(self.bounds(), self.bounds())
    }

    pub(crate) fn pixels(&self) -> [u32; 2] {
        (self.size * self.scale)
            .round()
            .to_array()
            .map(|edge| edge as u32)
    }
}

/// State and services borrowed for one invocation of the game callback.
#[derive(Debug)]
pub struct Frame<'a> {
    /// Elapsed time and the current time step.
    pub time: Time,
    /// Window geometry, scale, safe area, and focus.
    pub screen: Screen,
    /// Events since the previous frame and current input state.
    pub input: &'a Input,
    /// Resource management and drawing for the window and offscreen targets.
    pub graphics: &'a mut Graphics,
    /// Platform requests and access to the native view.
    pub host: &'a mut Host,
}

/// Requests to the system, applied after the frame callback returns.
///
/// Within a frame the last copy and resize requests win. Repeated paste requests count
/// as one, and the host handles the copy before the paste regardless of call order.
#[derive(Debug)]
pub struct Host {
    waker: Waker,
    view: *mut c_void,
    pub(crate) keep_open: bool,
    pub(crate) copied: Option<String>,
    pub(crate) paste: bool,
    pub(crate) resize: Option<Vec2>,
}

impl Host {
    pub(crate) fn new(waker: Waker, view: *mut c_void) -> Self {
        Self {
            waker,
            view,
            keep_open: false,
            copied: None,
            paste: false,
            resize: None,
        }
    }

    /// A handle that ends a wait from any thread.
    pub fn waker(&self) -> Waker {
        self.waker.clone()
    }

    /// Refuses this frame's [`Event::CloseRequested`] without overriding an explicit
    /// [`Flow::Exit`]. A later close request needs its own refusal.
    pub fn keep_open(&mut self) {
        self.keep_open = true;
    }

    /// Puts text on the clipboard.
    pub fn copy(&mut self, text: &str) {
        self.copied = Some(text.to_owned());
    }

    /// Asks for the clipboard's text. The answer arrives later as [`Event::Pasted`].
    pub fn request_paste(&mut self) {
        self.paste = true;
    }

    /// Requests a content size of at least one point per dimension. Check [`Screen::size`]
    /// in later frames for the actual size. The system may ignore the request; iOS always does.
    pub fn resize(&mut self, width: f32, height: f32) {
        self.resize = Some(Vec2::new(width, height).max(Vec2::ONE));
    }

    /// Returns the host's `NSView` on macOS, `UIView` on iOS, or X11 window ID on Linux.
    /// The host retains ownership. The X11 ID is an integer, not a pointer to dereference.
    /// Browsers and headless test stages return null.
    pub fn native_view(&self) -> *mut c_void {
        self.view
    }
}

/// An error during game startup or rendering.
#[non_exhaustive]
#[derive(Debug)]
pub enum RunError {
    /// The platform could not start the window, graphics backend or event loop.
    System(String),
    /// The game's own start failed.
    Start(StartError),
    /// Drawing failed while the game was running.
    Graphics(GraphicsError),
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::System(detail) => write!(f, "no window or graphics: {detail}"),
            Self::Start(error) => write!(f, "game could not start: {error}"),
            Self::Graphics(error) => write!(f, "game stopped: {error}"),
        }
    }
}

impl Error for RunError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::System(_) => None,
            Self::Start(error) => Some(&**error),
            Self::Graphics(error) => Some(error),
        }
    }
}

/// Opens a window and runs a game in it until it exits.
///
/// `start` loads what the game needs and returns the closure that draws each frame. Call `run`
/// from the main thread.
///
/// In a browser, `run` appends a WebGL 2 canvas to the document body and returns after
/// startup. The browser drives subsequent frames and reports rendering errors to the page.
///
/// On iOS, save on [`Event::Suspended`]: once UIKit takes over, `run` never returns and a
/// failure ends the app with its message in the crash log. On macOS, save on
/// [`Event::CloseRequested`]: accepting a Dock quit or logout can end the process without
/// returning from `run`.
///
/// # Errors
///
/// On desktop, returns an error if platform setup, `start` or rendering fails. Both Apple
/// platforms return [`RunError::System`] if called off the main thread.
///
/// # Examples
///
/// ```no_run
/// use oxirea::prelude::*;
///
/// fn main() -> Result<(), RunError> {
///     oxirea::run(Config::new("Hello", 640, 360), |_graphics| {
///         let mut scene: Scene = Scene::default();
///         Ok(move |frame: &mut Frame<'_>| {
///             scene.clear();
///             scene.shape(frame.screen.bounds().center(), Shape::circle(40.0, Color::WHITE));
///             let camera = frame.screen.camera();
///             frame.graphics.window(Color::hex(0x1C2433)).draw(&scene, camera);
///             Flow::Wait
///         })
///     })
/// }
/// ```
pub fn run<F>(
    config: Config,
    start: impl FnOnce(&mut Graphics) -> Result<F, StartError> + 'static,
) -> Result<(), RunError>
where
    F: FnMut(&mut Frame<'_>) -> Flow + 'static,
{
    crate::platform::run(
        config,
        Box::new(move |graphics| Ok(Box::new(start(graphics)?) as Box<Game>)),
    )
}

pub(crate) type Game = dyn FnMut(&mut Frame<'_>) -> Flow;
pub(crate) type Start = dyn FnOnce(&mut Graphics) -> Result<Box<Game>, StartError>;

/// Longest step a game sees.
const LONGEST_DELTA: f64 = 0.1;
/// Maximum simulation step after waiting or suspension.
const ORDINARY_DELTA: f64 = 1.0 / 60.0;

/// Everything around a game's frames that is the same on every platform.
pub(crate) struct Runner {
    pub(crate) graphics: Graphics,
    pub(crate) host: Host,
    pub(crate) screen: Screen,
    input: Input,
    /// Events for the next frame.
    pub(crate) events: Vec<Event>,
    clock: Clock,
}

#[derive(Default)]
struct Clock {
    /// Time of the last frame on the platform's clock.
    last: Option<f64>,
    elapsed: f64,
    rested: bool,
    suspended: bool,
}

impl Clock {
    fn tick(&mut self, now: f64) -> Time {
        let Some(last) = self.last.replace(now) else {
            return Time::default();
        };
        let passed = (now - last).max(0.0);
        let delta = if self.rested || self.suspended {
            passed.min(ORDINARY_DELTA)
        } else {
            passed.min(LONGEST_DELTA)
        };
        self.elapsed += if self.suspended { delta } else { passed };
        Time {
            delta: delta as f32,
            elapsed: self.elapsed,
        }
    }
}

/// Scheduling decision after applying lifecycle events to the requested [`Flow`].
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) enum Next {
    Continue,
    Rest(Option<Duration>),
    Exit,
}

impl Runner {
    pub(crate) fn new(graphics: Graphics, host: Host, screen: Screen) -> Self {
        Self {
            graphics,
            host,
            screen,
            input: Input::default(),
            events: Vec::new(),
            clock: Clock::default(),
        }
    }

    /// Whether suspension should continue because no resume or close event is queued.
    /// Other queued events remain pending during suspension.
    pub(crate) fn is_asleep(&self) -> bool {
        let wakes = |event: &Event| matches!(event, Event::Resumed | Event::CloseRequested);
        self.clock.suspended && !self.events.iter().any(wakes)
    }

    /// Runs a callback at `now` seconds and returns the scheduling decision and whether
    /// the renderer painted the window. A forced callback can precede the display link's
    /// last predicted timestamp, so the clock clamps negative intervals to zero.
    pub(crate) fn frame(
        &mut self,
        now: f64,
        game: &mut dyn FnMut(&mut Frame<'_>) -> Flow,
    ) -> Result<(Next, bool), GraphicsError> {
        for event in &self.events {
            if let Event::Focused(focused) = event {
                self.screen.focused = *focused;
            }
        }
        // The last transition decides whether to paint. The clock still measures the
        // interval just ended, using the suspension state from the previous frame.
        let changed = self.events.iter().rev().find_map(|event| match event {
            Event::Suspended => Some(true),
            Event::Resumed => Some(false),
            _ => None,
        });
        let suspended = changed.unwrap_or(self.clock.suspended);
        self.input.advance(&mut self.events);
        let time = self.clock.tick(now);
        self.host.keep_open = false;
        self.graphics
            .begin_frame(self.screen.pixels(), self.screen.scale);
        let flow = game(&mut Frame {
            time,
            screen: self.screen,
            input: &self.input,
            graphics: &mut self.graphics,
            host: &mut self.host,
        });
        let closing = self.input.close_requested() && !self.host.keep_open;
        let flow = if closing { Flow::Exit } else { flow };
        self.clock.suspended = suspended;
        if suspended {
            // Do not submit rendering while suspended; background GPU use is restricted.
            self.clock.rested = false;
            let exits = flow == Flow::Exit;
            return Ok((if exits { Next::Exit } else { Next::Rest(None) }, false));
        }
        let painted = self.graphics.end_frame()?;
        let next = match flow {
            Flow::Exit => Next::Exit,
            _ if self.graphics.is_incomplete() => Next::Continue,
            Flow::Continue => Next::Continue,
            Flow::Wait => Next::Rest(None),
            Flow::WaitFor(time) => Next::Rest(Some(time)),
        };
        self.clock.rested = matches!(next, Next::Rest(_));
        Ok((next, painted))
    }
}
