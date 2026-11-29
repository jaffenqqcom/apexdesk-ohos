//! EGL and OpenGL ES on the XComponent's native window.
//!
//! HarmonyOS hands a native module its drawing surface as an `OHNativeWindow`
//! (the pointer carried by the ability layer); EGL takes that pointer directly
//! as the native window of `eglCreateWindowSurface`, so no window-system
//! binding beyond EGL is needed.

use std::ffi::{CStr, c_char, c_void};

pub type EglInt = i32;
pub type EglBoolean = u32;
pub type EglEnum = u32;
pub type EglDisplay = *mut c_void;
pub type EglConfig = *mut c_void;
pub type EglSurface = *mut c_void;
pub type EglContext = *mut c_void;

const EGL_NONE: EglInt = 0x3038;
const EGL_RENDERABLE_TYPE: EglInt = 0x3040;
const EGL_OPENGL_ES3_BIT: EglInt = 0x0040;
const EGL_SURFACE_TYPE: EglInt = 0x3033;
const EGL_WINDOW_BIT: EglInt = 0x0004;
const EGL_RED_SIZE: EglInt = 0x3024;
const EGL_GREEN_SIZE: EglInt = 0x3023;
const EGL_BLUE_SIZE: EglInt = 0x3022;
const EGL_ALPHA_SIZE: EglInt = 0x3021;
const EGL_DEPTH_SIZE: EglInt = 0x3025;
const EGL_STENCIL_SIZE: EglInt = 0x3026;
const EGL_CONTEXT_CLIENT_VERSION: EglInt = 0x3098;
const EGL_OPENGL_ES_API: EglEnum = 0x30A0;
const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;
const EGL_DEFAULT_DISPLAY: *mut c_void = std::ptr::null_mut();

#[link(name = "EGL")]
unsafe extern "C" {
    fn eglGetDisplay(native_display: *mut c_void) -> EglDisplay;
    fn eglInitialize(display: EglDisplay, major: *mut EglInt, minor: *mut EglInt) -> EglBoolean;
    fn eglBindAPI(api: EglEnum) -> EglBoolean;
    fn eglChooseConfig(
        display: EglDisplay,
        attribs: *const EglInt,
        configs: *mut EglConfig,
        config_size: EglInt,
        num_config: *mut EglInt,
    ) -> EglBoolean;
    fn eglCreateWindowSurface(
        display: EglDisplay,
        config: EglConfig,
        native_window: *mut c_void,
        attribs: *const EglInt,
    ) -> EglSurface;
    fn eglCreateContext(
        display: EglDisplay,
        config: EglConfig,
        share: EglContext,
        attribs: *const EglInt,
    ) -> EglContext;
    fn eglMakeCurrent(
        display: EglDisplay,
        draw: EglSurface,
        read: EglSurface,
        context: EglContext,
    ) -> EglBoolean;
    fn eglSwapBuffers(display: EglDisplay, surface: EglSurface) -> EglBoolean;
    fn eglGetProcAddress(name: *const c_char) -> *mut c_void;
    fn eglDestroySurface(display: EglDisplay, surface: EglSurface) -> EglBoolean;
    fn eglDestroyContext(display: EglDisplay, context: EglContext) -> EglBoolean;
    fn eglTerminate(display: EglDisplay) -> EglBoolean;
    fn eglGetError() -> EglInt;
    fn eglQuerySurface(
        display: EglDisplay,
        surface: EglSurface,
        attribute: EglInt,
        value: *mut EglInt,
    ) -> EglBoolean;
}

#[link(name = "dl")]
unsafe extern "C" {
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

/// A current GL context drawing into the XComponent's window.
pub struct GlContext {
    display: EglDisplay,
    surface: EglSurface,
    context: EglContext,
}

impl GlContext {
    /// Creates the context for `native_window` (the pointer the ability layer
    /// carries inside `RawWindow`).
    pub fn new(native_window: *mut c_void) -> Result<Self, String> {
        if native_window.is_null() {
            return Err("the XComponent has no native window".to_owned());
        }
        // SAFETY: EGL's own calls; every argument is the value it expects and
        // every returned handle is checked before use.
        unsafe {
            let display = eglGetDisplay(EGL_DEFAULT_DISPLAY);
            if display.is_null() {
                return Err(format!("eglGetDisplay failed (0x{:04x})", eglGetError()));
            }
            let (mut major, mut minor) = (0, 0);
            if eglInitialize(display, &mut major, &mut minor) == 0 {
                return Err(format!("eglInitialize failed (0x{:04x})", eglGetError()));
            }
            let _ = eglBindAPI(EGL_OPENGL_ES_API);

            let attribs = [
                EGL_RENDERABLE_TYPE,
                EGL_OPENGL_ES3_BIT,
                EGL_SURFACE_TYPE,
                EGL_WINDOW_BIT,
                EGL_RED_SIZE,
                8,
                EGL_GREEN_SIZE,
                8,
                EGL_BLUE_SIZE,
                8,
                EGL_ALPHA_SIZE,
                8,
                EGL_DEPTH_SIZE,
                0,
                EGL_STENCIL_SIZE,
                8,
                EGL_NONE,
            ];
            let mut config: EglConfig = std::ptr::null_mut();
            let mut count = 0;
            if eglChooseConfig(display, attribs.as_ptr(), &mut config, 1, &mut count) == 0
                || count == 0
            {
                return Err(format!(
                    "eglChooseConfig found no ES3 window config (0x{:04x})",
                    eglGetError()
                ));
            }

            let surface =
                eglCreateWindowSurface(display, config, native_window, [EGL_NONE].as_ptr());
            if surface.is_null() {
                return Err(format!(
                    "eglCreateWindowSurface failed (0x{:04x})",
                    eglGetError()
                ));
            }

            let context = eglCreateContext(
                display,
                config,
                std::ptr::null_mut(),
                [EGL_CONTEXT_CLIENT_VERSION, 3, EGL_NONE].as_ptr(),
            );
            if context.is_null() {
                let _ = eglDestroySurface(display, surface);
                return Err(format!("eglCreateContext failed (0x{:04x})", eglGetError()));
            }
            if eglMakeCurrent(display, surface, surface, context) == 0 {
                let _ = eglDestroyContext(display, context);
                let _ = eglDestroySurface(display, surface);
                return Err(format!("eglMakeCurrent failed (0x{:04x})", eglGetError()));
            }

            let mut width = 0;
            let _ = eglQuerySurface(display, surface, 0x3057 /* EGL_WIDTH */, &mut width);

            Ok(Self {
                display,
                surface,
                context,
            })
        }
    }

    /// The GL entry points for `glow`: EGL's own lookup, falling back to the
    /// process-wide symbols (the core ES3 calls are not always exported through
    /// `eglGetProcAddress`).
    pub fn loader(name: &CStr) -> *const c_void {
        // SAFETY: both lookups take a NUL-terminated name and return the
        // symbol or null; the result is only handed to glow.
        unsafe {
            let p = eglGetProcAddress(name.as_ptr());
            if !p.is_null() {
                p as *const c_void
            } else {
                dlsym(RTLD_DEFAULT, name.as_ptr()) as *const c_void
            }
        }
    }

    pub fn swap_buffers(&self) {
        // SAFETY: both handles are this context's and still alive.
        unsafe {
            eglSwapBuffers(self.display, self.surface);
        }
    }

    /// The surface's size in pixels.
    pub fn size(&self) -> (u32, u32) {
        let (mut w, mut h) = (0, 0);
        // SAFETY: EGL_WIDTH/EGL_HEIGHT on a live surface.
        unsafe {
            let _ = eglQuerySurface(self.display, self.surface, 0x3057, &mut w);
            let _ = eglQuerySurface(self.display, self.surface, 0x3056, &mut h);
        }
        (w.max(0) as u32, h.max(0) as u32)
    }
}

impl Drop for GlContext {
    fn drop(&mut self) {
        // SAFETY: the handles belong to this context and are released once.
        unsafe {
            let _ = eglMakeCurrent(
                self.display,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            );
            let _ = eglDestroyContext(self.display, self.context);
            let _ = eglDestroySurface(self.display, self.surface);
            let _ = eglTerminate(self.display);
        }
    }
}
