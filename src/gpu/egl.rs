//! Creates OpenGL ES contexts, with a window or without one.
#![allow(unsafe_code)]

use super::BackendError;
use khronos_egl as egl;
use std::ffi::c_void;

type Egl = egl::DynamicInstance<egl::EGL1_5>;

/// Mesa's platform for contexts that belong to no window system.
#[cfg(feature = "testkit")]
const PLATFORM_SURFACELESS: egl::Enum = 0x31DD;
const PLATFORM_X11: egl::Enum = 0x31D5;

/// A current OpenGL ES 3 context. Everything happens on the thread that made it.
pub(crate) struct Context {
    egl: Egl,
    display: egl::Display,
    context: egl::Context,
    surface: Option<egl::Surface>,
}

/// An X11 window to draw on. Both ids must outlive the context.
#[derive(Copy, Clone)]
pub(crate) struct X11 {
    pub display: *mut c_void,
    pub window: u64,
    /// The visual the window was created with.
    pub visual: u64,
}

fn failed(what: &str) -> impl Fn(egl::Error) -> BackendError + '_ {
    move |error| BackendError(format!("{what}: {error}"))
}

impl Context {
    /// A context without a window. Falls back to Mesa's software renderer.
    #[cfg(feature = "testkit")]
    pub(crate) fn offscreen() -> Result<Self, BackendError> {
        // SAFETY: The surfaceless platform takes no native display.
        let display = |egl: &Egl| unsafe {
            let any = egl::DEFAULT_DISPLAY;
            egl.get_platform_display(PLATFORM_SURFACELESS, any, &[egl::ATTRIB_NONE])
                .ok()
                .or_else(|| egl.get_display(any))
        };
        Self::new(display, None)
    }

    pub(crate) fn window(x11: X11) -> Result<Self, BackendError> {
        // SAFETY: The caller keeps the X11 display open while the context lives.
        let display = |egl: &Egl| unsafe {
            egl.get_platform_display(PLATFORM_X11, x11.display, &[egl::ATTRIB_NONE])
                .ok()
        };
        Self::new(display, Some(x11))
    }

    fn new(
        display: impl Fn(&Egl) -> Option<egl::Display>,
        x11: Option<X11>,
    ) -> Result<Self, BackendError> {
        // SAFETY: Loading the system's EGL runs its trusted initializers.
        let egl = unsafe { Egl::load_required() }
            .map_err(|error| BackendError(format!("libEGL 1.5 is not available: {error}")))?;
        let display =
            display(&egl).ok_or_else(|| BackendError(String::from("EGL offers no display")))?;
        egl.initialize(display).map_err(failed("EGL display"))?;
        egl.bind_api(egl::OPENGL_ES_API)
            .map_err(failed("OpenGL ES"))?;
        let surface_type = if x11.is_some() { egl::WINDOW_BIT } else { 0 };
        let wanted = [
            egl::SURFACE_TYPE,
            surface_type,
            egl::RENDERABLE_TYPE,
            egl::OPENGL_ES3_BIT,
            egl::RED_SIZE,
            8,
            egl::GREEN_SIZE,
            8,
            egl::BLUE_SIZE,
            8,
            egl::NONE,
        ];
        let mut configs = Vec::with_capacity(256);
        egl.choose_config(display, &wanted, &mut configs)
            .map_err(failed("EGL configurations"))?;
        let fits = |config: &egl::Config| {
            x11.is_none_or(|x11| {
                egl.get_config_attrib(display, *config, egl::NATIVE_VISUAL_ID)
                    .is_ok_and(|visual| visual as u64 == x11.visual)
            })
        };
        let config = configs.into_iter().find(fits).ok_or_else(|| {
            BackendError(String::from("no EGL configuration for OpenGL ES 3 fits"))
        })?;
        let version = [egl::CONTEXT_MAJOR_VERSION, 3, egl::NONE];
        let context = egl
            .create_context(display, config, None, &version)
            .map_err(failed("OpenGL ES 3 context"))?;
        let surface = match x11 {
            None => None,
            Some(x11) => Some(
                // SAFETY: The caller guarantees a live window with this visual.
                unsafe {
                    egl.create_window_surface(
                        display,
                        config,
                        x11.window as egl::NativeWindowType,
                        None,
                    )
                }
                .map_err(failed("window surface"))?,
            ),
        };
        egl.make_current(display, surface, surface, Some(context))
            .map_err(failed("making the context current"))?;
        if surface.is_some() {
            // Without it the driver's default applies, which is the same on every known one.
            let _ = egl.swap_interval(display, 1);
        }
        Ok(Self {
            egl,
            display,
            context,
            surface,
        })
    }

    pub(crate) fn has_window(&self) -> bool {
        self.surface.is_some()
    }

    /// Address of a GL function, or null.
    pub(crate) fn function(&self, name: &str) -> *const c_void {
        self.egl
            .get_proc_address(name)
            .map_or(std::ptr::null(), |function| function as *const c_void)
    }

    /// Shows what was drawn on the window. Waits for the display when it is behind.
    pub(crate) fn present(&self) {
        if let Some(surface) = self.surface {
            // Fails only once the window is gone, when there is nobody left to show it to.
            let _ = self.egl.swap_buffers(self.display, surface);
        }
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // Failures leave the objects to the end of the process.
        let _ = self.egl.make_current(self.display, None, None, None);
        if let Some(surface) = self.surface {
            let _ = self.egl.destroy_surface(self.display, surface);
        }
        let _ = self.egl.destroy_context(self.display, self.context);
    }
}
