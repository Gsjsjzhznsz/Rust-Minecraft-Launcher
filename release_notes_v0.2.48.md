# v0.2.48 · iOS 真机 devUrl 回落终极根治 + Android CI 编译修复

v0.2.47 的 CI 产物在真机仍报「Failed to request http://localhost:5173/」，
本版定位到真正的根因链并闭环；同时修复 v0.2.47 提交引入的 Android CI
编译回归（安卓 APK 生成三连败）。

## 一、iOS 真机 localhost:5173 终极根治（三段根因链）

v0.2.47 的 `--features tauri/custom-protocol` 方向正确但**没有生效**——
实际链接进包里的根本不是 CI 构建的 libapp.a。完整根因链：

1. **gen/apple/project.yml `configs` 全小写**（`debug:`/`release:`）——
   XcodeGen 的 key 是配置名，生成的 xcodeproj 配置就叫 `debug`/`release`；
2. ios.yml `xcodebuild -configuration Release` 匹配失败（大小写敏感），
   **静默回落 debug 配置**：产品目录 `debug-iphoneos`、包内出现
   `__preview.dylib` + `*.debug.dylib`（Debug 构建特有）；
3. pre-build script 拿到 `CONFIGURATION=Debug` → 找
   `Externals/arm64/Debug/libapp.a` 不存在（CI 预构建产物在小写 `release/`）
   → **落入本地开发分支：无 feature 的 debug cargo build 重编 libapp.a**
   并链接进包 → tauri 编译期 `custom-protocol` feature 缺失 →
   - `generate_context!` 的 dev 判定为 true → **资产表嵌空**（实测
     tipa 主二进制内 0 个 `assets/index-*` 键）；
   - 运行时 `cfg(dev)` 为 true → WebView 直接导航 devUrl →
     真机 localhost:5173 连接失败。

修复：

- **project.yml**：`configs` 回归标准 `Debug: debug` / `Release: release`；
- **ios.yml**：libapp.a 复制路径精确对齐 `Externals/arm64/Release/`；
  打包步骤**只认 `Release-iphoneos`** 产品目录——配置再回落 debug 时
  立即报错，杜绝把 debug 包（devUrl + 空资产）悄悄上架；
- **src-tauri/Cargo.toml**：补官方模板 `[features]`
  `custom-protocol = ["tauri/custom-protocol"]`（此前模板渲染丢失——
  tauri-macros `generate_context!` 与运行时 URL 决策的双锚点）；
- **project.yml pre-build script**：本地 Xcode Release 分支同样补
  `--features custom-protocol`（`tauri ios dev` 的 Debug 分支保持缺省，
  本地 dev 模式走 devUrl 是正确语义）。

## 二、Android CI 编译修复（854f7a0 引入的回归）

854f7a0 重排 game_bridge.rs 第 8 节（JEP 486 SecurityManager 分支化）时，
把函数作用域的 `let tbl = &**env;` 误挪进 else 分支 → 第 9 节（主类定位/
main 调用）16 处 `E0425 cannot find value tbl` → Android APK CI 三连败
（push ×2 + dispatch）。恢复函数级绑定，第 8/9 两节共用。

## 三、附带

- 版本 0.2.47→0.2.48 四处同步（tauri.conf.json / src-tauri Cargo.toml+
  lock / project.yml）；
- iOS CI 产物验证方式升级：对 Release 包内主二进制扫描
  `assets/index-*` 嵌入键（有键 = 内嵌资产 = 真机离线可用）。

## 验证

- Android：push 流水线编译通过（E0425 清零）；
- iOS：xcodebuild 产出 `Release-iphoneos` 产品目录 + 包内不再有
  `__preview.dylib`/`*.debug.dylib` + 主二进制含 `assets/index-*` 嵌入键；
- 真机（12F2E）：安装 tipa 直接进入启动器 UI（无 dev server 依赖）。
