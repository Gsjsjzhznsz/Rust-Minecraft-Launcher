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
    #[serde(default)]
    pub verbose: bool,
}

pub fn spec_from_plan(
    plan: PlanDto,
    jre_root: PathBuf,
    bundle_path: PathBuf,
    executable_name: String,
    screen: (u32, u32),
) -> Result<LaunchSpec, HostError> {
    let jli_path = [
        "lib/libjli.dylib",
        "lib/jli/libjli.dylib",
        "jre/lib/jli/libjli.dylib",
        "jre/lib/libjli.dylib",
        "jli/libjli.dylib",
    ]
    .iter()
    .map(|rel| jre_root.join(rel))
    .find(|cand| cand.is_file())
    .unwrap_or_else(|| jre_root.join("lib/libjli.dylib"));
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

// ---------------------------------------------------------------------------
// Rust-owned JLI launch path (Prisma JavaLauncher equivalent).
// ---------------------------------------------------------------------------

use crate::jli::JliLauncher;
use std::ffi::{c_void, CString};
use std::sync::atomic::{AtomicUsize, Ordering};

static JLI_PTR: AtomicUsize = AtomicUsize::new(0);

fn set_env(k: &str, v: &str) {
    if let (Ok(k), Ok(v)) = (CString::new(k), CString::new(v)) {
        unsafe {
            libc::setenv(k.as_ptr(), v.as_ptr(), 1);
        }
    }
}

fn install_jlihook(bundle: &std::path::Path, jli_ptr: usize) {
    let path = bundle.join("libquartzjlihook.dylib");
    let Ok(cpath) = CString::new(path.to_string_lossy().as_bytes()) else {
        return;
    };
    unsafe {
        let h = libc::dlopen(cpath.as_ptr(), libc::RTLD_GLOBAL | libc::RTLD_NOW);
        if h.is_null() {
            return;
        }
        let sym = libc::dlsym(h, c"quartz_jlihook_set".as_ptr());
        if !sym.is_null() {
            let set: unsafe extern "C" fn(*mut c_void) =
                std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void)>(sym);
            set(jli_ptr as *mut c_void);
        }
    }
}

/// 在 JVM 分配 0x7080000000 高位压缩指针堆之前，先把 JRE 核心 dylib（尤其是
/// `libextnet.dylib`、`libnet.dylib`、`libnio.dylib`、`libzip.dylib`）预加载到低位
/// 地址空间，规避 iOS 26 TXM 下 `dlopen` 落到高位 VA（0x70...）触发 `SIGBUS`。
fn preload_jre_dylibs(jre_root: &std::path::Path, log: Option<&std::path::Path>) {
    let candidates = [
        ("lib/server/libjvm.dylib", libc::RTLD_LAZY | libc::RTLD_GLOBAL),
        ("lib/libverify.dylib", libc::RTLD_LAZY | libc::RTLD_LOCAL),
        ("lib/libjava.dylib", libc::RTLD_LAZY | libc::RTLD_LOCAL),
        ("lib/libjimage.dylib", libc::RTLD_LAZY | libc::RTLD_LOCAL),
        ("lib/libzip.dylib", libc::RTLD_LAZY | libc::RTLD_LOCAL),
        ("lib/libinstrument.dylib", libc::RTLD_LAZY | libc::RTLD_LOCAL),
        ("lib/libnet.dylib", libc::RTLD_LAZY | libc::RTLD_LOCAL),
        ("lib/libnio.dylib", libc::RTLD_LAZY | libc::RTLD_LOCAL),
        ("lib/libextnet.dylib", libc::RTLD_LAZY | libc::RTLD_LOCAL),
        ("lib/libprefs.dylib", libc::RTLD_LAZY | libc::RTLD_LOCAL),
    ];
    let mut loaded = 0usize;
    for (rel, flags) in candidates {
        let p = jre_root.join(rel);
        if !p.is_file() {
            continue;
        }
        let Ok(c) = CString::new(p.to_string_lossy().as_bytes()) else {
            continue;
        };
        let h = unsafe { libc::dlopen(c.as_ptr(), flags) };
        if !h.is_null() {
            loaded += 1;
        }
    }
    append_log(log, &format!("[host] preloaded {loaded} JRE dylibs into low VA"));
}

fn redirect_stdio(log: Option<&std::path::Path>) {
    let Some(log) = log else { return };
    let Ok(c) = CString::new(log.to_string_lossy().as_bytes()) else {
        return;
    };
    unsafe {
        let fd = libc::open(
            c.as_ptr(),
            libc::O_WRONLY | libc::O_CREAT | libc::O_APPEND,
            0o644,
        );
        if fd >= 0 {
            libc::dup2(fd, 1);
            libc::dup2(fd, 2);
            libc::close(fd);
        }
    }
}

fn append_log(path: Option<&std::path::Path>, line: &str) {
    let Some(path) = path else { return };
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        use std::io::Write;
        let _ = writeln!(f, "{line}");
    }
}

fn redact_game_args(args: &[String]) -> Vec<String> {
    let mut out = Vec::with_capacity(args.len());
    let mut redact_next = false;
    for a in args {
        if redact_next {
            out.push("<redacted>".to_string());
            redact_next = false;
        } else {
            if a == "--accessToken" {
                redact_next = true;
            }
            out.push(a.clone());
        }
    }
    out
}

fn log_plan(path: Option<&std::path::Path>, plan: &PlanDto) {
    append_log(path, &format!("[host] main_class={}", plan.main_class));
    append_log(path, &format!("[host] working_dir={}", plan.working_dir));
    append_log(path, &format!("[host] natives_dir={}", plan.natives_dir));
    append_log(
        path,
        &format!("[host] classpath_count={}", plan.classpath.len()),
    );
    for p in &plan.classpath {
        let exists = std::path::Path::new(p).is_file();
        if plan.verbose || !exists {
            append_log(
                path,
                &format!(
                    "[host] classpath{}: {p}",
                    if exists { "" } else { " MISSING" }
                ),
            );
        }
    }
    append_log(path, &format!("[host] jvm_args={:?}", plan.jvm_args));
    append_log(
        path,
        &format!("[host] game_args={:?}", redact_game_args(&plan.game_args)),
    );
}

/// Rust-owned launch entry.  Surface must already be registered by ObjC;
/// this function applies Prisma's env/argv/JLI ordering and starts JLI on a
/// dedicated thread.  It returns immediately so the ObjC caller can leave
/// the launch screen; apple_main re-entry is handled by
/// `quartz_ios_host_reentry_*`.
///
/// # Safety
/// Strings must be NUL terminated; `out` writable for `out_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn quartz_ios_host_launch(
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
    let log_path = plan.log_file.clone().map(PathBuf::from);
    let plan_verbose = plan.verbose;
    log_plan(log_path.as_deref(), &plan);
    let mut spec = match spec_from_plan(
        plan,
        PathBuf::from(jre_s.as_ref()),
        PathBuf::from(bundle_s.as_ref()),
        exe_s.into_owned(),
        (1280, 720),
    ) {
        Ok(s) => s,
        Err(e) => {
            let msg = e.to_string();
            append_log(
                log_path.as_deref(),
                &format!("[host] launch rejected: {msg}"),
            );
            write_err(out, out_len, &msg);
            return -3;
        }
    };
    if plan_verbose {
        spec.jvm_args.push("-Dquartz.verbose=true".into());
        if std::env::var("QUARTZ_LWJGL_DEBUG").as_deref() == Ok("1") {
            spec.jvm_args.push("-Dorg.lwjgl.util.Debug=true".into());
            spec.jvm_args
                .push("-Dorg.lwjgl.util.DebugLoader=true".into());
        }
    }
    let launcher = match JliLauncher::open(&spec.jli_path) {
        Ok(l) => l,
        Err(e) => {
            let msg = e.to_string();
            append_log(spec.log_file(), &format!("[host] libjli rejected: {msg}"));
            write_err(out, out_len, &msg);
            return -4;
        }
    };
    if let Err(e) = std::fs::create_dir_all(&spec.working_dir) {
        append_log(
            spec.log_file(),
            &format!(
                "[host] cannot create working_dir {}: {e}",
                spec.working_dir.display()
            ),
        );
    }
    if let Err(e) = std::fs::create_dir_all(&spec.natives_dir) {
        append_log(
            spec.log_file(),
            &format!(
                "[host] cannot create natives_dir {}: {e}",
                spec.natives_dir.display()
            ),
        );
    }
    append_log(
        spec.log_file(),
        &format!(
            "[host] jli={} jre={} cwd={} natives={}",
            spec.jli_path.display(),
            spec.jre_root.display(),
            spec.working_dir.display(),
            spec.natives_dir.display()
        ),
    );
    let missing = spec.missing_classpath();
    if !missing.is_empty() {
        append_log(
            spec.log_file(),
            &format!(
                "[host] WARNING missing classpath ({}): {:?}",
                missing.len(),
                missing
            ),
        );
    }
    JLI_PTR.store(launcher.fn_ptr(), Ordering::Release);
    install_jlihook(&spec.bundle_path, launcher.fn_ptr());
    for (k, v) in spec.environment() {
        append_log(spec.log_file(), &format!("[host] env {k}={v}"));
        set_env(&k, &v);
    }
    set_env("JAVA_HOME", &spec.jre_root.to_string_lossy());
    set_env("HACK_IGNORE_START_ON_FIRST_THREAD", "1");
    set_env("QUARTZ_NATIVES_DIR", &spec.natives_dir.to_string_lossy());
    set_env("QUARTZ_GAME_CWD", &spec.working_dir.to_string_lossy());
    let path = format!(
        "{}/bin:/usr/bin:/bin:{}",
        spec.jre_root.display(),
        std::env::var("HOME").unwrap_or_default()
    );
    set_env("PATH", &path);
    redirect_stdio(spec.log_file());
    unsafe {
        libc::fflush(std::ptr::null_mut());
    }
    if let Ok(cwd) = CString::new(spec.working_dir.to_string_lossy().as_bytes()) {
        unsafe {
            libc::chdir(cwd.as_ptr());
        }
    }
    if let Ok(argv) = spec.argv() {
        append_log(
            spec.log_file(),
            &format!(
                "[host] JLI argc={} argv={:?}",
                argv.len(),
                redact_game_args(&argv)
            ),
        );
    }
    preload_jre_dylibs(&spec.jre_root, spec.log_file());
    append_log(spec.log_file(), "[host] spawning JLI_Launch thread...");
    std::thread::spawn(move || {
        append_log(spec.log_file(), "[host] JLI_Launch thread entered");
        match launcher.launch(&spec) {
            Ok(rc) if rc != 0 => {
                append_log(spec.log_file(), &format!("[host] JLI_Launch returned {rc}"));
            }
            Ok(_) => append_log(spec.log_file(), "[host] JLI_Launch returned 0"),
            Err(e) => append_log(spec.log_file(), &format!("[host] JLI launch error: {e}")),
        }
    });
    0
}

/// # Safety
/// Safe to call from the app main re-entry; no pointers retained.
#[no_mangle]
pub unsafe extern "C" fn quartz_ios_host_reentry_active() -> c_int {
    (JLI_PTR.load(Ordering::Acquire) != 0) as c_int
}

/// # Safety
/// `argv` must point to `argc` valid C strings for the duration of the call.
#[no_mangle]
pub unsafe extern "C" fn quartz_ios_host_reentry_main(
    argc: c_int,
    argv: *const *const c_char,
) -> c_int {
    let p = JLI_PTR.load(Ordering::Acquire);
    if p == 0 {
        return -6;
    }
    let f: unsafe extern "C" fn(
        c_int,
        *const *const c_char,
        c_int,
        *const *const c_char,
        c_int,
        *const *const c_char,
        *const c_char,
        *const c_char,
        *const c_char,
        *const c_char,
        u8,
        u8,
        u8,
        c_int,
    ) -> c_int = std::mem::transmute::<
        usize,
        unsafe extern "C" fn(
            c_int,
            *const *const c_char,
            c_int,
            *const *const c_char,
            c_int,
            *const *const c_char,
            *const c_char,
            *const c_char,
            *const c_char,
            *const c_char,
            u8,
            u8,
            u8,
            c_int,
        ) -> c_int,
    >(p);
    let empty = c"";
    let java = c"java";
    unsafe {
        f(
            argc,
            argv,
            0,
            std::ptr::null(),
            0,
            std::ptr::null(),
            empty.as_ptr(),
            empty.as_ptr(),
            java.as_ptr(),
            java.as_ptr(),
            0,
            0,
            0,
            0,
        )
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

    #[test]
    fn spec_from_plan_finds_jre8_lib_jli() {
        let root = std::env::temp_dir().join(format!("qz-ios-host-jre8-{}", std::process::id()));
        let jli_dir = root.join("lib/jli");
        let work_dir = root.join("work");
        let natives_dir = root.join("natives");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&jli_dir).unwrap();
        std::fs::create_dir_all(&work_dir).unwrap();
        std::fs::create_dir_all(&natives_dir).unwrap();
        let jli = jli_dir.join("libjli.dylib");
        std::fs::write(&jli, b"stub").unwrap();
        let jar = root.join("client.jar");
        std::fs::write(&jar, b"jar").unwrap();
        let plan = PlanDto {
            jvm_args: vec![],
            classpath: vec![jar.to_string_lossy().into_owned()],
            main_class: "net.minecraft.client.Minecraft".into(),
            game_args: vec![],
            working_dir: work_dir.to_string_lossy().into_owned(),
            natives_dir: natives_dir.to_string_lossy().into_owned(),
            log_file: None,
            verbose: false,
        };
        let spec = spec_from_plan(plan, root.clone(), root.clone(), "Quartz".into(), (1280, 720))
            .expect("JRE 8 lib/jli/libjli.dylib should validate");
        assert_eq!(spec.jli_path, jli);
        let _ = std::fs::remove_dir_all(&root);
    }
}
