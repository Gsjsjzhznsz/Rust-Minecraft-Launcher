# Prisma2 iOS glue → Quartz Rust host（重构基线）

状态：架构冻结草案。目标不是继续补 `QuartzIosBridge.m`，而是把 Prisma2 的
游戏宿主契约拆出来，能在 Rust 实现的全部下沉到新 crate；ObjC 只保留
UIKit/CAMetalLayer/JIT 这类无法绕过的系统边界。

## 1. 只讨论 MCJE 启动链

不包含：启动器 UI、下载页、账号页、实例管理、Mod 管理、更新、遥测、优化。

## 2. Prisma2 的分层（从 JavaLauncher.m 归纳）

| 层 | Prisma2 载体 | 职责 |
|---|---|---|
| App/UI | UIKit/ObjC | Window、GameSurfaceView、菜单、生命周期 |
| Launcher host | `Natives/JavaLauncher.m` (~4.7k 行) | JRE/JIT/env/argv/JLI/surface/renderer |
| Java launcher | `JavaApp` (`launcher.jar`) | classloader、版本/库、启动入口 |
| LWJGL 类 | patched `lwjgl-341.jar` | iOS GLFW/EGL/SDL 类 + `pojav*` 函数表 |
| Native bridge | `libpojavexec` C + JNI | pojav 函数、JNI 回调、输入、EGL |
| Renderer | Frameworks/*.dylib | MobileGL/MoltenVK/ANGLE/zink/gl4es |
| JRE | `java_runtimes/jre*` | JLI/JVM |
| JIT | ObjC/C/entitlements | debugger attach / JIT 页权限 |

## 3. 胶水清单与语言归属

| # | 胶水 | Prisma2 做法 | Quartz Rust host |
|---|---|---|---|
| 1 | JRE 选择/布局 | ObjC 扫目录、iOS JRE pack | Rust `spec`（纯逻辑） |
| 2 | rules/classpath | Java `Tools` + ObjC | Rust `spec`（纯逻辑） |
| 3 | natives 目录 | Frameworks 单目录 | Rust `spec` + 可写 staging |
| 4 | JVM 参数 | `PUSH_MARGV_*` 宏 | Rust `spec` 生成 `Vec<String>` |
| 5 | 环境变量 | `setenv` | Rust `jli` |
| 6 | JLI 调用 | ObjC dlopen + JLI_Launch | Rust `jli`（C ABI） |
| 7 | once-only JVM | ObjC 全局标志 | Rust `OnceLock` |
| 8 | JIT | ObjC/C | ObjC 薄层（必须） |
| 9 | Surface | GameSurfaceView | ObjC 薄层（必须） |
| 10 | AppKitStub | ObjC runtime 动态类 | Rust `appkit`（raw objc runtime） |
| 11 | JNI `Java_*` | C | Rust `jni` |
| 12 | `pojav*` | C | Rust `pojav` |
| 13 | 输入队列 | C + ObjC | Rust `input` + ObjC 事件源 |
| 14 | Renderer 选择 | ObjC + Frameworks | Rust `renderer`（候选/dlopen） |
| 15 | EGL/GLFW | C | Rust `egl`（C ABI） |
| 16 | JNA/objc bridge | patchjna + AppKitStub | Java 侧补丁 + Rust AppKitStub |
| 17 | 日志/崩溃 | NSLog/Java | Rust tracing + C callback |

## 4. 必须保留在非 Rust 的部分

- **Java**：Minecraft、LWJGL、classloader、`PojavClassLoader`。
- **ObjC/Swift**：UIView/CAMetalLayer、UIApplication 生命周期、JIT
  entitlement、部分 JIT 工具链。
- **C ABI**：任何 Rust/ObjC/Java 交叉点必须是 `extern "C"`，禁止 Rust ABI。

## 5. 目标 crate

```
crates/quartz-ios-host/
  src/lib.rs        // 唯一 C ABI：host_create / host_launch / host_poll
  src/spec.rs       // LaunchSpec：Prisma 参数顺序的唯一事实源
  src/jli.rs        // dlopen libjli + JLI_Launch + argv 生命周期
  src/pojav.rs      // pojav* 函数表
  src/jni.rs        // Java_org_lwjgl_glfw_* / CallbackBridge
  src/egl.rs        // renderer 候选、EGL 函数表
  src/appkit.rs     // NSApplication/NSMenu/NSMenuItem/NSImage 桩
  src/input.rs      // 事件队列
  src/c_api.rs      // 薄 FFI
```

ObjC 只保留：

```
apps/.../QuartzIosSurface.m   // UIView/CAMetalLayer/触摸
apps/.../QuartzIosJit.m       // JIT/entitlement 探测
apps/.../main.mm              // UIApplication 生命周期
```

`QuartzIosBridge.m` 的 JLI/env/argv/surface 编排迁入 Rust；ObjC 通过
`quartz_ios_host_*` C ABI 调用。

## 6. Prisma2 中的冗余/漏洞（重构时修）

1. `JavaLauncher.m` 4.7k 行，`launchJVM` 与 `launchHeadlessJVM` 重复参数/
   env/renderer 逻辑 → Rust 单一 `LaunchSpec`。
2. renderer 选择在 ObjC、Java、Frameworks 三处各有一份 → Rust 单一候选表。
3. `System.load(BUNDLE_PATH + "/AngelAuraAmethyst")` 硬编码可执行名 →
   Rust host 显式传入 `host_executable`，不依赖文件名。
4. 绝对软链/容器 UUID 依赖 → Rust 使用相对路径 + 启动时修复。
5. `Frameworks` 无清单，dylib 版本漂移 → Rust 生成 `pack-manifest.json`，
   启动前校验版本/平台/大小。
6. `pojav*`/JNI 函数表散落 C/Java，漏一个符号即 fatal → Rust 单一
   `abi_manifest` 自检；启动前 dlsym 全部必需符号。
7. JNA 只 patch `Platform`，iOS 无 `libjnidispatch` → Java 侧
   `AppKitStub` + 不依赖 JNA 的 stub 路径（或明确 OpenGL 禁用）。
8. 宽泛 JIT/entitlement、DYLD 环境、可写目录 dlopen → 启动前路径白名单/
   签名校验；失败 fail-closed。
9. `gJvmUsedInProcess` 全局标志不可重入 → Rust `OnceLock<JvmState>`，
   返回结构化错误，不直接弹 UI。
10. 日志/错误码在 ObjC/Java 两侧格式不一致 → Rust `HostError` 统一
    `code/context/underlying`。

## 7. 迁移顺序（垂直切片）

1. Rust `spec` + `jli`：只启动一个固定 26.2 实例，参数由 Prisma2 顺序生成。
2. Rust `pojav`/`jni`：先自检符号表，再接管 GLFW 入口。
3. ObjC `QuartzIosSurface`：JLI 前创建 CAMetalLayer，C ABI 注册。
4. Rust `renderer`/`egl`：从 Prisma Frameworks 解析 MobileGL/MoltenVK。
5. Rust `appkit`：替代 AppKitStub；JNA 路径单独评估。
6. 删除旧 `ios_bridge.rs`/`QuartzIosBridge` 游戏路径，只保留 C ABI。

## 8. 非目标

- 不重写 Minecraft/LWJGL/渲染器。
- 不把 UIKit/JIT 强行塞进 Rust。
- 不为 8ms 微基准改语言。
- 不做 TIPA/Sunrise/Android APK。
