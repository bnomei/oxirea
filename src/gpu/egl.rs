//! Creates OpenGL ES contexts, with a window or without one.
#![allow(unsafe_code)]

use super::BackendError;
use khronos_egl as egl;
use std::ffi::c_void;
use std::fmt;

type Egl = egl::DynamicInstance<egl::EGL1_5>;

/// Mesa's platform for contexts that belong to no window system.
#[cfg(feature = "testkit")]
const PLATFORM_SURFACELESS: egl::Enum = 0x31DD;
const PLATFORM_X11: egl::Enum = 0x31D5;

/// OpenGL ES 3 context that must stay current on its creating thread.
/// Construction replaces the thread's current context. `Drop` unbinds it without restoring
/// the previous one, so use only one renderer at a time per thread, even offscreen.
pub(crate) struct Context {
    context: egl::Context,
    surface: Option<egl::Surface>,
    /// Dropped last.
    display: Display,
}

/// EGL's connection to a window system.
struct Display {
    egl: Egl,
    id: egl::Display,
    /// Only window contexts terminate their display. Offscreen contexts share a display.
    owned: bool,
}

/// An X11 window to draw on. Both ids must outlive the context.
#[derive(Copy, Clone)]
pub(crate) struct X11 {
    pub display: *mut c_void,
    pub window: u64,
    /// The visual the window was created with.
    pub visual: u64,
}

fn failed<E: fmt::Display>(what: &str) -> impl Fn(E) -> BackendError + '_ {
    move |error| BackendError(format!("{what}: {error}"))
}

impl Context {
    /// Tries Mesa's surfaceless platform, then the default EGL display.
    /// Either display must support making the context current without a surface.
    #[cfg(feature = "testkit")]
    pub(crate) fn offscreen() -> Result<Self, BackendError> {
        // SAFETY: The surfaceless platform takes no native display.
        let display = |egl: &Egl| unsafe {
            let any = egl::DEFAULT_DISPLAY;
            egl.get_platform_display(PLATFORM_SURFACELESS, any, &[egl::ATTRIB_NONE])
                .ok()
                .or_else(|| egl.get_display(any))
        };
        Self::new(&display, None)
    }

    /// Matches EGL's configuration to the existing X11 visual. EGL owns the surface,
    /// not the native window or its display connection.
    pub(crate) fn window(x11: X11) -> Result<Self, BackendError> {
        // SAFETY: The caller keeps the X11 display open while the context lives.
        let display = |egl: &Egl| unsafe {
            egl.get_platform_display(PLATFORM_X11, x11.display, &[egl::ATTRIB_NONE])
                .ok()
        };
        Self::new(&display, Some(x11))
    }

    fn new(
        display: &dyn Fn(&Egl) -> Option<egl::Display>,
        x11: Option<X11>,
    ) -> Result<Self, BackendError> {
        // SAFETY: Loading the system's EGL runs its trusted initializers.
        let egl = unsafe { Egl::load_required() }.map_err(failed("libEGL 1.5 is not available"))?;
        let id =
            display(&egl).ok_or_else(|| BackendError(String::from("EGL offers no display")))?;
        egl.initialize(id).map_err(failed("EGL display"))?;
        let owned = x11.is_some();
        let display = Display { egl, id, owned };
        let egl = &display.egl;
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
        egl.choose_config(id, &wanted, &mut configs)
            .map_err(failed("EGL configurations"))?;
        let fits = |config: &egl::Config| {
            x11.is_none_or(|x11| {
                egl.get_config_attrib(id, *config, egl::NATIVE_VISUAL_ID)
                    .is_ok_and(|visual| visual as u64 == x11.visual)
            })
        };
        let config = configs.into_iter().find(fits).ok_or_else(|| {
            BackendError(String::from("no EGL configuration for OpenGL ES 3 fits"))
        })?;
        let version = [egl::CONTEXT_MAJOR_VERSION, 3, egl::NONE];
        let context = egl
            .create_context(id, config, None, &version)
            .map_err(failed("OpenGL ES 3 context"))?;
        let surface = match x11 {
            None => None,
            Some(x11) => Some(
                // SAFETY: The caller guarantees a live window with this visual.
                unsafe {
                    egl.create_window_surface(id, config, x11.window as egl::NativeWindowType, None)
                }
                .map_err(failed("window surface"))?,
            ),
        };
        egl.make_current(id, surface, surface, Some(context))
            .map_err(failed("making the context current"))?;
        if surface.is_some() {
            // Keep the driver's default if it rejects the requested swap interval.
            let _ = egl.swap_interval(id, 1);
        }
        Ok(Self {
            context,
            surface,
            display,
        })
    }

    pub(crate) fn has_window(&self) -> bool {
        self.surface.is_some()
    }

    /// Address of a GL function, or null.
    pub(crate) fn function(&self, name: &str) -> *const c_void {
        self.display
            .egl
            .get_proc_address(name)
            .map_or(std::ptr::null(), |function| function as *const c_void)
    }

    /// Swaps window buffers. The driver may block until the next refresh.
    pub(crate) fn present(&self) {
        let Display { egl, id, .. } = &self.display;
        // Swapping can fail during window teardown.
        let _ = self.surface.map(|surface| egl.swap_buffers(*id, surface));
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        // Failures leave the objects to the end of the process.
        let Display { egl, id, .. } = &self.display;
        let _ = egl.make_current(*id, None, None, None);
        if let Some(surface) = self.surface {
            let _ = egl.destroy_surface(*id, surface);
        }
        let _ = egl.destroy_context(*id, self.context);
    }
}

impl Drop for Display {
    fn drop(&mut self) {
        // EGL knows a display by its address, which the next window's connection may reuse.
        if self.owned {
            let _ = self.egl.terminate(self.id);
        }
    }
}
