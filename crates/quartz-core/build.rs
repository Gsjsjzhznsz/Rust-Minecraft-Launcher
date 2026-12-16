use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let root = manifest_dir.join("../../native/hzr-cpp");
    let include_dir = root.join("include");
    let src_dir = root.join("src");

    let sources = [
        "hzr_json.cpp",
        "hzr_crypto.cpp",
        "hzr_nbt.cpp",
        "hzr_zip.cpp",
        "hzr_pack.cpp",
        "hzr_tables.cpp",
        "hzr_classfile.cpp",
        "hzr_device.cpp",
    ];
    let headers = [
        include_dir.join("hzr_cpp.h"),
        src_dir.join("hzr_json.hpp"),
        src_dir.join("hzr_crypto.hpp"),
        src_dir.join("hzr_nbt.hpp"),
        src_dir.join("hzr_zip.hpp"),
        src_dir.join("hzr_pack.hpp"),
        src_dir.join("hzr_tables.hpp"),
        src_dir.join("hzr_classfile.hpp"),
    ];

    for h in &headers {
        println!("cargo:rerun-if-changed={}", h.display());
    }

    let mut build = cc::Build::new();
    build
        .cpp(true)
        .std("c++17")
        .include(&include_dir)
        .include(&src_dir)
        .warnings(true);

    for s in &sources {
        let p = src_dir.join(s);
        println!("cargo:rerun-if-changed={}", p.display());
        build.file(p);
    }

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "android" {
        // Static C++ runtime avoids DT_NEEDED libc++_shared.so on libquartz_shell_lib.so,
        // preventing `cargo tauri android` from symlinking a duplicate libc++_shared.so
        // into src/main/jniLibs/ that collides with app/quartz-jni/.
        build.cpp_link_stdlib("c++_static");
    }

    build.compile("hzr_cpp");
}
