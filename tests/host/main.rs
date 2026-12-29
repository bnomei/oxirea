//! Runs scripted input against the Linux X11 host, one window at a time on the main thread.
//!
//! It opens windows, so a plain `cargo test` leaves it out:
//! `cargo test --all-features --test host` runs it. Other platforms have no scenarios yet.
#![cfg_attr(not(target_os = "linux"), allow(dead_code, unused_imports))]

use oxirea::prelude::*;
use oxirea::{Modifiers, Pointer};
use std::cell::{Cell, RefCell};
use std::future::{pending, poll_fn, Future};
use std::panic::{catch_unwind, AssertUnwindSafe, Location};
use std::process::exit;
use std::rc::Rc;
use std::sync::mpsc::{channel, Sender};
use std::sync::OnceLock;
use std::task::{self, Poll};
use std::time::Duration;

#[cfg(target_os = "linux")]
mod linux;

/// How long a script may wait for one thing.
const PATIENCE: Duration = Duration::from_secs(5);

/// Tells the watchdog what the script waits for.
static WAITING: OnceLock<Sender<String>> = OnceLock::new();

fn main() {
    #[cfg(target_os = "linux")]
    linux::main();
    #[cfg(not(target_os = "linux"))]
    panic!("nothing tests the host of this system yet");
}

/// What it shows, and the game that shows it.
type Scenario<T> = (&'static str, fn(T));

/// Runs scenarios until one fails, which ends the process.
fn run_all<T: Copy>(with: T, scenarios: &[Scenario<T>]) {
    let (sender, waiting) = channel();
    WAITING.set(sender).expect("one list of scenarios");
    std::thread::spawn(move || {
        let mut last = String::new();
        loop {
            match waiting.recv_timeout(PATIENCE) {
                Ok(next) => last = next,
                Err(_) => {
                    eprintln!("FAILED: nothing for {PATIENCE:?} in {last}");
                    exit(1);
                }
            }
        }
    });
    for &(name, scenario) in scenarios {
        SCENARIO.set(name.to_owned());
        wait_for("the first frame");
        if catch_unwind(AssertUnwindSafe(|| scenario(with))).is_err() {
            eprintln!("FAILED: {name}");
            exit(1);
        }
        println!("ok: {name}");
    }
}

thread_local! {
    static SCENARIO: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Restarts the watchdog's patience.
fn wait_for(what: &str) {
    let what = SCENARIO.with_borrow(|name| format!("\"{name}\", waiting for {what}"));
    let watchdog = WAITING.get().expect("scenarios run in `run_all`");
    watchdog.send(what).expect("the watchdog lives");
}

/// Opens a window whose game is `script`, and ends when the script does.
///
/// The game polls the script once per frame, after the frame's events have arrived. So a script
/// runs inside the game and still reads from top to bottom.
fn play<S>(config: Config, script: impl FnOnce(Game) -> S + 'static)
where
    S: Future<Output = ()> + 'static,
{
    let game = Game(Rc::new(State {
        now: Cell::new(None),
        frames: Cell::new(0),
        events: RefCell::default(),
        requests: RefCell::default(),
        color: Cell::new(Color::BLACK),
        scene: RefCell::default(),
        flow: Cell::new(Flow::Continue),
        over: Cell::new(false),
    }));
    let state = game.0.clone();
    let result = oxirea::run(config, move |_| {
        let mut script = Box::pin(script(Game(state.clone())));
        Ok(move |frame: &mut Frame<'_>| {
            assert!(!state.over.get(), "a frame after the end");
            state.now.set(Some(Now {
                time: frame.time,
                screen: frame.screen,
                mouse: frame.input.mouse(),
                view: frame.host.native_view() as usize,
            }));
            state.frames.set(state.frames.get() + 1);
            let events = frame.input.events();
            state.events.borrow_mut().extend_from_slice(events);
            let mut nobody = task::Context::from_waker(task::Waker::noop());
            let ended = script.as_mut().poll(&mut nobody).is_ready();
            for request in state.requests.take() {
                request(frame.host);
            }
            let mut window = frame.graphics.window(state.color.get());
            window.draw(&state.scene.borrow(), frame.screen.camera());
            if ended {
                assert_eq!(state.events.take(), [], "events nobody asked for");
                state.over.set(true);
                return Flow::Exit;
            }
            state.flow.get()
        })
    });
    result.expect("the host runs");
    assert!(game.0.over.get(), "the host ended the game early");
}

/// The running game, as its script sees it.
#[derive(Clone)]
struct Game(Rc<State>);

struct State {
    now: Cell<Option<Now>>,
    frames: Cell<usize>,
    /// Events the script has not asked for yet.
    events: RefCell<Vec<Event>>,
    requests: RefCell<Vec<Request>>,
    color: Cell<Color>,
    scene: RefCell<Scene>,
    flow: Cell<Flow>,
    over: Cell<bool>,
}

type Request = Box<dyn FnOnce(&mut Host)>;

/// What a frame told the game besides its events.
#[derive(Copy, Clone)]
struct Now {
    time: Time,
    screen: Screen,
    mouse: Option<Vec2>,
    view: usize,
}

impl Game {
    fn now(&self) -> Now {
        self.0.now.get().expect("scripts run in frames")
    }

    fn frames(&self) -> usize {
        self.0.frames.get()
    }

    /// What each frame returns from now on. At first it is [`Flow::Continue`].
    fn flow(&self, flow: Flow) {
        self.0.flow.set(flow);
    }

    /// Fills the window from this frame on.
    fn paint(&self, color: Color) {
        self.0.color.set(color);
    }

    /// Shows a scene above that color from this frame on.
    fn show(&self, scene: Scene) {
        self.0.scene.replace(scene);
    }

    /// Asks the system for something in this frame.
    fn ask(&self, request: impl FnOnce(&mut Host) + 'static) {
        self.0.requests.borrow_mut().push(Box::new(request));
    }

    /// Events the script has not asked for yet.
    fn events(&self) -> Vec<Event> {
        self.0.events.take()
    }

    /// Waits until `done`, which is asked in this frame and every one after it.
    #[track_caller]
    fn until(&self, mut done: impl FnMut() -> bool) -> impl Future<Output = ()> {
        wait_for(&Location::caller().to_string());
        poll_fn(move |_| match done() {
            true => Poll::Ready(()),
            false => Poll::Pending,
        })
    }

    #[track_caller]
    fn next_frame(&self) -> impl Future<Output = ()> {
        let (state, now) = (self.0.clone(), self.frames());
        self.until(move || state.frames.get() > now)
    }

    /// Matches the next events in order, even across frames. A mismatch fails the scenario;
    /// any events after the match stay queued for the next assertion.
    #[track_caller]
    fn sees(&self, expected: &[Event]) -> impl Future<Output = ()> {
        let (state, expected) = (self.0.clone(), expected.to_vec());
        let (caller, mut known) = (Location::caller(), 0);
        self.until(move || {
            let mut events = state.events.borrow_mut();
            let count = events.len().min(expected.len());
            assert_eq!(events[..count], expected[..count], "at {caller}");
            if count > known {
                known = count;
                wait_for(&format!("{caller}, {:?}", &expected[count..]));
            }
            let complete = count == expected.len();
            if complete {
                events.drain(..count);
            }
            complete
        })
    }

    /// Leaves the script pending so only the host's close decision can end the game.
    /// Completing the script normally would return `Flow::Exit` and mask a missed close.
    async fn ends(&self) {
        self.0.over.set(true);
        pending().await
    }
}

const PLAIN: Modifiers = Modifiers {
    shift: false,
    control: false,
    alt: false,
    logo: false,
};

fn key(key: Key, pressed: bool, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        pressed,
        repeat: false,
        modifiers,
    }
}

/// A key that goes down, types `text` unless it is empty, and comes up.
fn tap(code: Key, modifiers: Modifiers, text: &str) -> Vec<Event> {
    let typed = (!text.is_empty()).then(|| Event::Text(text.to_owned()));
    let edges = [true, false].map(|down| key(code, down, modifiers));
    let [down, up] = edges;
    [Some(down), typed, Some(up)]
        .into_iter()
        .flatten()
        .collect()
}

fn mouse(button: MouseButton, phase: PointerPhase, x: f32, y: f32) -> Event {
    Event::Pointer(Pointer {
        id: PointerId::Mouse(button),
        phase,
        position: vec2(x, y),
    })
}
