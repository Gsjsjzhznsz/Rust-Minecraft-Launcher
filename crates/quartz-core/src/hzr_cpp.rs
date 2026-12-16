//! Rust FFI bridge to the Quartz native C++17 resource assembler (`native/hzr-cpp`).
//!
//! Compiled statically into `quartz-core` via `build.rs` (`cc` crate) for iOS (`aarch64-apple-ios`),
//! Android (`aarch64-linux-android`), and desktop targets. Android/iOS native layers can also call
//! the same `hzr_cpp_*` C ABI or the JNI / Objective-C++ wrappers under `native/hzr-cpp/platform/`.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int};
use std::path::Path;

#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
pub struct AssembledStats {
    pub unpacked: usize,
    pub restored_tables: usize,
    pub derived_files: usize,
    pub imported_files: usize,
    pub worldgen_bundles: usize,
    pub bytes: u64,
}

#[repr(C)]
#[derive(Debug, Default, Clone, Copy)]
pub struct VerifiedStats {
    pub blocks: usize,
    pub states: usize,
    pub tables: usize,
    pub assets: usize,
    pub worldgen: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawClassSummary {
    major_version: u16,
    minor_version: u16,
    access_flags: u16,
    constant_pool_count: u16,
    interfaces_count: u16,
    fields_count: u16,
    methods_count: u16,
    attributes_count: u16,
    this_class: [c_char; 256],
    super_class: [c_char; 256],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassSummary {
    pub major_version: u16,
    pub minor_version: u16,
    pub access_flags: u16,
    pub constant_pool_count: u16,
    pub interfaces_count: u16,
    pub fields_count: u16,
    pub methods_count: u16,
    pub attributes_count: u16,
    pub this_class: String,
    pub super_class: String,
}

extern "C" {
    fn hzr_cpp_version() -> *const c_char;

    fn hzr_cpp_restore_generated_tables(
        out_dir: *const c_char,
        err_buf: *mut c_char,
        err_buf_len: usize,
    ) -> c_int;

    fn hzr_cpp_finish_assembly(
        out_dir: *const c_char,
        client_jar: *const c_char,
        asset_index_json: *const c_char,
        objects_dir: *const c_char,
        stats_out: *mut AssembledStats,
        err_buf: *mut c_char,
        err_buf_len: usize,
    ) -> c_int;

    fn hzr_cpp_assemble_bundle_clean(
        bundle_hzr3: *const c_char,
        client_jar: *const c_char,
        asset_index_json: *const c_char,
        objects_dir: *const c_char,
        out_dir: *const c_char,
        stats_out: *mut AssembledStats,
        err_buf: *mut c_char,
        err_buf_len: usize,
    ) -> c_int;

    fn hzr_cpp_verify_resource_tree(
        out_dir: *const c_char,
        verified_out: *mut VerifiedStats,
        err_buf: *mut c_char,
        err_buf_len: usize,
    ) -> c_int;

    fn hzr_cpp_write_sunrise_manifests_and_compat(
        out_dir: *const c_char,
        minecraft_version: *const c_char,
        err_buf: *mut c_char,
        err_buf_len: usize,
    ) -> c_int;

    fn hzr_cpp_forget_shared(
        out_dir: *const c_char,
        err_buf: *mut c_char,
        err_buf_len: usize,
    ) -> c_int;

    fn hzr_cpp_swap_into_place(
        staging_dir: *const c_char,
        out_dir: *const c_char,
        err_buf: *mut c_char,
        err_buf_len: usize,
    ) -> c_int;

    fn hzr_cpp_parse_classfile(
        data: *const u8,
        len: usize,
        summary_out: *mut RawClassSummary,
        err_buf: *mut c_char,
        err_buf_len: usize,
    ) -> c_int;

    fn hzr_cpp_pack_tables_dir(
        src_dir: *const c_char,
        minecraft_version: *const c_char,
        out_bundle_path: *const c_char,
        packed_files_out: *mut usize,
        err_buf: *mut c_char,
        err_buf_len: usize,
    ) -> c_int;
}

fn path_to_c(path: &Path) -> Result<CString, String> {
    CString::new(path.to_string_lossy().as_bytes())
        .map_err(|e| format!("path contains interior NUL byte: {e}"))
}

fn c_err(buf: &[c_char]) -> String {
    unsafe { CStr::from_ptr(buf.as_ptr()) }
        .to_string_lossy()
        .into_owned()
}

pub fn version() -> String {
    unsafe { CStr::from_ptr(hzr_cpp_version()) }
        .to_string_lossy()
        .into_owned()
}

pub fn restore_generated_tables(out_dir: &Path) -> Result<(), String> {
    let c_out = path_to_c(out_dir)?;
    let mut err = [0 as c_char; 1024];
    let rc = unsafe { hzr_cpp_restore_generated_tables(c_out.as_ptr(), err.as_mut_ptr(), err.len()) };
    if rc == 0 { Ok(()) } else { Err(c_err(&err)) }
}

pub fn finish_assembly(
    out_dir: &Path,
    client_jar: &Path,
    asset_index_json: &Path,
    objects_dir: &Path,
) -> Result<AssembledStats, String> {
    let c_out = path_to_c(out_dir)?;
    let c_jar = path_to_c(client_jar)?;
    let c_idx = path_to_c(asset_index_json)?;
    let c_obj = path_to_c(objects_dir)?;
    let mut stats = AssembledStats::default();
    let mut err = [0 as c_char; 1024];
    let rc = unsafe {
        hzr_cpp_finish_assembly(
            c_out.as_ptr(),
            c_jar.as_ptr(),
            c_idx.as_ptr(),
            c_obj.as_ptr(),
            &mut stats,
            err.as_mut_ptr(),
            err.len(),
        )
    };
    if rc == 0 { Ok(stats) } else { Err(c_err(&err)) }
}

pub fn assemble_bundle_clean(
    bundle_hzr3: &Path,
    client_jar: &Path,
    asset_index_json: &Path,
    objects_dir: &Path,
    out_dir: &Path,
) -> Result<AssembledStats, String> {
    let c_bundle = path_to_c(bundle_hzr3)?;
    let c_jar = path_to_c(client_jar)?;
    let c_idx = path_to_c(asset_index_json)?;
    let c_obj = path_to_c(objects_dir)?;
    let c_out = path_to_c(out_dir)?;
    let mut stats = AssembledStats::default();
    let mut err = [0 as c_char; 1024];
    let rc = unsafe {
        hzr_cpp_assemble_bundle_clean(
            c_bundle.as_ptr(),
            c_jar.as_ptr(),
            c_idx.as_ptr(),
            c_obj.as_ptr(),
            c_out.as_ptr(),
            &mut stats,
            err.as_mut_ptr(),
            err.len(),
        )
    };
    if rc == 0 { Ok(stats) } else { Err(c_err(&err)) }
}

pub fn verify_resource_tree(out_dir: &Path) -> Result<VerifiedStats, String> {
    let c_out = path_to_c(out_dir)?;
    let mut verified = VerifiedStats::default();
    let mut err = [0 as c_char; 1024];
    let rc = unsafe {
        hzr_cpp_verify_resource_tree(c_out.as_ptr(), &mut verified, err.as_mut_ptr(), err.len())
    };
    if rc == 0 { Ok(verified) } else { Err(c_err(&err)) }
}

pub fn write_sunrise_manifests_and_compat(
    out_dir: &Path,
    minecraft_version: &str,
) -> Result<(), String> {
    let c_out = path_to_c(out_dir)?;
    let c_ver = CString::new(minecraft_version)
        .map_err(|e| format!("minecraft_version contains NUL: {e}"))?;
    let mut err = [0 as c_char; 1024];
    let rc = unsafe {
        hzr_cpp_write_sunrise_manifests_and_compat(
            c_out.as_ptr(),
            c_ver.as_ptr(),
            err.as_mut_ptr(),
            err.len(),
        )
    };
    if rc == 0 { Ok(()) } else { Err(c_err(&err)) }
}

pub fn forget_shared(out_dir: &Path) -> Result<(), String> {
    let c_out = path_to_c(out_dir)?;
    let mut err = [0 as c_char; 1024];
    let rc = unsafe { hzr_cpp_forget_shared(c_out.as_ptr(), err.as_mut_ptr(), err.len()) };
    if rc == 0 { Ok(()) } else { Err(c_err(&err)) }
}

pub fn swap_into_place(staging_dir: &Path, out_dir: &Path) -> Result<(), String> {
    let c_staging = path_to_c(staging_dir)?;
    let c_out = path_to_c(out_dir)?;
    let mut err = [0 as c_char; 1024];
    let rc = unsafe {
        hzr_cpp_swap_into_place(c_staging.as_ptr(), c_out.as_ptr(), err.as_mut_ptr(), err.len())
    };
    if rc == 0 { Ok(()) } else { Err(c_err(&err)) }
}

pub fn parse_classfile(bytes: &[u8]) -> Result<ClassSummary, String> {
    let mut raw = RawClassSummary {
        major_version: 0,
        minor_version: 0,
        access_flags: 0,
        constant_pool_count: 0,
        interfaces_count: 0,
        fields_count: 0,
        methods_count: 0,
        attributes_count: 0,
        this_class: [0; 256],
        super_class: [0; 256],
    };
    let mut err = [0 as c_char; 1024];
    let rc = unsafe {
        hzr_cpp_parse_classfile(
            bytes.as_ptr(),
            bytes.len(),
            &mut raw,
            err.as_mut_ptr(),
            err.len(),
        )
    };
    if rc != 0 {
        return Err(c_err(&err));
    }
    Ok(ClassSummary {
        major_version: raw.major_version,
        minor_version: raw.minor_version,
        access_flags: raw.access_flags,
        constant_pool_count: raw.constant_pool_count,
        interfaces_count: raw.interfaces_count,
        fields_count: raw.fields_count,
        methods_count: raw.methods_count,
        attributes_count: raw.attributes_count,
        this_class: c_err(&raw.this_class),
        super_class: c_err(&raw.super_class),
    })
}

/// Packs derived structural tables from `src_dir` (e.g. official `sunrise-prepare`
/// output) into a Quartz native QZT1 bundle at `out_bundle_path`, stripping all
/// Mojang copyrighted assets and computing per-entry SHA-256 checksums.
pub fn pack_tables_dir(
    src_dir: &Path,
    minecraft_version: &str,
    out_bundle_path: &Path,
) -> Result<usize, String> {
    let c_src = path_to_c(src_dir)?;
    let c_ver = CString::new(minecraft_version)
        .map_err(|_| "minecraft_version contains interior NUL".to_string())?;
    let c_out = path_to_c(out_bundle_path)?;
    let mut packed: usize = 0;
    let mut err = [0 as c_char; 2048];
    let rc = unsafe {
        hzr_cpp_pack_tables_dir(
            c_src.as_ptr(),
            c_ver.as_ptr(),
            c_out.as_ptr(),
            &mut packed,
            err.as_mut_ptr(),
            err.len(),
        )
    };
    if rc != 0 {
        return Err(c_err(&err));
    }
    Ok(packed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpp_library_version_and_classfile_ffi_work() {
        assert_eq!(version(), "hzr-cpp/1.0.0");
        let mini_class: &[u8] = &[
            0xCA, 0xFE, 0xBA, 0xBE,
            0x00, 0x00, 0x00, 0x41,
            0x00, 0x05,
            0x07, 0x00, 0x02,
            0x01, 0x00, 0x04, b'T', b'e', b's', b't',
            0x07, 0x00, 0x04,
            0x01, 0x00, 0x10,
            b'j', b'a', b'v', b'a', b'/', b'l', b'a', b'n', b'g', b'/', b'O', b'b', b'j', b'e', b'c', b't',
            0x00, 0x21,
            0x00, 0x01,
            0x00, 0x03,
            0x00, 0x00,
            0x00, 0x00,
            0x00, 0x00,
            0x00, 0x00,
        ];
        let summary = parse_classfile(mini_class).unwrap();
        assert_eq!(summary.major_version, 65);
        assert_eq!(summary.this_class, "Test");
        assert_eq!(summary.super_class, "java/lang/Object");
    }

    #[test]
    fn cpp_sunrise_manifest_and_fluid_compat_ffi_works() {
        let dir = std::env::temp_dir().join(format!("quartz-hzr-cpp-ffi-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("block-behaviours.json"), br#"{"blocks":{}}"#).unwrap();

        write_sunrise_manifests_and_compat(&dir, "26.3").unwrap();

        let manifest = std::fs::read_to_string(dir.join("sunrise-resources.json")).unwrap();
        assert!(manifest.contains("\"parser_backend\": \"hzr-cpp\""));
        assert!(manifest.contains("\"schema\": 7"));

        let bb = std::fs::read_to_string(dir.join("block-behaviours.json")).unwrap();
        assert!(bb.contains("\"fluid_state_definitions\""));
        assert!(bb.contains("\"minecraft:flowing_water\""));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
