// Quartz iOS 入口（Tauri 2 模板 main.mm）。
// ffi::start_app 由 quartz_shell_lib 的 #[tauri::mobile_entry_point] 导出
// （apps/shell-tauri/src-tauri/src/lib.rs run()），iOS 上 Tauri 在 Rust 侧
// 创建 WKWebView 并装配 UI。ObjC 启动桥（QuartzIosBridge）经 libapp.a 同链接
// 单元导出 C ABI，由 Rust launch_game 的 iOS 分支 extern 调用。

#include "bindings/bindings.h"

int main(int argc, char * argv[]) {
	ffi::start_app();
	return 0;
}
