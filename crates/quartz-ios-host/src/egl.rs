//! Renderer/EGL contract, moved out of the old `ios_bridge`.
//!
//! Prisma keeps every native in one `Frameworks/` directory; Quartz exposes
//! that directory as `<game_root>/renderers/<pack>/`.  Rust owns candidate
//! resolution, dlopen and the EGL function table.
use crate::abi::HostError;
use crate::renderer;
use std::ffi::{CStr, CString};
use std::os::raw::{c_int, c_void};
use std::path::{Path, PathBuf};

pub type EglDisplay = *mut c_void;
pub type EglConfig = *mut c_void;
pub type EglSurface = *mut c_void;
pub type EglContext = *mut c_void;
pub const EGL_DEFAULT_DISPLAY: EglDisplay = std::ptr::null_mut();
pub const EGL_NO_DISPLAY: EglDisplay = std::ptr::null_mut();
pub const EGL_NO_SURFACE: EglSurface = std::ptr::null_mut();
pub const EGL_NO_CONTEXT: EglContext = std::ptr::null_mut();
pub const EGL_TRUE: c_int = 1;
pub const EGL_OPENGL_ES_API: u32 = 0x30A0;
pub const EGL_SURFACE_TYPE: c_int = 0x3033;
pub const EGL_WINDOW_BIT: c_int = 0x0004;
pub const EGL_BLUE_SIZE: c_int = 0x3022;
pub const EGL_GREEN_SIZE: c_int = 0x3023;
pub const EGL_RED_SIZE: c_int = 0x3024;
pub const EGL_ALPHA_SIZE: c_int = 0x3021;
pub const EGL_DEPTH_SIZE: c_int = 0x3025;
pub const EGL_RENDERABLE_TYPE: c_int = 0x3040;
pub const EGL_OPENGL_ES2_BIT: c_int = 0x0004;
pub const EGL_NONE: c_int = 0x3038;
pub const EGL_CONTEXT_CLIENT_VERSION: c_int = 0x3098;

type FnGetDisplay = unsafe extern "C" fn(EglDisplay) -> EglDisplay;
type FnInitialize = unsafe extern "C" fn(EglDisplay, *mut c_int, *mut c_int) -> c_int;
type FnTerminate = unsafe extern "C" fn(EglDisplay) -> c_int;
type FnGetError = unsafe extern "C" fn() -> c_int;
type FnChooseConfig =
    unsafe extern "C" fn(EglDisplay, *const c_int, *mut EglConfig, c_int, *mut c_int) -> c_int;
type FnCreateWindowSurface =
    unsafe extern "C" fn(EglDisplay, EglConfig, *mut c_void, *const c_int) -> EglSurface;
type FnDestroySurface = unsafe extern "C" fn(EglDisplay, EglSurface) -> c_int;
type FnCreateContext =
    unsafe extern "C" fn(EglDisplay, EglConfig, EglContext, *const c_int) -> EglContext;
type FnDestroyContext = unsafe extern "C" fn(EglDisplay, EglContext) -> c_int;
type FnMakeCurrent = unsafe extern "C" fn(EglDisplay, EglSurface, EglSurface, EglContext) -> c_int;
type FnSwapBuffers = unsafe extern "C" fn(EglDisplay, EglSurface) -> c_int;

pub struct EglApi {
    _handle: *mut c_void,
    pub get_display: FnGetDisplay,
    pub initialize: FnInitialize,
    pub terminate: FnTerminate,
    pub get_error: FnGetError,
    pub choose_config: FnChooseConfig,
    pub create_window_surface: FnCreateWindowSurface,
    pub destroy_surface: FnDestroySurface,
    pub create_context: FnCreateContext,
    pub destroy_context: FnDestroyContext,
    pub make_current: FnMakeCurrent,
    pub swap_buffers: FnSwapBuffers,
}

unsafe fn sym(handle: *mut c_void, name: &str) -> Result<*mut c_void, HostError> {
    let c = CString::new(name).map_err(|_| HostError::Renderer("bad egl symbol".into()))?;
    let p = libc::dlsym(handle, c.as_ptr());
    if p.is_null() {
        Err(HostError::Renderer(format!("egl symbol missing: {name}")))
    } else {
        Ok(p)
    }
}

impl EglApi {
    pub fn open(path: &Path) -> Result<Self, HostError> {
        let c = CString::new(path.to_string_lossy().as_bytes())
            .map_err(|_| HostError::Renderer("egl path contains NUL".into()))?;
        let handle = unsafe { libc::dlopen(c.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        if handle.is_null() {
            let err = unsafe {
                let p = libc::dlerror();
                if p.is_null() {
                    "unknown".into()
                } else {
                    CStr::from_ptr(p).to_string_lossy().into_owned()
                }
            };
            return Err(HostError::Renderer(format!(
                "dlopen {}: {err}",
                path.display()
            )));
        }
        unsafe {
            Ok(Self {
                _handle: handle,
                get_display: std::mem::transmute::<*mut c_void, FnGetDisplay>(sym(
                    handle,
                    "eglGetDisplay",
                )?),
                initialize: std::mem::transmute::<*mut c_void, FnInitialize>(sym(
                    handle,
                    "eglInitialize",
                )?),
                terminate: std::mem::transmute::<*mut c_void, FnTerminate>(sym(
                    handle,
                    "eglTerminate",
                )?),
                get_error: std::mem::transmute::<*mut c_void, FnGetError>(sym(
                    handle,
                    "eglGetError",
                )?),
                choose_config: std::mem::transmute::<*mut c_void, FnChooseConfig>(sym(
                    handle,
                    "eglChooseConfig",
                )?),
                create_window_surface: std::mem::transmute::<*mut c_void, FnCreateWindowSurface>(
                    sym(handle, "eglCreateWindowSurface")?,
                ),
                destroy_surface: std::mem::transmute::<*mut c_void, FnDestroySurface>(sym(
                    handle,
                    "eglDestroySurface",
                )?),
                create_context: std::mem::transmute::<*mut c_void, FnCreateContext>(sym(
                    handle,
                    "eglCreateContext",
                )?),
                destroy_context: std::mem::transmute::<*mut c_void, FnDestroyContext>(sym(
                    handle,
                    "eglDestroyContext",
                )?),
                make_current: std::mem::transmute::<*mut c_void, FnMakeCurrent>(sym(
                    handle,
                    "eglMakeCurrent",
                )?),
                swap_buffers: std::mem::transmute::<*mut c_void, FnSwapBuffers>(sym(
                    handle,
                    "eglSwapBuffers",
                )?),
            })
        }
    }
}

impl Drop for EglApi {
    fn drop(&mut self) {
        if !self._handle.is_null() {
            unsafe { libc::dlclose(self._handle) };
        }
    }
}

pub struct Renderer {
    pub api: EglApi,
    pub dylib: PathBuf,
}

impl Renderer {
    pub fn load(game_root: &Path, pack_id: &str) -> Result<Self, HostError> {
        let dylib = renderer::resolve_existing(game_root, pack_id)?;
        let api = EglApi::open(&dylib)?;
        Ok(Self { api, dylib })
    }

    pub fn initialize(&self) -> Result<EglDisplay, HostError> {
        let d = unsafe { (self.api.get_display)(EGL_DEFAULT_DISPLAY) };
        if d == EGL_NO_DISPLAY {
            return Err(HostError::Renderer(
                "eglGetDisplay returned NO_DISPLAY".into(),
            ));
        }
        let mut major = 0;
        let mut minor = 0;
        if unsafe { (self.api.initialize)(d, &mut major, &mut minor) } != EGL_TRUE {
            let e = unsafe { (self.api.get_error)() };
            return Err(HostError::Renderer(format!("eglInitialize failed: {e:#x}")));
        }
        Ok(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn constants_are_khronos() {
        assert_eq!(EGL_NONE, 0x3038);
        assert_eq!(EGL_OPENGL_ES_API, 0x30A0);
        assert_eq!(EGL_WINDOW_BIT, 0x0004);
    }
    #[test]
    fn missing_renderer_is_clean_error() {
        let e = Renderer::load(Path::new("/definitely/missing"), "ios-mobilegl-moltenvk");
        assert!(e.is_err());
    }
}
