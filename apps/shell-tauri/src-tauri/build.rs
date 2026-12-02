fn main() {
    // iOS：cdylib 副产物允许未定义符号延后解析（cargo:rustc-link-arg 仅作用于
    // cdylib/bins，staticlib 不受影响）。quartz_ios_*（launch_game / last_error /
    // probe_environment）的实现在 gen/apple/Sources/QuartzIosBridge/QuartzIosBridge.m，
    // 由 xcodebuild 最终链接 libapp.a + ObjC 桥时解析 —— 独立的 cdylib 检查产物
    // 没必要为它们失败（v0.2.46 iOS CI 首跑实测：-dynamiclib 链接
    // Undefined symbols arm64 → exit 101，本行修复）。
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("ios") {
        println!("cargo:rustc-link-arg=-Wl,-undefined,dynamic_lookup");
    }
    tauri_build::build();
}
