//! Raw libjli loader/invoker. No ObjC, no JVM runtime assumptions.
//!
//! `JLI_Launch` is a C ABI entry point.  The ObjC host still owns the app
//! `main` re-entry hook and the "only one JVM per process" rule.
use crate::abi::HostError;
use crate::spec::LaunchSpec;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::path::Path;

type JliLaunchFn = unsafe extern "C" fn(
    c_int,
    *mut *mut c_char,
    c_int,
    *mut *mut c_char,
    c_int,
    *mut *mut c_char,
    c_int,
    c_int,
    c_int,
    c_int,
    c_int,
    c_int,
    c_int,
    c_int,
    c_int,
) -> c_int;

pub struct JliLauncher {
    handle: *mut c_void,
    launch: JliLaunchFn,
}

impl JliLauncher {
    pub fn open(path: &Path) -> Result<Self, HostError> {
        let cpath = CString::new(path.to_string_lossy().as_bytes())
            .map_err(|_| HostError::Jli("libjli path contains NUL".into()))?;
        let handle = unsafe { libc::dlopen(cpath.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL) };
        if handle.is_null() {
            let err = unsafe {
                let p = libc::dlerror();
                if p.is_null() {
                    "unknown dlopen error".into()
                } else {
                    CStr::from_ptr(p).to_string_lossy().into_owned()
                }
            };
            return Err(HostError::Jli(format!("dlopen {}: {err}", path.display())));
        }
        let sym = unsafe { libc::dlsym(handle, b"JLI_Launch\0".as_ptr() as *const c_char) };
        if sym.is_null() {
            unsafe { libc::dlclose(handle) };
            return Err(HostError::Jli("JLI_Launch symbol missing".into()));
        }
        Ok(Self {
            handle,
            launch: unsafe { std::mem::transmute::<*mut c_void, JliLaunchFn>(sym) },
        })
    }

    /// Invoke JLI_Launch.  Caller must run this on the dedicated launch
    /// thread and must have installed the app-main re-entry hook first.
    pub fn launch(&self, spec: &LaunchSpec) -> Result<c_int, HostError> {
        let args = spec.argv()?;
        let mut owned: Vec<CString> = Vec::with_capacity(args.len());
        for a in &args {
            owned.push(
                CString::new(a.as_bytes())
                    .map_err(|_| HostError::Jli("argument contains NUL".into()))?,
            );
        }
        let mut ptrs: Vec<*mut c_char> = owned
            .iter_mut()
            .map(|s| s.as_ptr() as *mut c_char)
            .collect();
        let argc = ptrs.len() as c_int;
        let rc = unsafe {
            (self.launch)(
                argc,
                ptrs.as_mut_ptr(),
                0,
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
            )
        };
        Ok(rc)
    }
}

impl Drop for JliLauncher {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe { libc::dlclose(self.handle) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_libjli_is_error() {
        let e = JliLauncher::open(Path::new("/definitely/missing/libjli.dylib"));
        assert!(e.is_err());
    }
}
