//! Frame scheduling for macOS and iOS. The view queues input and wakes its display link
//! so the next frame handles all events since the previous refresh.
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

/// Native game views must implement the `step:` and `wake` selectors.
pub(super) trait View: Message + DowncastTarget + AsRef<NSObject> {
    fn engine(&self) -> &Engine;

    /// Current geometry. The runner tracks focus separately through events.
    fn screen(&self) -> Screen;

    /// Applies pending host requests after the frame callback returns.
    fn serve(&self, host: &mut Host);

    fn stop(&self, result: Result<(), RunError>);
}

/// Main-thread state owned by the game view. The host only borrows the native view pointer,
/// but its waker and the display link retain the view. macOS breaks both cycles on shutdown.
#[derive(Default)]
pub(super) struct Engine {
    /// Empty during the callback to prevent reentrant frames. Events can still queue.
    running: RefCell<Option<(Runner, Box<Game>)>>,
    events: RefCell<Vec<Event>>,
    link: OnceCell<Retained<CADisplayLink>>,
}

impl Engine {
    /// Installs the runner and game before [`run`](Self::run) schedules display callbacks.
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

    /// Pause only if no events arrived during the callback.
    fn rest(&self) {
        if let Some(link) = self.link.get() {
            link.setPaused(self.events.borrow().is_empty());
        }
    }

    /// Force a repaint after the window loses its contents.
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

/// Runs a frame at the display link's target timestamp or the time of an immediate request.
/// A nested request leaves its events queued rather than reentering the game.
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
    // An event can wake the view before a timed rest expires. The new decision supersedes
    // the old timer, even if the game now wants to sleep indefinitely.
    // SAFETY: This runs on the main thread where the view's delayed requests were scheduled.
    unsafe { NSObject::cancelPreviousPerformRequestsWithTarget(timer) };
    match result {
        Ok(Next::Continue) => engine.wake(),
        Ok(Next::Rest(time)) => {
            engine.rest();
            if let Some(time) = time {
                // SAFETY: Foundation exports this immutable run loop mode.
                let modes =
                    objc2_foundation::NSArray::from_slice(&[unsafe { NSRunLoopCommonModes }]);
                // SAFETY: Both game views implement the no-argument `wake` selector.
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

/// Workers may retain a wake handle, but only the main queue accesses the view.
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
