//! What macOS and iOS share: a display link that runs frames and sleeps in between.
//!
//! Each system has one view that owns an [`Engine`]. Whatever happens is queued there and wakes
//! the link, so frames start with a display refresh and events between two refreshes share one.
#![allow(unsafe_code)]

use crate::gpu::metal::Metal;
use crate::host::{Game, Next, Runner, Start};
use crate::{Event, Graphics, Host, RunError, Screen, Waker};
use dispatch2::{DispatchQueue, MainThreadBound};
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::NSObject;
use objc2::{sel, DowncastTarget, MainThreadMarker, Message};
use objc2_foundation::{NSObjectNSDelayedPerforming, NSRunLoop, NSRunLoopCommonModes};
use objc2_quartz_core::{CACurrentMediaTime, CADisplayLink, CAMetalLayer};
use std::cell::{OnceCell, RefCell};
use std::ffi::c_void;
use std::sync::Arc;

/// The view a game lives in. It responds to `step:` and to `wake`.
pub(super) trait View: Message + DowncastTarget + AsRef<NSObject> {
    fn engine(&self) -> &Engine;

    /// The visible area. Only the engine knows about focus.
    fn screen(&self) -> Screen;

    /// Carries out what the game asked for during its frame.
    fn serve(&self, host: &mut Host);

    /// Ends the game.
    fn stop(&self, result: Result<(), RunError>);
}

#[derive(Default)]
pub(super) struct Engine {
    /// Taken out while the game draws. Whatever the system reports meanwhile waits.
    running: RefCell<Option<(Runner, Box<Game>)>>,
    events: RefCell<Vec<Event>>,
    link: OnceCell<Retained<CADisplayLink>>,
}

impl Engine {
    /// Loads the game. Frames begin with [`run`](Self::run).
    pub(super) fn load<V: View>(
        view: &Retained<V>,
        layer: Retained<CAMetalLayer>,
        start: Box<Start>,
    ) -> Result<(), RunError> {
        let backend = Metal::new(Some(layer)).map_err(|error| RunError::System(error.0))?;
        let mut graphics = Graphics::new(Box::new(backend));
        let game = start(&mut graphics).map_err(RunError::Start)?;
        let host = Host::new(waker(view.clone()), Retained::as_ptr(view) as *mut c_void);
        let runner = Runner::new(graphics, host, view.screen());
        view.engine().running.replace(Some((runner, game)));
        Ok(())
    }

    /// Lets `link` run a frame per refresh while there is something to draw.
    pub(super) fn run(&self, link: Retained<CADisplayLink>) {
        // SAFETY: The run loop is the main thread's own.
        unsafe { link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes) };
        let _ = self.link.set(link);
    }

    /// Queues an event for the next frame.
    pub(super) fn push(&self, event: Event) {
        self.events.borrow_mut().push(event);
        self.wake();
    }

    /// Runs a frame at the next refresh.
    pub(super) fn wake(&self) {
        if let Some(link) = self.link.get() {
            link.setPaused(false);
        }
    }

    /// Stops the refreshes unless something happened during the frame.
    fn rest(&self) {
        if let Some(link) = self.link.get() {
            link.setPaused(self.events.borrow().is_empty());
        }
    }

    /// Paints the next frame even if it looks the same.
    pub(super) fn invalidate(&self) {
        if let Some((runner, _)) = &mut *self.running.borrow_mut() {
            runner.graphics.invalidate_window();
        }
        self.wake();
    }

    /// Wait for Metal to finish rendering before revealing the macOS window.
    #[cfg(target_os = "macos")]
    pub(super) fn finish(&self) {
        if let Some((runner, _)) = &mut *self.running.borrow_mut() {
            runner.graphics.finish();
        }
    }

    /// Stop display callbacks before dropping the game and its graphics resources.
    #[cfg(target_os = "macos")]
    pub(super) fn end(&self) {
        if let Some(link) = self.link.get() {
            link.invalidate();
        }
        drop(self.running.take());
    }
}

/// Runs a frame now instead of at the next refresh.
pub(super) fn frame_now(view: &impl View) {
    frame(view, CACurrentMediaTime());
}

/// Runs a frame that will be visible at `time`, unless one is already under way.
pub(super) fn frame(view: &impl View, time: f64) {
    let engine = view.engine();
    let Some((mut runner, mut game)) = engine.running.take() else {
        return;
    };
    // The run loop drains its own pool only after system events, not after refreshes.
    let result = autoreleasepool(|_| {
        runner.events.append(&mut engine.events.borrow_mut());
        if runner.is_asleep() {
            return Ok(Next::Rest(None));
        }
        runner.screen = Screen {
            focused: runner.screen.focused,
            ..view.screen()
        };
        let (next, _) = runner.frame(time, &mut *game)?;
        view.serve(&mut runner.host);
        Ok(next)
    });
    engine.running.replace(Some((runner, game)));
    let timer: &NSObject = view.as_ref();
    // SAFETY: The view responds to `wake`, which takes nothing.
    unsafe { NSObject::cancelPreviousPerformRequestsWithTarget(timer) };
    match result {
        Ok(Next::Continue) => engine.wake(),
        Ok(Next::Rest(time)) => {
            engine.rest();
            if let Some(time) = time {
                let modes =
                    objc2_foundation::NSArray::from_slice(&[unsafe { NSRunLoopCommonModes }]);
                // SAFETY: As above.
                unsafe {
                    timer.performSelector_withObject_afterDelay_inModes(
                        sel!(wake),
                        None,
                        time.as_secs_f64(),
                        &modes,
                    );
                }
            }
        }
        Ok(Next::Exit) => {
            engine.rest();
            view.stop(Ok(()));
        }
        Err(error) => view.stop(Err(RunError::Graphics(error))),
    }
}

/// Wakes the view from any thread.
fn waker<V: View>(view: Retained<V>) -> Waker {
    let mtm = MainThreadMarker::new().expect("views live on the main thread");
    let view = Arc::new(MainThreadBound::new(view, mtm));
    Waker::new(move || {
        let view = Arc::clone(&view);
        DispatchQueue::main().exec_async(move || {
            if let Some(mtm) = MainThreadMarker::new() {
                view.get(mtm).engine().wake();
            }
        });
    })
}
