//! The browser owns the event loop. `web.js` schedules frames and forwards canvas events.

use super::Mouse;
use crate::gpu::gl::Gl;
use crate::gpu::BackendError;
use crate::host::{Game, Next, Runner, Start};
use crate::{
    vec2, Config, Event, Graphics, Host, Key, Modifiers, MouseButton, Pointer, PointerId,
    PointerPhase, Rect, RunError, Screen, Vec2, Waker,
};
use wasm_bindgen::prelude::*;
use web_sys::WebGl2RenderingContext;

#[wasm_bindgen(module = "/src/platform/web.js")]
extern "C" {
    fn context() -> Option<WebGl2RenderingContext>;
    fn launch(gl: WebGl2RenderingContext, game: WebGame, title: &str, width: f32, height: f32);
    fn wake();
    fn resize(width: f32, height: f32);
    fn clipboard(copy: Option<String>, paste: bool);
    fn report(message: &str);
}

fn webgl() -> Result<WebGl2RenderingContext, BackendError> {
    context().ok_or_else(|| BackendError("This game requires WebGL 2.".into()))
}

#[cfg(feature = "testkit")]
pub(crate) fn offscreen() -> Result<Box<dyn crate::gpu::Backend>, BackendError> {
    Ok(Box::new(Gl::new(webgl()?)?))
}

pub(crate) fn run(config: Config, start: Box<Start>) -> Result<(), RunError> {
    // A Wasm binary has no stderr for errors returned from main.
    let result = open(config, start);
    if let Err(error) = &result {
        report(&error.to_string());
    }
    result
}

fn open(config: Config, start: Box<Start>) -> Result<(), RunError> {
    let system = |error: BackendError| RunError::System(error.0);
    let gl = webgl().map_err(system)?;
    let mut graphics = Graphics::new(Box::new(Gl::new(gl.clone()).map_err(system)?));
    let game = start(&mut graphics).map_err(RunError::Start)?;
    let host = Host::new(Waker::new(wake), std::ptr::null_mut());
    let screen = Screen {
        size: config.size,
        scale: 1.0,
        safe_area: Rect::from_origin_size(Vec2::ZERO, config.size),
        focused: false,
    };
    let app = WebGame {
        runner: Runner::new(graphics, host, screen),
        game,
        mouse: Mouse::default(),
    };
    launch(gl, app, &config.title, config.size.x, config.size.y);
    Ok(())
}

#[wasm_bindgen]
pub struct WebGame {
    runner: Runner,
    game: Box<Game>,
    mouse: Mouse,
}

#[wasm_bindgen]
impl WebGame {
    pub fn resized(&mut self, width: u32, height: u32, scale: f32) {
        let size = vec2(width as f32, height as f32) / scale;
        self.runner.screen.size = size;
        self.runner.screen.scale = scale;
        self.runner.screen.safe_area = Rect::from_origin_size(Vec2::ZERO, size);
        self.runner.graphics.invalidate_window();
    }

    /// Milliseconds until the next frame, infinity for input only, or undefined on exit.
    pub fn frame(&mut self, now: f64) -> Result<Option<f64>, JsError> {
        let runner = &mut self.runner;
        if runner.is_asleep() {
            return Ok(Some(f64::INFINITY));
        }
        let (next, _) = runner.frame(now / 1000.0, &mut *self.game)?;
        let host = &mut runner.host;
        if let Some(size) = host.resize.take() {
            resize(size.x, size.y);
        }
        if host.copied.is_some() || host.paste {
            clipboard(host.copied.take(), std::mem::take(&mut host.paste));
        }
        Ok(match next {
            Next::Continue => Some(0.0),
            Next::Rest(Some(delay)) => Some(delay.as_secs_f64() * 1000.0),
            Next::Rest(None) => Some(f64::INFINITY),
            Next::Exit => None,
        })
    }

    pub fn focused(&mut self, focused: bool) {
        if !focused {
            self.mouse.release();
        }
        self.runner.events.push(Event::Focused(focused));
    }

    pub fn visible(&mut self, visible: bool) {
        self.runner.events.push(if visible {
            Event::Resumed
        } else {
            self.mouse.release();
            Event::Suspended
        });
    }

    pub fn pasted(&mut self, text: Option<String>) {
        self.runner.events.push(Event::Pasted(text));
    }

    pub fn key(&mut self, code: &str, down: bool, repeat: bool, modifiers: u8, text: &str) {
        if let Some(key) = Key::named(code) {
            self.runner.events.push(Event::Key {
                key,
                pressed: down,
                repeat,
                modifiers: Modifiers {
                    shift: modifiers & 1 != 0,
                    control: modifiers & 2 != 0,
                    alt: modifiers & 4 != 0,
                    logo: modifiers & 8 != 0,
                },
            });
        }
        if !text.is_empty() {
            self.runner.events.push(Event::Text(text.to_owned()));
        }
    }

    pub fn scroll(&mut self, x: f32, y: f32, dx: f32, dy: f32) {
        self.runner.events.push(Event::Scroll {
            position: vec2(x, y),
            delta: vec2(dx, dy),
        });
    }

    pub fn pointer(&mut self, kind: &str, touch: Option<u32>, buttons: u16, x: f32, y: f32) {
        let events = &mut self.runner.events;
        let position = vec2(x, y);
        if let Some(id) = touch {
            let phase = match kind {
                "pointerdown" => PointerPhase::Down,
                "pointermove" => PointerPhase::Move,
                "pointerup" => PointerPhase::Up,
                "pointercancel" => PointerPhase::Cancel,
                _ => return,
            };
            events.push(Event::Pointer(Pointer {
                id: PointerId::Touch(id.into()),
                phase,
                position,
            }));
        } else if kind == "pointerleave" {
            self.mouse.left(events);
        } else if kind == "pointercancel" {
            for &button in &self.mouse.pressed {
                events.push(self.mouse.event(button, PointerPhase::Cancel));
            }
            self.mouse.release();
        } else {
            // Pressing another button during a drag arrives as pointermove.
            for (mask, button) in [
                (1, MouseButton::Left),
                (2, MouseButton::Right),
                (4, MouseButton::Middle),
            ] {
                self.mouse
                    .button(button, buttons & mask != 0, position, events);
            }
            if kind == "pointermove" {
                self.mouse.moved(position, events);
            }
        }
    }
}
