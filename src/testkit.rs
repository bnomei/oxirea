//! Drives a game's frame callback with scripted input and a test-controlled clock.
//!
//! Enable `testkit` under `[dev-dependencies]`. Use [`Stage::blind`] to test state transitions
//! without rendering or [`Stage::new`] to check pixels with the platform graphics backend.

use crate::gpu::blind::Blind;
use crate::host::{Next, Runner};
use crate::{
    platform, Event, Filter, Flow, Frame, Graphics, GraphicsError, Host, Image, MouseButton,
    Pointer, PointerId, PointerPhase, Rect, Screen, Waker,
};
use glam::Vec2;

/// A headless host that runs one callback per [`Stage::frame`] call.
///
/// Queue events before the frame that should receive them. For zone-based gestures, run an
/// initial frame to register hit areas before sending the first press. The stage never
/// schedules a callback itself, even when the game calls [`Waker::wake`].
///
/// There is no system clipboard or window manager. Inspect [`Stage::copied`], send
/// [`Event::Pasted`] yourself and change [`Stage::screen`] to simulate a resize.
///
/// # Examples
///
/// ```
/// use oxirea::{prelude::*, testkit::Stage};
///
/// let mut score = 0;
/// let (mut scene, mut touch) = (Scene::default(), Touch::default());
/// let mut game = |frame: &mut Frame<'_>| {
///     touch.update(frame.input, frame.time);
///     score += u32::from(touch.tapped("coin"));
///     touch.consume();
///     scene.clear();
///     scene.zone("coin", Rect::new(10.0, 10.0, 40.0, 40.0));
///     let camera = frame.screen.camera();
///     touch.draw(&mut frame.graphics.window(Color::BLACK), &scene, camera);
///     Flow::Wait
/// };
///
/// let mut stage = Stage::blind(320.0, 200.0);
/// stage.frame(1.0 / 60.0, &mut game); // The first frame shows what can be tapped.
/// stage.tap((30.0, 30.0));
/// stage.frame(1.0 / 60.0, &mut game);
/// assert_eq!(score, 1);
/// ```
pub struct Stage {
    runner: Runner,
    now: f64,
    /// Offscreen substitute for the window. Blind stages have no render target.
    target: Option<crate::Target>,
    painted: bool,
}

impl Stage {
    /// Creates an offscreen stage for pixel tests. Linux can use Mesa software rendering.
    ///
    /// # Errors
    ///
    /// Returns an error if graphics are unavailable or the offscreen target cannot be
    /// created at the requested size.
    pub fn new(width: f32, height: f32) -> Result<Self, GraphicsError> {
        let mut stage = Self::with(Graphics::new(platform::offscreen()?), width, height);
        stage.fit()?;
        Ok(stage)
    }

    /// A stage that draws nothing, for testing rules on any machine.
    pub fn blind(width: f32, height: f32) -> Self {
        Self::with(Graphics::new(Box::new(Blind)), width, height)
    }

    fn with(graphics: Graphics, width: f32, height: f32) -> Self {
        let size = Vec2::new(width, height);
        let screen = Screen {
            size,
            scale: 1.0,
            safe_area: Rect::from_origin_size(Vec2::ZERO, size),
            focused: true,
        };
        let host = Host::new(Waker::new(|| {}), std::ptr::null_mut());
        Self {
            runner: Runner::new(graphics, host, screen),
            now: 0.0,
            target: None,
            painted: false,
        }
    }

    /// The simulated screen starts focused at one pixel per point with no safe area insets.
    /// Changing the size here does not update the safe area. To simulate focus loss and
    /// release held input, send [`Event::Focused`] instead of editing the flag directly.
    pub fn screen(&mut self) -> &mut Screen {
        &mut self.runner.screen
    }

    /// Access to the game's graphics resources before or between frames.
    pub fn graphics(&mut self) -> &mut Graphics {
        &mut self.runner.graphics
    }

    /// Queues an event for the next frame.
    pub fn send(&mut self, event: Event) -> &mut Self {
        self.runner.events.push(event);
        self
    }

    /// Queues a finger that goes down and up again before the next frame.
    pub fn tap(&mut self, at: impl Into<Vec2>) -> &mut Self {
        let at = at.into();
        self.finger(PointerPhase::Down, at)
            .finger(PointerPhase::Up, at)
    }

    /// Queues one step of the same finger as [`Stage::tap`], with ID `Touch(1)`.
    /// Use [`Stage::send`] with distinct pointer IDs for simultaneous touches.
    pub fn finger(&mut self, phase: PointerPhase, at: impl Into<Vec2>) -> &mut Self {
        self.point(PointerId::Touch(1), phase, at.into())
    }

    /// Queues one step of the mouse with its primary button.
    pub fn mouse(&mut self, phase: PointerPhase, at: impl Into<Vec2>) -> &mut Self {
        self.point(PointerId::Mouse(MouseButton::Left), phase, at.into())
    }

    fn point(&mut self, id: PointerId, phase: PointerPhase, position: Vec2) -> &mut Self {
        self.send(Event::Pointer(Pointer {
            id,
            phase,
            position,
        }))
    }

    /// Advances the clock by `delta` seconds and runs one callback, even while suspended.
    /// The first call sets the time origin. Both fields of [`Time`](crate::Time) start at
    /// zero, and later frames use the same time step limits as a windowed game.
    ///
    /// Returns the effective [`Flow`]. An accepted close request forces [`Flow::Exit`].
    /// Otherwise, suspension turns non-exit requests into [`Flow::Wait`], and an incomplete
    /// render can turn a wait into [`Flow::Continue`]. The stage never sleeps or exits.
    ///
    /// # Panics
    ///
    /// Panics if the offscreen target cannot be resized or rendering fails.
    pub fn frame(&mut self, delta: f32, game: &mut dyn FnMut(&mut Frame<'_>) -> Flow) -> Flow {
        self.now += f64::from(delta);
        if self.target.is_some() {
            self.fit().expect("the stage's picture");
        }
        let result = self.runner.frame(self.now, game);
        let (next, painted) = result.expect("the graphics driver");
        self.painted = painted;
        match next {
            Next::Continue => Flow::Continue,
            Next::Rest(None) => Flow::Wait,
            Next::Rest(Some(time)) => Flow::WaitFor(time),
            Next::Exit => Flow::Exit,
        }
    }

    /// Whether the renderer submitted the window recording in the last frame.
    /// A blind stage reports the same decision without producing pixels.
    /// Targets and camera layers can repaint independently of the window.
    pub fn painted(&self) -> bool {
        self.painted
    }

    /// Waits until the GPU has painted the last frame, so a benchmark times all of it.
    pub fn finish(&mut self) {
        self.runner.graphics.finish();
    }

    /// The last text passed to [`Host::copy`], retained across frames.
    pub fn copied(&self) -> Option<&str> {
        self.runner.host.copied.as_deref()
    }

    /// Reads the simulated window's pixels back from the offscreen target.
    ///
    /// # Errors
    ///
    /// Returns an error on a [blind](Stage::blind) stage or when the driver fails.
    pub fn picture(&mut self) -> Result<Image, GraphicsError> {
        match self.target {
            Some(target) => self.runner.graphics.capture(target),
            None => Err(GraphicsError::Driver(String::from(
                "a blind stage has no pictures",
            ))),
        }
    }

    /// Keeps the picture as large as the screen.
    fn fit(&mut self) -> Result<(), GraphicsError> {
        let [width, height] = self.runner.screen.pixels();
        let graphics = &mut self.runner.graphics;
        let target = match &mut self.target {
            Some(target) if target.region().size().as_uvec2().to_array() == [width, height] => {
                return Ok(());
            }
            Some(target) => {
                graphics.resize_target(target, width, height)?;
                *target
            }
            none => *none.insert(graphics.create_target(width, height, Filter::Nearest)?),
        };
        graphics.paint_window_onto(target);
        Ok(())
    }
}
