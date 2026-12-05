//! RustMC Android NativeActivity 装载入口（cdylib `librustmc.so`）。
//!
//! 本 crate 只承载 `android_main` 这一个 `#[no_mangle]` 出口（全仓唯一
//! 出处，v0.2.60 修复 lib.rs/android.rs 双定义导致的
//! `symbol android_main is already defined` 编译红），引擎主循环本体在
//! quartz-rustmc（[`quartz_rustmc::android_entry`] → android::run）。
//!
//! 装载链：NativeActivity onCreate → Manifest meta-data
//! `android.app.lib_name=rustmc` → System.loadLibrary("rustmc") →
//! 本 crate android_main。启动配置由壳层 rustmc_bridge 写
//! internal_data_path/rustmc-launch.json（filesDir 镜像）。

#[cfg(target_os = "android")]
use android_activity::AndroidApp;

/// NativeActivity 入口（#[no_mangle] 由 android-activity 契约要求）。
#[cfg(target_os = "android")]
#[no_mangle]
fn android_main(app: AndroidApp) {
    quartz_rustmc::android_entry(app);
}
