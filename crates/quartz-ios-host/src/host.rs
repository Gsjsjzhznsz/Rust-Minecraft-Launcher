use crate::abi::HostError;
use crate::spec::LaunchSpec;
use serde::Deserialize;
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};
use std::path::PathBuf;

#[derive(Debug, Deserialize)]
pub struct PlanDto {
    pub jvm_args: Vec<String>,
    pub classpath: Vec<String>,
    pub main_class: String,
    pub game_args: Vec<String>,
    pub working_dir: String,
    pub natives_dir: String,
    pub log_file: Option<String>,
}

pub fn spec_from_plan(
    plan: PlanDto,
    jre_root: PathBuf,
    bundle_path: PathBuf,
    executable_name: String,
    screen: (u32, u32),
) -> Result<LaunchSpec, HostError> {
    let jli_path = {
        let a = jre_root.join("lib/libjli.dylib");
        let b = jre_root.join("jli/libjli.dylib");
        if a.is_file() {
            a
        } else {
            b
        }
    };
    let spec = LaunchSpec {
        jre_root,
        jli_path,
        classpath: plan.classpath.into_iter().map(PathBuf::from).collect(),
        main_class: plan.main_class,
        game_args: plan.game_args,
        jvm_args: plan.jvm_args,
        working_dir: PathBuf::from(plan.working_dir),
        natives_dir: PathBuf::from(plan.natives_dir),
        log_file: plan.log_file.map(PathBuf::from),
        bundle_path,
        executable_name,
        screen_w: screen.0,
        screen_h: screen.1,
    };
    spec.validate()?;
    Ok(spec)
}

fn write_err(out: *mut c_char, len: c_int, msg: &str) {
    if out.is_null() || len <= 1 {
        return;
    }
    let bytes = msg.as_bytes();
    let n = bytes.len().min(len as usize - 1);
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr() as *const c_char, out, n);
        *out.add(n) = 0;
    }
}

/// C ABI used by the thin ObjC launch shim.  It does not create a Surface;
/// the ObjC layer must create/register CAMetalLayer before calling this.
///
/// Returns 0 when the spec is valid, negative on error.  Error text is written
/// to `out` (NUL terminated) when provided.
///
/// # Safety
/// Every pointer must be valid for reads; `out` must be writable for `out_len`
/// bytes.  Strings must be NUL terminated.
#[no_mangle]
pub unsafe extern "C" fn quartz_ios_host_validate(
    plan_json: *const c_char,
    jre_root: *const c_char,
    bundle_path: *const c_char,
    executable_name: *const c_char,
    out: *mut c_char,
    out_len: c_int,
) -> c_int {
    if plan_json.is_null()
        || jre_root.is_null()
        || bundle_path.is_null()
        || executable_name.is_null()
    {
        write_err(out, out_len, "null argument");
        return -1;
    }
    let plan_s = unsafe { CStr::from_ptr(plan_json) }.to_string_lossy();
    let jre_s = unsafe { CStr::from_ptr(jre_root) }.to_string_lossy();
    let bundle_s = unsafe { CStr::from_ptr(bundle_path) }.to_string_lossy();
    let exe_s = unsafe { CStr::from_ptr(executable_name) }.to_string_lossy();
    let plan: PlanDto = match serde_json::from_str(&plan_s) {
        Ok(p) => p,
        Err(e) => {
            write_err(out, out_len, &format!("plan_json: {e}"));
            return -2;
        }
    };
    match spec_from_plan(
        plan,
        PathBuf::from(jre_s.as_ref()),
        PathBuf::from(bundle_s.as_ref()),
        exe_s.into_owned(),
        (1280, 720),
    ) {
        Ok(_) => 0,
        Err(e) => {
            write_err(out, out_len, &e.to_string());
            -3
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bad_json_is_error() {
        let mut out = [0i8; 128];
        let rc = unsafe {
            quartz_ios_host_validate(
                c"{bad".as_ptr(),
                c"/jre".as_ptr(),
                c"/app".as_ptr(),
                c"Quartz".as_ptr(),
                out.as_mut_ptr(),
                out.len() as c_int,
            )
        };
        assert_eq!(rc, -2);
        assert!(out[0] != 0);
    }
}
