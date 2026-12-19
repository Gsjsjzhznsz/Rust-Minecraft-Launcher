//! 渲染层 pack 管理：在线下载 / 解包 / 校验 / 选择。
//!
//! 设计原则（用户硬性要求）：APK 不内置任何第三方渲染器 —— gl4es / MobileGlues /
//! ANGLE / VGPU / Panfrost / VirGL 等全部运行时在线下载（与 JRE pack、
//! LWJGL pack 同机制），统一入口 = 本仓预发行版 `runtime-assets`（fixed tag、
//! 独立于版本发布；替换维护见 scripts/assets_release.py）。
//!
//! 安装位置：[`paths::runtime_dir`]/renderers/<id>/（Android 内部私有目录，
//! 可 exec/dlopen；与 JVM pack 同目录策略，不受 FUSE noexec 限制）。
//!
//! 渲染层家族（与参照启动器六大后端逐位对齐）：
//! - GL4ES        经典 GLES2 转译（老机型保底，1.21.4 内）
//! - NG-GL4ES     GL4ES 增强分支（GLES3，支持至 26.2，新机型推荐）
//! - Zink/Kopper  GL4.6→Vulkan 桌面 GL（需 Vulkan 1.1+；另配 turnip 驱动包）
//! - Freedreno    Gallium freedreno（Adreno 开源驱动，OSMesa 桥）
//! - Panfrost     Gallium panfrost（Mali 开源驱动，OSMesa 桥）
//! - VirGL        主机端渲染回传（vtest 服务 + virpipe）
//! - 扩展：MobileGlues / MobileGL / ANGLE / VGPU（参照启动器之外的社区主流方案）
//!   - MobileGlues：GL→GLES 3.2 转译（v0.2.41 收编官方 V2.0.0 APK）
//!   - MobileGL：桌面 GL 3.2 Core 实现（v0.2.44 收编官方 v26.11-alpha.2 plugin
//!     APK，DirectVulkan/GLES 双后端 —— 与 MobileGlues 是两个独立项目）
//! - NG-GL4ES 旧占位已接入真包（v0.2.37，参照实现 2.8.2 APK 提取）。

use crate::error::{Error, Result};
use crate::instance::DownloadProgress;
use crate::paths;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// 单个渲染层的来源形态。
#[derive(Debug, Clone)]
pub enum PackSource {
    /// 直接下载若干文件落到安装目录。
    Raw(&'static [(&'static str, &'static str)]),
    /// 下载 APK 后提取 lib/arm64-v8a/*.so。
    /// 列表为空 = 提取全部；非空 = 白名单 (APK 内文件名, 落盘文件名)
    /// —— 支持改名（v0.2.22 起 zink 不再用：落盘名 = 参照实现 APK 原名）。
    ApkExtract(&'static str, &'static [(&'static str, &'static str)]),
    /// v0.2.17：下载 zip 后按 basename 提取（.so/.json）—— Turnip 驱动包
    /// （本仓 CI 自建 mesa ICD 的发布资产，zip 根级平铺，非 APK 布局）。
    /// v0.2.20：zink 包同模式 —— CI 从 参照实现 官方 Release APK 字节级提取。
    /// 列表为空 = 提取全部 .so/.json；非空 = 白名单 (zip 内 basename, 落盘名)，
    /// v0.2.21 起为硬契约：包内缺任一条目 = 硬失败（制品↔清单错位当场暴露）。
    ZipExtract(&'static str, &'static [(&'static str, &'static str)]),
}

/// 渲染器 pack 元数据。
#[derive(Debug, Clone)]
pub struct RendererSpec {
    pub id: &'static str,
    pub name: &'static str,
    /// 对游戏暴露的 EGL 实现库名（供桥接层 dlopen）。
    pub egl_lib: &'static str,
    /// 对游戏暴露的 GL 库名。
    pub gl_lib: &'static str,
    pub note: &'static str,
    pub source: Option<PackSource>,
    /// EGL 库加载前须先 dlopen 的同目录依赖（链接器命名空间按名解析
    /// DT_NEEDED 时不搜索应用数据目录，必须由壳层按绝对路径预载）。
    pub preload: &'static [&'static str],
    /// 粗略体积提示（UI 展示用）。
    pub size_hint: &'static str,
    /// 包版本号（v0.2.20）：> 0 时安装目录落 .pack-rev 标记，
    /// is_installed 校验不匹配即判未安装（包源/制品变更后自动重装）。
    /// 0 = 不校验（兼容旧装包，不触发无谓重下）。
    pub rev: u32,
}

// v0.2.41：收敛到本仓预发行版（assets_release.py 已备 renderer-mobileglues-
// aarch64.apk = MobileGL-Dev 官方 V2.0.0 APK 原样），不再依赖外部不稳定直链；
// 预发行版 404 时经 mirror 候选链（GH 加速）也无从谈起——故另在
// download_and_install 侧保留官方 APK URL 兜底（MOBILEGLUES_APK_FALLBACK）。
const MOBILEGLUES_APK: &str = "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/renderer-mobileglues-aarch64.apk";
const MOBILEGLUES_APK_FALLBACK: &str =
    "https://github.com/MobileGL-Dev/MobileGlues-release/releases/download/V2.0.0/MobileGlues_2.0.0.apk";

// v0.2.44：MobileGL（用户点名「加 MobileGL，非 glues，两个渲染器不一样」）——
// MobileGL-Dev/MobileGL，桌面 OpenGL 3.2 Core 实现（DirectVulkan 后端默认 +
// DirectGLES 回退，MOBILEGL_BACKEND_TYPE 可显式指定），与 MobileGlues
//（GL→GLES 转译）是两个独立项目。官方 v26.11-alpha.2 起 Android 启动器以
// plugin APK 分发；libMobileGL.so 单库同时导出 EGL + 桌面 GL 全套
//（readelf 实测 eglGetDisplay/eglInitialize/gl* 同库），NEEDED 仅系统库
//（libandroid/liblog/libvulkan/libm/libdl/libc）—— 集成模式与 MobileGlues
// 完全同构（ApkExtract 白名单提取 + POJAVEXEC_EGL 指本库），无预载依赖。
const MOBILEGL_APK: &str = "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/renderer-mobilegl-aarch64.apk";
const MOBILEGL_APK_FALLBACK: &str = "https://github.com/MobileGL-Dev/MobileGL/releases/download/v26.11-alpha.2/MobileGL-plugin-v26.11-alpha.2.apk";

/// Zink（Mesa GL4.6→Vulkan + Kopper）：**参照启动器 官方内置制品**（v0.2.20
/// 起，用户指令「跟 参照实现 一模一样」）。CI（scripts/build_zinkpack.sh）从
/// 参照实现 官方 Release APK（2.8.2，sha256 锁定）字节级提取 Mesa 全套：
/// libEGL_mesa / libglapi / libglxshim / libgallium(zink) / libcutils 兼容层 /
/// libc++_shared（参照实现 官方 NDK r25c 构建）。
/// 2026-11-27 比对存证：IronizedZink v1.1.0（旧源）的 Mesa 五件套与 参照实现 内置
/// 逐字节相同（sha256 一致），仅 libc++_shared.so 不同 —— 本版统一为 参照实现 原件。
/// 设备侧要求：Vulkan 1.1+ 驱动可用（zink 经系统 libvulkan.so 拿设备）。
const ZINK_PACK_ZIP: &str =
    "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/renderer-zink-aarch64.zip";
/// zink 包制品代数：v0.2.20 = 参照实现 2.8.2 提取（rev 2）；v0.2.22 = 落盘名对齐
/// 参照实现（libzink_dri.so 不再改名，rev 3 触发老用户重装）。将来随 参照实现 升版递增。
pub const ZINK_PACK_REV: u32 = 3;

/// Zink pack 提取白名单（zip 内 basename → 落盘名）。
/// v0.2.21：zip 条目与 参照实现 2.8.2 APK lib/arm64-v8a **逐文件同名同字节**。
/// v0.2.22（用户指令「跟 参照实现 完全一样」）：落盘名同步对齐 参照实现 —— 参照实现 APK
/// 里磁盘名就是 libzink_dri.so，解包不再改名。发现链实锤（本会话反汇编
/// amethyst kopper_zink 构建的 libEGL_mesa.so）：Mesa 23.0.4 补丁版
/// loader_open_driver_lib 按 search_path_vars = {LIBGL_DRIVERS_PATH,
/// LD_LIBRARY_PATH} 逐目录尝试 dir/tls/<name>_dri.so → dir/<name>_dri.so
/// → dir/lib<name>_dri.so（第三式为该构建新增），driver_name=zink
///（MESA_LOADER_DRIVER_OVERRIDE）→ 命中 libzink_dri.so；该库的
/// DT_SONAME=libgallium_dri.so 只是链接器内部标识，与磁盘名无关。
///（历史：v0.2.19 前白名单配着 IronizedZink APK 写、v0.2.20/21 落盘改名
/// libgallium_dri.so —— 均非 参照实现 本尊布局，v0.2.22 纠正。）
const ZINK_ZIP_LIBS: &[(&str, &str)] = &[
    ("libEGL_mesa.so", "libEGL_mesa.so"),
    ("libglapi.so", "libglapi.so"),
    ("libglxshim.so", "libglxshim.so"),
    ("libzink_dri.so", "libzink_dri.so"),
    ("libcutils.so", "libcutils.so"),
    ("libc++_shared.so", "libc++_shared.so"),
];

const URL_GL4ES_ZIP: &str = "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/renderer-gl4es-aarch64.zip";
const URL_NGGL4ES_ZIP: &str = "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/renderer-nggl4es-aarch64.zip";
const URL_PANFROST_ZIP: &str = "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/renderer-panfrost-aarch64.zip";
const URL_FREEDRENO_ZIP: &str = "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/renderer-freedreno-aarch64.zip";
const URL_VIRGL_ZIP: &str = "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/renderer-virgl-aarch64.zip";
const URL_ANGLE_ZIP: &str = "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/renderer-angle-aarch64.zip";
const URL_VGPU_ZIP: &str = "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/renderer-vgpu-aarch64.zip";

/// 渲染器目录（编排契约：唯一权威）。
pub fn catalog() -> &'static [RendererSpec] {
    &[
        RendererSpec {
            id: "nggl4es",
            name: "Krypton Wrapper (NG-GL4ES)",
            // v0.2.38 修复「切换不了渲染器」（实机 launch-1796045020：
            // QUARTZ_RENDERER_EGL_FAIL:eglGetDisplay 符号缺失 → 永远回退
            // MobileGlues）：Krypton 不带 EGL wrapper —— 参照实现
            // NGGL4ESRenderer 无 POJAVEXEC_EGL，EGL 走系统 libEGL（真 GLES3
            // 上下文），gl* 符号经 -Dorg.lwjgl.opengl.libname 从本库解析。
            // egl_lib = "libEGL.so" = 系统 EGL 特殊值（按名 dlopen，
            // 不落渲染层目录）。
            egl_lib: "libEGL.so",
            gl_lib: "libng_gl4es.so",
            note: "GL4ES 增强分支，GLES3 直转；高版本支持至 26.2（新机型推荐）",
            source: Some(PackSource::ZipExtract(
                URL_NGGL4ES_ZIP,
                &[
                    ("libng_gl4es.so", "libng_gl4es.so"),
                    ("libshaderconv.so", "libshaderconv.so"),
                    ("libc++_shared.so", "libc++_shared.so"),
                ],
            )),
            // 预载顺序 = 依赖拓扑：libc++_shared（shaderconv 的 NEEDED）->
            // shaderconv（libng_gl4es 运行期按名 dlopen，同目录预载后全局
            // 命中）。主库本体经 -Dorg.lwjgl.opengl.libname 加载，不在预载清单。
            preload: &["libc++_shared.so", "libshaderconv.so"],
            size_hint: "约 9 MB",
            rev: 0,
        },
        RendererSpec {
            id: "gl4es",
            name: "Holy GL4ES",
            // v0.2.38：同 nggl4es —— libgl4es_114.so（Pojav v3_openjdk 构建）
            // 也不导出 EGL 符号（readelf 实测仅 gl*），参照实现 GL4ESRenderer
            // 同样无 POJAVEXEC_EGL，EGL 走系统 libEGL。原配置预检必败，
            // 与 nggl4es 同为「切换不了渲染器」的根因。
            egl_lib: "libEGL.so",
            gl_lib: "libgl4es_114.so",
            note: "GL2.1→GLES2，老版本/低配兜底",
            source: Some(PackSource::ZipExtract(
                URL_GL4ES_ZIP,
                &[("libgl4es_114.so", "libgl4es_114.so")],
            )),
            preload: &[],
            size_hint: "约 2.5 MB",
            rev: 0,
        },
        RendererSpec {
            id: "mobileglues",
            name: "MobileGlues",
            egl_lib: "libmobileglues.so",
            gl_lib: "libmobileglues.so",
            note: "GLES3.2 直转，1.20.x 兼容好（官方 Release APK 提取）",
            source: Some(PackSource::ApkExtract(MOBILEGLUES_APK, &[])),
            preload: &[],
            size_hint: "约 30 MB",
            rev: 0,
        },
        RendererSpec {
            id: "mobilegl",
            name: "MobileGL",
            // v0.2.44（用户点名）：桌面 GL 3.2 Core 实现（MobileGL-Dev/MobileGL，
            // 非 MobileGlues）。单库导出 EGL+GL（与 MobileGlues 同构），POJAV_RENDERER
            // 走 opengles_mobilegl 通用 GLES 桥分支，POJAVEXEC_EGL 指本库。
            // 白名单只取 MobileGL 两件 —— trace_replay_runner（8.8MB apitrace
            // 回放器）与启动无关，不进安装目录。
            egl_lib: "libMobileGL.so",
            gl_lib: "libMobileGL.so",
            note: "桌面 GL 3.2 实现（DirectVulkan/GLES 双后端，光影档；官方插件 APK 提取）",
            source: Some(PackSource::ApkExtract(
                MOBILEGL_APK,
                &[
                    ("libMobileGL.so", "libMobileGL.so"),
                    ("libMobileGLServer.so", "libMobileGLServer.so"),
                ],
            )),
            preload: &[],
            size_hint: "约 9 MB",
            rev: 0,
        },
        RendererSpec {
            id: "angle",
            name: "ANGLE",
            egl_lib: "libEGL_angle.so",
            gl_lib: "libGLESv2_angle.so",
            note: "GL→Vulkan（Google 官方转译层，1.17+ 基础档）",
            source: Some(PackSource::ZipExtract(
                URL_ANGLE_ZIP,
                &[
                    ("libEGL_angle.so", "libEGL_angle.so"),
                    ("libGLESv2_angle.so", "libGLESv2_angle.so"),
                ],
            )),
            preload: &[],
            size_hint: "约 8 MB",
            rev: 0,
        },
        RendererSpec {
            id: "vgpu",
            name: "VGPU",
            egl_lib: "libvgpu.so",
            gl_lib: "libvgpu.so",
            note: "轻量 GL2.1→GLES 兜底",
            source: Some(PackSource::ZipExtract(
                URL_VGPU_ZIP,
                &[("libvgpu.so", "libvgpu.so")],
            )),
            preload: &[],
            size_hint: "约 1.2 MB",
            rev: 0,
        },
        RendererSpec {
            id: "zink",
            name: "Zink",
            egl_lib: "libEGL_mesa.so",
            gl_lib: "libglxshim.so",
            note: "GL4.6→Vulkan 桌面 GL（Mesa 官方构建，Sodium/光影推荐档；需设备 Vulkan 1.1+）",
            source: Some(PackSource::ZipExtract(ZINK_PACK_ZIP, ZINK_ZIP_LIBS)),
            // 预载顺序 = 依赖拓扑：libc++_shared（cutils 的 NEEDED）-> cutils ->
            // glapi -> glxshim（桌面 GL 符号表）-> zink DRI 驱动（参照实现 磁盘名
            // libzink_dri.so；参照实现 本尊等价动作 = Java 侧 dlopen libglxshim +
            // Mesa loader 按 LD_LIBRARY_PATH 搜 libzink_dri.so）。链路任一
            // 缺失都会让 libEGL_mesa dlopen 失败（v9 实机根因）。
            // v0.2.23：libcutils.so 无 DT_SONAME，DT_NEEDED 按名解析不走
            // 本目录预载（:game 的 clns 搜索路径 = nativeLibraryDir，进程
            // 创建时冻结）—— 由 APK jniLibs 携带同款文件命中（参照实现 同款，
            // 见 zink_libcutils_jni_libs_contract 测试）。
            preload: &[
                "libc++_shared.so",
                "libcutils.so",
                "libglapi.so",
                "libglxshim.so",
                "libzink_dri.so",
            ],
            size_hint: "约 15 MB",
            rev: ZINK_PACK_REV,
        },
        RendererSpec {
            id: "freedreno",
            name: "Freedreno (Adreno)",
            // OSM 桥渲染层：egl/gl 库均指向 libOSMesa 本体（is_installed 完整性
            // 检查复用；无 EGL 实现 —— OSMesa 直接离屏渲染 + ANativeWindow 呈现）。
            egl_lib: "libOSMesa_8.so",
            gl_lib: "libOSMesa_8.so",
            note: "Gallium freedreno（Adreno 开源驱动），OSMesa 桥直出，支持至 26.2",
            source: Some(PackSource::ZipExtract(
                URL_FREEDRENO_ZIP,
                &[("libOSMesa_8.so", "libOSMesa_8.so")],
            )),
            preload: &["libOSMesa_8.so"],
            size_hint: "约 15 MB",
            rev: 0,
        },
        RendererSpec {
            id: "panfrost",
            name: "Panfrost (Mali)",
            egl_lib: "libOSMesa_2300d.so",
            gl_lib: "libOSMesa_2300d.so",
            note: "Gallium panfrost（Mali 开源驱动），OSMesa 桥直出，1.21.4 内",
            source: Some(PackSource::ZipExtract(
                URL_PANFROST_ZIP,
                &[("libOSMesa_2300d.so", "libOSMesa_2300d.so")],
            )),
            preload: &["libOSMesa_2300d.so"],
            size_hint: "约 15 MB",
            rev: 0,
        },
        RendererSpec {
            id: "virgl",
            name: "VirGLRenderer",
            egl_lib: "libOSMesa_2121.so",
            gl_lib: "libOSMesa_2121.so",
            note: "VirGL 主机端渲染回传（vtest 服务直出，GLES3 主机），支持至 26.2",
            source: Some(PackSource::ZipExtract(
                URL_VIRGL_ZIP,
                &[
                    ("libOSMesa_2121.so", "libOSMesa_2121.so"),
                    ("libvirgl_test_server.so", "libvirgl_test_server.so"),
                ],
            )),
            preload: &["libOSMesa_2121.so", "libvirgl_test_server.so"],
            size_hint: "约 20 MB",
            rev: 0,
        },
    ]
}

/// v0.2.17：Turnip（Mesa freedreno Vulkan ICD，KGSL 内核后端）—— 骁龙 zink
/// 的免 root Vulkan 驱动包。不属于可选渲染层（无 EGL 实现，仅作 zink 的
/// Vulkan 设备供给），因此不进 [`catalog`]（UI 不列出、set_active 拒绝）。
/// 来源：本仓 CI（scripts/build_turnip.sh）从 mesa-26.3.1 自建 —— 社区
/// 预编译（FCL/参照实现）按 mesa 的 vulkan-android.sym 只导 HAL `HMI` 入口，
/// Termux 构建缺 Android WSI，均不能被 VULKAN_PTR 直连消费端使用；
/// 我们的补丁（mesa-turnip-plain-gpa.patch）同时导出
/// vk_icdGetInstanceProcAddr + vkGetInstanceProcAddr（IronizedZink 只
/// dlsym 后者）。
const TURNIP_ZIP: &str = "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/renderer-turnip-aarch64.zip";

/// turnip 伪渲染层 pack id（不进 catalog，见上）。
pub const TURNIP_PACK_ID: &str = "turnip";

static TURNIP_SPEC: RendererSpec = RendererSpec {
    id: TURNIP_PACK_ID,
    name: "Turnip (Adreno)",
    // egl/gl 指向驱动库本体仅为复用 is_installed 完整性检查（egl==gl ==
    // 只检一个文件）；turnip 不走 EGL 加载路径。
    egl_lib: "libvulkan_freedreno.so",
    gl_lib: "libvulkan_freedreno.so",
    note: "Mesa freedreno Vulkan ICD（KGSL）—— zink 的骁龙免 root 驱动（内部包）",
    source: Some(PackSource::ZipExtract(TURNIP_ZIP, &[])),
    preload: &[],
    size_hint: "约 17 MB",
    rev: 0,
};

// ---------------------------------------------------------------------------
// iOS aarch64 渲染器 pack 规格（M-i2，规格先行 —— 二进制待收编）
//
// 数据结构与 Android [`catalog`] 完全同构（同一 RendererSpec），三条按计划
// 文档 §5 M-i2 第 2 条口径：MobileGL-MoltenVK（Vulkan 直连，主推）+ zink +
// gl4es。目录约定一致：runtime_dir()/renderers/<id>/（iOS 沙盒，dlopen 可用）。
//
// 诚实原则：runtime-assets 尚无 iOS 渲染器二进制（renderer-mobilegl-aarch64
// APK 收编模式需要 macOS/iOS 工具链制品，属 M-i2 实机阶段），故三条目的
// `source` 全部为 None —— 这正是现有「已收录/待收编」表达（UI specAvailable
// = source.is_some()；download_and_install 对 None 报「下载源待接入」）。
// 绝不伪造 SHA256/字节大小/下载源；真实收编（有制品 + SHA）时把 source 换成
// 对应 PackSource 即自动接入下载/校验链，无需改其它代码。
//
// pack id 用 `ios-` 前缀与 Android 目录隔离：spec_for/set_active 只查 Android
// 目录，iOS 条目不会被非 iOS 平台误选；iOS 侧查询统一走 [`spec_for_ios_renderer`]。
// egl_lib 是 dylib 命名（与 quartz-bridge ios_bridge.rs egl_lib_for_pack 映射
// 同源，两侧测试双向钉死）。
// ---------------------------------------------------------------------------

// Prisma-Minecraft-iOS-Launcher2 官方渲染器与插件仓库在线源
const PRISMA2_RAW_BASE: &str = "https://raw.githubusercontent.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/main";
const QUARTZ_IOS_NATIVES_RAW: &str = "https://raw.githubusercontent.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/main/apps/shell-tauri/src-tauri/gen/apple/ios-lwjgl/natives/26.2";

const IOS_MOLTENVK_FILES: &[(&str, &str)] = &[(
    "https://raw.githubusercontent.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/main/Natives/resources/Frameworks/libMoltenVK.dylib",
    "libMoltenVK.dylib",
)];
const IOS_MOBILEGL_FILES: &[(&str, &str)] = &[
    (
        "https://raw.githubusercontent.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/main/Natives/resources/Frameworks/libMobileGL.dylib",
        "libMobileGL.dylib",
    ),
    (
        "https://raw.githubusercontent.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/main/Natives/resources/Frameworks/libMoltenVK.dylib",
        "libMoltenVK.dylib",
    ),
];
const IOS_MOBILEGLUES_PLUGIN_ZIP: &str = "https://raw.githubusercontent.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/main/renderer-repo/plugins/mobileglues-2.0.22.zip";
const IOS_ZINK26_PLUGIN_ZIP: &str = "https://raw.githubusercontent.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/main/renderer-repo/plugins/zink26-26.3.1.zip";
const IOS_MOBILEGL2611_PLUGIN_ZIP: &str = "https://raw.githubusercontent.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/main/renderer-repo/plugins/mobilegl2611-dev261101.zip";
const IOS_ZINK25_FILES: &[(&str, &str)] = &[(
    "https://raw.githubusercontent.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/main/Natives/resources/Frameworks/libOSMesa.8.dylib",
    "libOSMesa.8.dylib",
)];
const IOS_METALLUM_FILES: &[(&str, &str)] = &[
    (
        "https://raw.githubusercontent.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/main/Natives/resources/Frameworks/libmetallum.dylib",
        "libmetallum.dylib",
    ),
    (
        "https://raw.githubusercontent.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/main/JavaApp/libs/others/metallum_agent.jar",
        "metallum_agent.jar",
    ),
];
const IOS_MITHRIL_FILES: &[(&str, &str)] = &[(
    "https://raw.githubusercontent.com/Gsjsjzhznsz/Prisma-Minecraft-iOS-Launcher2/main/Natives/resources/Frameworks/libmithril.dylib",
    "libmithril.dylib",
)];
const IOS_ANGLE_FILES: &[(&str, &str)] = &[
    (
        "https://raw.githubusercontent.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/main/apps/shell-tauri/src-tauri/gen/apple/ios-lwjgl/natives/26.2/libtinygl4angle.dylib",
        "libtinygl4angle.dylib",
    ),
    (
        "https://raw.githubusercontent.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/main/apps/shell-tauri/src-tauri/gen/apple/ios-lwjgl/natives/26.2/libEGL.dylib",
        "libEGL.dylib",
    ),
    (
        "https://raw.githubusercontent.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/main/apps/shell-tauri/src-tauri/gen/apple/ios-lwjgl/natives/26.2/libGLESv2.dylib",
        "libGLESv2.dylib",
    ),
];
const IOS_NGGL4ES_FILES: &[(&str, &str)] = &[
    (
        "https://raw.githubusercontent.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/main/apps/shell-tauri/src-tauri/gen/apple/ios-lwjgl/natives/26.2/libgl4eszl2.dylib",
        "libgl4eszl2.dylib",
    ),
    (
        "https://raw.githubusercontent.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/main/apps/shell-tauri/src-tauri/gen/apple/ios-lwjgl/natives/26.2/libEGL.dylib",
        "libEGL.dylib",
    ),
];

/// 随包内置的主力渲染器；其余全部走在线按需下载。
pub const BUNDLED_RENDERER_IDS_ANDROID: &[&str] = &["mobilegl", "zink", "nggl4es"];
pub const BUNDLED_RENDERER_IDS_IOS: &[&str] = &[
    "ios-moltenvk",
    "ios-mobilegl-moltenvk",
    "ios-zink",
    "ios-metallum",
    "ios-mithril",
    "ios-angle",
    "ios-nggl4es",
];

/// 判断渲染器是否属于随包内置渲染器。
pub fn is_bundled_renderer(id: &str) -> bool {
    let _ = (PRISMA2_RAW_BASE, QUARTZ_IOS_NATIVES_RAW);
    BUNDLED_RENDERER_IDS_ANDROID.contains(&id) || BUNDLED_RENDERER_IDS_IOS.contains(&id)
}

/// 当前平台专属渲染器目录（Android 与 iOS 严格分离）。
pub fn catalog_for_current_platform() -> &'static [RendererSpec] {
    #[cfg(target_os = "ios")]
    {
        catalog_ios()
    }
    #[cfg(not(target_os = "ios"))]
    {
        catalog()
    }
}

/// 当前平台默认渲染器 ID。
pub fn default_active_id() -> &'static str {
    #[cfg(target_os = "ios")]
    {
        "ios-mobilegl-moltenvk"
    }
    #[cfg(not(target_os = "ios"))]
    {
        "gl4es"
    }
}

/// iOS 专属渲染器目录（收录 Prisma-Minecraft-iOS-Launcher2 全部渲染器与插件仓库，均支持在线下载）。
pub fn catalog_ios() -> &'static [RendererSpec] {
    &[
        RendererSpec {
            id: "ios-moltenvk",
            name: "MoltenVK (原生 Vulkan 1.4.3)",
            egl_lib: "libMoltenVK.dylib",
            gl_lib: "libMoltenVK.dylib",
            note: "MC 26.2+/26.3+/26.4 原生 Vulkan 后端直通 Apple Metal（零 GL 转译开销）",
            source: Some(PackSource::Raw(IOS_MOLTENVK_FILES)),
            preload: &[],
            size_hint: "~16 MB（内置 / 在线下载）",
            rev: 1,
        },
        RendererSpec {
            id: "ios-mobilegl-moltenvk",
            name: "MobileGL (dev261207 / Vulkan)",
            egl_lib: "libMobileGL.dylib",
            gl_lib: "libMobileGL.dylib",
            note: "Prisma2 最新桌面 GL→MoltenVK 直连（1.17–26.4 通用主力档）",
            source: Some(PackSource::Raw(IOS_MOBILEGL_FILES)),
            preload: &[],
            size_hint: "~20 MB（内置 / 在线下载）",
            rev: 2,
        },
        RendererSpec {
            id: "ios-mobileglues",
            name: "MobileGlues (插件 2.0.22)",
            egl_lib: "libmobileglues.dylib",
            gl_lib: "libmobileglues.dylib",
            note: "Prisma2 渲染器插件仓库：GLSL→SPIR-V→Metal，高版本光影与 Mod 兼容",
            source: Some(PackSource::ZipExtract(
                IOS_MOBILEGLUES_PLUGIN_ZIP,
                &[("libmobileglues.dylib", "libmobileglues.dylib")],
            )),
            preload: &[],
            size_hint: "~1.5 MB（在线下载）",
            rev: 1,
        },
        RendererSpec {
            id: "ios-zink26",
            name: "Zink Mesa 26.3.1 (插件)",
            egl_lib: "libOSMesa26.dylib",
            gl_lib: "libOSMesa26.dylib",
            note: "Prisma2 渲染器插件仓库：新版 Mesa 26.3.1 Zink→MoltenVK（光影 / Sodium）",
            source: Some(PackSource::ZipExtract(
                IOS_ZINK26_PLUGIN_ZIP,
                &[("libOSMesa26.dylib", "libOSMesa26.dylib")],
            )),
            preload: &[],
            size_hint: "~3.6 MB（在线下载）",
            rev: 1,
        },
        RendererSpec {
            id: "ios-zink",
            name: "Zink Mesa 25.0.7 (OSMesa)",
            egl_lib: "libOSMesa.8.dylib",
            gl_lib: "libOSMesa.8.dylib",
            note: "经典 Mesa 25.0.7 Zink→MoltenVK（稳定兼容 GL4.1+ 与光影）",
            source: Some(PackSource::Raw(IOS_ZINK25_FILES)),
            preload: &[],
            size_hint: "~8 MB（内置 / 在线下载）",
            rev: 2,
        },
        RendererSpec {
            id: "ios-mobilegl2611",
            name: "MobileGL 2611 (插件 dev261101)",
            egl_lib: "libMobileGL.dylib",
            gl_lib: "libMobileGL.dylib",
            note: "Prisma2 渲染器插件仓库：11 月稳定版 MobileGL（旧版回退档）",
            source: Some(PackSource::ZipExtract(
                IOS_MOBILEGL2611_PLUGIN_ZIP,
                &[("libMobileGL.dylib", "libMobileGL.dylib")],
            )),
            preload: &[],
            size_hint: "~4.9 MB（在线下载）",
            rev: 1,
        },
        RendererSpec {
            id: "ios-metallum",
            name: "Metallum (原生 Metal)",
            egl_lib: "libmetallum.dylib",
            gl_lib: "libmetallum.dylib",
            note: "OpenGL 直转 Apple Metal（自带 metallum_agent.jar，支持 Sodium/Iris）",
            source: Some(PackSource::Raw(IOS_METALLUM_FILES)),
            preload: &[],
            size_hint: "~4 MB（内置 / 在线下载）",
            rev: 1,
        },
        RendererSpec {
            id: "ios-mithril",
            name: "Mithril (Metal 渲染器)",
            egl_lib: "libmithril.dylib",
            gl_lib: "libmithril.dylib",
            note: "轻量级 Apple Metal 桌面 GL 渲染器（实验性能档）",
            source: Some(PackSource::Raw(IOS_MITHRIL_FILES)),
            preload: &[],
            size_hint: "~3 MB（内置 / 在线下载）",
            rev: 1,
        },
        RendererSpec {
            id: "ios-angle",
            name: "ANGLE (Metal GLES)",
            egl_lib: "libEGL.dylib",
            gl_lib: "libtinygl4angle.dylib",
            note: "TinyGL4ANGLE + MetalANGLE，兼容 GLES3 场景与中旧版本",
            source: Some(PackSource::Raw(IOS_ANGLE_FILES)),
            preload: &[],
            size_hint: "~8 MB（内置 / 在线下载）",
            rev: 1,
        },
        RendererSpec {
            id: "ios-nggl4es",
            name: "NG-GL4ES (GL4ES-ZL2)",
            egl_lib: "libEGL.dylib",
            gl_lib: "libgl4eszl2.dylib",
            note: "新一代 GL4ES 转译，1.16 及以下老版本首选（轻量省电）",
            source: Some(PackSource::Raw(IOS_NGGL4ES_FILES)),
            preload: &[],
            size_hint: "~3 MB（内置 / 在线下载）",
            rev: 2,
        },
    ]
}

/// 按 id 查找 iOS 渲染器规格（iOS 壳层/显示桥接线入口；Android 目录不参与）。
pub fn spec_for_ios_renderer(id: &str) -> Option<&'static RendererSpec> {
    catalog_ios().iter().find(|s| s.id == id)
}

/// iOS 渲染器是否具备在线下载源。
pub fn ios_renderer_downloadable(id: &str) -> bool {
    spec_for_ios_renderer(id)
        .map(|s| s.source.is_some())
        .unwrap_or(false)
}

/// 查找 iOS 随包内置渲染器目录（优先检查 `<bundle>/renderers/<id>` 与 `<bundle>/ios-lwjgl/natives/26.2`）。
pub fn ios_bundled_renderer_dir(id: &str) -> Option<PathBuf> {
    let spec = spec_for_ios_renderer(id)?;
    let exe = std::env::current_exe().ok()?;
    let bundle = exe.parent()?;
    for cand in [
        bundle.join("renderers").join(id),
        bundle.join("ios-lwjgl").join("natives").join("26.2"),
    ] {
        if cand.join(spec.gl_lib).exists() {
            return Some(cand);
        }
    }
    None
}

/// iOS 渲染器就绪状态：优先命中随包内置（MobileGL/Zink/NGGL4ES），否则检查在线下载落盘目录。
pub fn ios_renderer_available(id: &str) -> bool {
    spec_for_ios_renderer(id).is_some()
        && (ios_bundled_renderer_dir(id).is_some() || is_installed(id))
}

/// turnip 驱动库落盘路径。
pub fn turnip_driver_lib() -> PathBuf {
    install_dir(TURNIP_PACK_ID).join("libvulkan_freedreno.so")
}

/// 主机侧门控：免 root Adreno 的 KGSL 设备节点存在。
/// Mali 等其它 GPU 无此节点 —— 不下载不探测，行为与 v0.2.16 一致。
pub fn turnip_host_gate() -> bool {
    Path::new("/dev/kgsl-3d0").exists()
}

/// 按 id 查找（仅 Android 目录与 Turnip 驱动，隔离 iOS 条目）。
pub fn spec_for(id: &str) -> Option<&'static RendererSpec> {
    if id == TURNIP_PACK_ID {
        return Some(&TURNIP_SPEC);
    }
    catalog().iter().find(|s| s.id == id)
}

/// 按 id 在全平台渲染器目录中查找（Android + Turnip + iOS 在线渲染器）。
pub fn spec_for_any(id: &str) -> Option<&'static RendererSpec> {
    spec_for(id).or_else(|| spec_for_ios_renderer(id))
}

/// 渲染层安装目录：runtime_dir()/renderers/<id>。
pub fn install_dir(id: &str) -> PathBuf {
    paths::runtime_dir().join("renderers").join(id)
}

/// OSM/VirGL 族判据（v0.2.41）：panfrost / freedreno / virgl 三个渲染层的
/// egl_lib 字段语义是「仅为复用 is_installed 完整性检查」而指向 OSMesa 本体，
/// 库本身不导出 EGL —— EGL 由桥内部经系统 libEGL 初始化（quartz-bridge
/// osm_bridge 的 gallium / virgl 分支，参照实现 egl_bridge.c 同语义）。
/// EGL 预检与 POJAVEXEC_EGL 跳过判据（启动路径）共用本函数，防双源漂移。
pub fn is_osm_family(id: &str) -> bool {
    matches!(id, "panfrost" | "freedreno" | "virgl")
}

/// v0.2.38 起部分渲染器 egl_lib = 系统 EGL 特殊值：gl4es / nggl4es 的包装器
/// 库不带 EGL 实现（readelf 实证无 EGL 导出），参照实现 NGGL4ESRenderer /
/// GL4ESRenderer 同款走系统 libEGL —— 按裸名 dlopen，不落渲染层目录。
pub const SYSTEM_EGL_LIB: &str = "libEGL.so";

/// egl_lib 里真正需要落盘的部分：系统 EGL 特殊值返回 None（完整性校验跳过）。
///
/// v0.2.39 修复 v0.2.38 回归（实机「各种资源依旧不行」）：is_installed 与安装
/// 后校验都按 `dir.join(egl_lib).exists()` 判完整性，而系统特殊值故意不落盘
/// → 永假 —— gl4es / nggl4es 永远显示「未安装」、安装必报
/// 「渲染层安装不完整（缺 libEGL.so）」、启动 ensure 走同一死循环。
pub fn egl_lib_on_disk(spec: &RendererSpec) -> Option<&'static str> {
    if spec.egl_lib == SYSTEM_EGL_LIB {
        None
    } else {
        Some(spec.egl_lib)
    }
}

/// 安装完整性：EGL 库、GL 库与全部预载依赖（preload 清单）均存在。
/// v0.2.4 修复：旧版只查 egl/gl 两库 —— zink 白名单后补的 libc++_shared.so
/// 在旧设备残缺包上探测不到，预载链断裂（EGL 初始化 0x3001）→ 启动即崩 255。
/// 预载清单任一缺失即判未安装，ensure_renderer 会在启动前自动重装。
pub fn is_installed(id: &str) -> bool {
    let Some(spec) = spec_for_any(id) else {
        return false;
    };
    let dir = install_dir(id);
    // v0.2.39：系统 EGL 特殊值（libEGL.so）不落盘，不参与磁盘校验。
    let egl_ok = egl_lib_on_disk(spec)
        .map(|e| dir.join(e).exists())
        .unwrap_or(true);
    if egl_ok && dir.join(spec.gl_lib).exists() && spec.preload.iter().all(|p| dir.join(p).exists())
    {
        // v0.2.20：包代数标记 —— rev > 0 的包要求 .pack-rev 存在且匹配
        //（制品/来源变更后旧装包自动失效，ensure_renderer 启动前自动重装）
        if spec.rev > 0 {
            return std::fs::read_to_string(dir.join(".pack-rev"))
                .map(|t| t.trim() == spec.rev.to_string())
                .unwrap_or(false);
        }
        return true;
    }
    false
}

/// 当前选中的渲染器 id（进程级；落盘于 game_root()/renderer.json）。
static ACTIVE: Mutex<Option<String>> = Mutex::new(None);

/// 持久化路径。
fn active_file() -> PathBuf {
    paths::game_root().join("renderer.json")
}

fn spec_for_current_platform(id: &str) -> Option<&'static RendererSpec> {
    catalog_for_current_platform().iter().find(|s| s.id == id)
}

/// 读取当前平台选中的渲染器（Android 与 iOS 严格隔离）。
pub fn active() -> String {
    if let Some(a) = ACTIVE.lock().ok().and_then(|g| g.clone()) {
        if spec_for_current_platform(&a).is_some() {
            return a;
        }
    }
    if let Ok(text) = std::fs::read_to_string(active_file()) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Some(id) = v["id"].as_str() {
                if spec_for_current_platform(id).is_some() {
                    *ACTIVE.lock().unwrap() = Some(id.to_string());
                    return id.to_string();
                }
            }
        }
    }
    default_active_id().to_string()
}

/// 选中渲染器并落盘（仅允许选择当前平台目录中的渲染器）。
pub fn set_active(id: &str) -> Result<()> {
    // v0.2.17：turnip 是 zink 的内部 Vulkan 驱动包（无 EGL 实现），
    // 选它会走坏 launch 流程 —— 明确拒绝。
    if id == TURNIP_PACK_ID {
        return Err(Error::Other(
            "turnip 是 zink 的内部 Vulkan 驱动包，不能作为渲染层直接使用".into(),
        ));
    }
    if spec_for_current_platform(id).is_none() {
        return Err(Error::Other(format!("当前平台不支持该渲染器：{id}")));
    }
    *ACTIVE.lock().unwrap() = Some(id.to_string());
    let json = serde_json::json!({ "id": id });
    std::fs::write(active_file(), serde_json::to_string(&json)?)?;
    Ok(())
}

/// 启动期环境变量（与 Pojav/FCL 行业默认一致）。
/// 解析 Minecraft 版本号为 `(major, minor, patch)`：
/// 支持 `1.5.2`、`1.20.4`、`1.21.11`、`26.1`、`26.3`、以及
/// `fabric-loader-0.16.0-1.21.1`、`1.20.1-forge-47.2.0`、`24w14a` 等复合 ID。
pub fn parse_mc_version_tuple(version_id: &str) -> Option<(u32, u32, u32)> {
    let mut best: Option<(u32, u32, u32)> = None;
    for token in version_id.split(|c: char| !c.is_ascii_alphanumeric() && c != '.') {
        let t = token.trim_matches('.');
        if t.is_empty() {
            continue;
        }
        // Snapshot format e.g. 24w14a -> treat as 1.21.x; 26w01a -> 26.1.0
        if let Some(w_pos) = t.find('w') {
            if w_pos == 2 {
                if let Ok(yy) = t[..2].parse::<u32>() {
                    if yy >= 26 {
                        return Some((yy, 1, 0));
                    } else if yy >= 21 {
                        best = Some((1, 20, 0));
                    }
                }
            }
        }
        let parts: Vec<&str> = t.split('.').collect();
        if parts.len() >= 2 && parts.len() <= 3 {
            if let (Ok(maj), Ok(min)) = (parts[0].parse::<u32>(), parts[1].parse::<u32>()) {
                let pat = parts.get(2).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
                // Match Minecraft 1.x(.y) or 26.x(.y)+ (skip loader versions like 0.16.0 or 47.2.0)
                if maj == 1 && min <= 25 {
                    best = Some((maj, min, pat));
                } else if (26..=40).contains(&maj) {
                    best = Some((maj, min, pat));
                }
            }
        }
    }
    best
}

/// 按 Minecraft 版本与目标平台解析最终兼容渲染器（iOS 对齐 Prisma2，Android 对齐 FCL/ZL2）。
/// 返回 `(resolved_id, Option<回退原因说明>)`。若用户已选渲染器与当前 MC 版本兼容，原样返回。
pub fn resolve_effective_renderer(
    requested_id: &str,
    mc_version: &str,
    is_ios: bool,
) -> (String, Option<String>) {
    let ver = parse_mc_version_tuple(mc_version);
    if is_ios {
        let Some((maj, min, _pat)) = ver else {
            return (requested_id.to_string(), None);
        };
        // MC <= 1.16.5（固定管线 GL 1.x/2.x）：MobileGL / MoltenVK / Metallum / Mithril 仅支持 GL 3.2 Core / Vulkan
        if maj == 1 && min <= 16 {
            let legacy_ok = matches!(requested_id, "ios-nggl4es" | "ios-angle" | "ios-zink");
            if !legacy_ok {
                return (
                    "ios-nggl4es".to_string(),
                    Some(format!(
                        "MC {mc_version} 使用旧版 OpenGL 1.x/2.x 固定管线，「{requested_id}」仅支持现代 Core/Vulkan，已自动切换为 ios-nggl4es（Prisma2 旧版适配）"
                    )),
                );
            }
            return (requested_id.to_string(), None);
        }
        // MC 1.17 - 1.21.x：原生 Vulkan（ios-moltenvk）仅 MC 26.x+ 支持
        if maj == 1 && min >= 17 {
            if requested_id == "ios-moltenvk" {
                return (
                    "ios-mobilegl-moltenvk".to_string(),
                    Some(format!(
                        "MC {mc_version} 无原生 Vulkan 后端，「ios-moltenvk」仅适用 MC 26.x+，已自动切换为 ios-mobilegl-moltenvk"
                    )),
                );
            }
            return (requested_id.to_string(), None);
        }
        // MC >= 26.1：支持 MoltenVK 原生 Vulkan 及全部现代渲染器
        return (requested_id.to_string(), None);
    }

    // Android（对齐 FCL / ZL2 全版本适配策略）
    let Some((maj, min, pat)) = ver else {
        return (requested_id.to_string(), None);
    };
    let pick_installed = |candidates: &[&str], fallback: &str| -> String {
        for &cid in candidates {
            if is_installed(cid) {
                return cid.to_string();
            }
        }
        fallback.to_string()
    };
    // MC <= 1.16.5：MobileGL / MobileGlues 仅支持 GL 3.2 Core（1.17+）
    if maj == 1 && min <= 16 {
        if matches!(requested_id, "mobilegl" | "mobileglues") {
            let chosen = pick_installed(&["gl4es", "nggl4es", "vgpu", "angle", "zink"], "gl4es");
            return (
                chosen.clone(),
                Some(format!(
                    "MC {mc_version} 需要固定管线 OpenGL 1.x/2.x，「{requested_id}」仅支持 1.17+ Core，已自动切换为 {chosen}（FCL/ZL2 旧版适配）"
                )),
            );
        }
        return (requested_id.to_string(), None);
    }
    // MC 1.17 - 1.21.4：VGPU 仅面向旧版（<= 1.16.5）
    if maj == 1 && (min < 21 || (min == 21 && pat <= 4)) {
        if requested_id == "vgpu" {
            let chosen = pick_installed(&["nggl4es", "mobileglues", "mobilegl", "zink", "gl4es"], "nggl4es");
            return (
                chosen.clone(),
                Some(format!(
                    "MC {mc_version} 需要 OpenGL 3.2+，「vgpu」仅适用 <=1.16.5，已自动切换为 {chosen}"
                )),
            );
        }
        return (requested_id.to_string(), None);
    }
    // MC >= 1.21.5 / 26.x：经典 GL4ES (GLES2) 与 VGPU 不再兼容
    if maj >= 26 || (maj == 1 && min >= 21 && pat >= 5) {
        if matches!(requested_id, "gl4es" | "vgpu") {
            let chosen = pick_installed(&["nggl4es", "mobilegl", "mobileglues", "zink"], "nggl4es");
            return (
                chosen.clone(),
                Some(format!(
                    "MC {mc_version} 需要 GLES3/GL3.2+，「{requested_id}」仅支持至 1.21.4，已自动切换为 {chosen}（FCL/ZL2 新版适配）"
                )),
            );
        }
    }
    (requested_id.to_string(), None)
}

pub fn launch_env(id: &str) -> Vec<(String, String)> {
    match id {
        "gl4es" => vec![
            ("LIBGL_ES".into(), "2".into()),
            ("LIBGL_MIPMAP".into(), "3".into()),
            ("LIBGL_NOINTOVLHACK".into(), "1".into()),
            ("LIBGL_NORMALIZE".into(), "1".into()),
        ],
        // MobileGlues 自带配置文件；这里给桥接层需要的固定语义开关：
        // LIBGL_ES=3 -> EGL 上下文 GLES3（桌面 GL 语义转译的底线，MC 1.17+ 需要）
        "mobileglues" => vec![
            ("MOBILEGLUES_DISABLE_DSA".into(), "1".into()),
            ("LIBGL_ES".into(), "3".into()),
        ],
        // v0.2.44 MobileGL：自带后端选择（DirectVulkan 默认 + DirectGLES 自动
        // 回退 + MOBILEGL_BACKEND_TYPE 显式指定），无需外部开关 —— 与
        // MobileGlues 的 LIBGL_ES 语义不同，Desktop GL 实现不消费该变量。
        "mobilegl" => vec![],
        "vgpu" => vec![("VGPU_NOERROR".into(), "1".into())],
        // Zink/Kopper（v0.2.20 与 参照实现 GameLauncher.kt needsZinkDriverOverride
        // 分支逐项对齐 —— KopperZinkRenderer.mesaBased=true 同源）：
        // - GALLIUM_DRIVER + MESA_LOADER_DRIVER_OVERRIDE=zink 强制 gallium zink 驱动
        //   （参照实现 egl_bridge.c pojavInitOpenGL kopper 分支设 GALLIUM_DRIVER，
        //   Kotlin 侧设 MESA_LOADER_DRIVER_OVERRIDE —— 两边都设，语义一致）
        // - MESA_ANDROID_NO_KMS_SWRAST=1（参照实现 egl_bridge.c 同款）：Mesa android
        //   平台跳过 kms_swrast 探测
        // - MESA_GL_VERSION_OVERRIDE=4.6 / MESA_GLSL_VERSION_OVERRIDE=460：
        //   参照实现 GameLauncher.kt 同款（v0.2.13 曾删除，实锤 参照实现 现行代码就是设，
        //   一模一样原则恢复）
        // - driconf 三项（参照实现 同款环境变量形式）：放宽 GLSL 编译门禁
        // - LIB_MESA_NAME=libglxshim.so：参照实现 mesaBased 渲染器同款（mesa 桥定位）
        // - LIBGL_ES=3：参照实现 KopperZinkRenderer.getRendererEnv 同款
        "zink" => vec![
            ("GALLIUM_DRIVER".into(), "zink".into()),
            ("MESA_LOADER_DRIVER_OVERRIDE".into(), "zink".into()),
            ("MESA_ANDROID_NO_KMS_SWRAST".into(), "1".into()),
            ("MESA_VK_IGNORE_CONFORMANCE_WARNING".into(), "1".into()),
            ("MESA_GL_VERSION_OVERRIDE".into(), "4.6".into()),
            ("MESA_GLSL_VERSION_OVERRIDE".into(), "460".into()),
            ("force_glsl_extensions_warn".into(), "true".into()),
            ("allow_higher_compat_version".into(), "true".into()),
            (
                "allow_glsl_extension_directive_midshader".into(),
                "true".into(),
            ),
            ("LIB_MESA_NAME".into(), "libglxshim.so".into()),
            ("LIBGL_ES".into(), "3".into()),
        ],
        // NG-GL4ES（Krypton Wrapper）：参照 NGGL4ESRenderer.getRendererEnv 1:1
        "nggl4es" => vec![
            ("LIBGL_USE_MC_COLOR".into(), "1".into()),
            ("LIBGL_GL".into(), "31".into()),
            ("LIBGL_ES".into(), "3".into()),
            ("LIBGL_NORMALIZE".into(), "1".into()),
            ("LIBGL_NOERROR".into(), "1".into()),
        ],
        // Freedreno（OSMesa 桥）：参照 FreedrenoRenderer + egl_bridge.c
        // gallium_freedreno 分支 1:1（kgsl 驱动覆写）；LIB_MESA_NAME = OSMesa
        // 本体绝对路径（Quartz 渲染层住数据目录，桥按名 dlopen 需显式路径）。
        "freedreno" => vec![
            ("GALLIUM_DRIVER".into(), "freedreno".into()),
            ("MESA_LOADER_DRIVER_OVERRIDE".into(), "kgsl".into()),
            (
                "LIB_MESA_NAME".into(),
                paths::install_dir_abs("freedreno", "libOSMesa_8.so"),
            ),
        ],
        // Panfrost（OSMesa 桥）：参照 PanfrostRenderer + egl_bridge.c
        // gallium_panfrost 分支 1:1（单文件磁盘缓存）。
        "panfrost" => vec![
            ("GALLIUM_DRIVER".into(), "panfrost".into()),
            ("MESA_DISK_CACHE_SINGLE_FILE".into(), "1".into()),
            (
                "LIB_MESA_NAME".into(),
                paths::install_dir_abs("panfrost", "libOSMesa_2300d.so"),
            ),
        ],
        // VirGL：参照 VirGLRenderer + egl_bridge.c gallium_virgl 分支 1:1
        //（virpipe + 关闭 frontbuffer flush + GL4.3 覆写 + vtest socket）。
        // v0.2.42：socket 落 runtime_dir/virgl/（应用私有内部存储）——原
        // game_root/cache 在 /storage/emulated/0 FUSE 上 ①目录从未创建
        // ②FUSE 文件系统不支持 unix socket bind，实测 ENOENT→服务端起不来→
        // 客户端 lost connection→SIGABRT（launch-1796129407 实机日志）。
        // 与 multiplayer.rs mp_dir 同址语义：内部目录可 bind。
        "virgl" => vec![
            ("GALLIUM_DRIVER".into(), "virpipe".into()),
            ("OSMESA_NO_FLUSH_FRONTBUFFER".into(), "1".into()),
            ("MESA_GL_VERSION_OVERRIDE".into(), "4.3".into()),
            ("MESA_GLSL_VERSION_OVERRIDE".into(), "430".into()),
            (
                "VTEST_SOCKET_NAME".into(),
                paths::runtime_dir()
                    .join("virgl")
                    .join(".virgl_test")
                    .to_string_lossy()
                    .into_owned(),
            ),
            (
                "LIB_MESA_NAME".into(),
                paths::install_dir_abs("virgl", "libOSMesa_2121.so"),
            ),
        ],
        "ios-moltenvk" => vec![
            ("POJAV_RENDERER".into(), "ios-moltenvk".into()),
            ("MVK_CONFIG_FULL_IMAGE_VIEW_SWIZZLE".into(), "1".into()),
        ],
        "ios-mobilegl-moltenvk" | "ios-mobilegl2611" => vec![
            ("POJAV_RENDERER".into(), id.into()),
            ("MOBILEGL_BACKEND_TYPE".into(), "DirectVulkan".into()),
        ],
        "ios-mobileglues" => vec![
            ("POJAV_RENDERER".into(), "ios-mobileglues".into()),
            ("LIBGL_ES".into(), "3".into()),
        ],
        "ios-zink26" | "ios-zink" => vec![
            ("POJAV_RENDERER".into(), id.into()),
            ("GALLIUM_DRIVER".into(), "zink".into()),
            ("MESA_GL_VERSION_OVERRIDE".into(), "4.1".into()),
            ("MESA_GLSL_VERSION_OVERRIDE".into(), "410".into()),
        ],
        "ios-metallum" => vec![
            ("POJAV_RENDERER".into(), "ios-metallum".into()),
        ],
        "ios-mithril" => vec![
            ("POJAV_RENDERER".into(), "ios-mithril".into()),
        ],
        "ios-angle" => vec![
            ("POJAV_RENDERER".into(), "ios-angle".into()),
            ("LIBGL_ES".into(), "3".into()),
        ],
        "ios-nggl4es" => vec![
            ("POJAV_RENDERER".into(), "ios-nggl4es".into()),
            ("LIBGL_ES".into(), "3".into()),
            ("LIBGL_GL".into(), "31".into()),
            ("LIBGL_MIPMAP".into(), "3".into()),
            ("LIBGL_NORMALIZE".into(), "1".into()),
            ("LIBGL_NOERROR".into(), "1".into()),
            ("LIBGL_USE_MC_COLOR".into(), "1".into()),
        ],
        _ => vec![],
    }
}

/// 下载 + 安装（幂等：重装先清空目录）。进度经 mpsc 上报（复用 DownloadProgress）。
pub async fn download_and_install(
    client: &reqwest::Client,
    id: &str,
    progress: tokio::sync::mpsc::Sender<DownloadProgress>,
) -> Result<PathBuf> {
    let Some(spec) = spec_for_any(id) else {
        return Err(Error::Other(format!("未知渲染器：{id}")));
    };
    let Some(source) = &spec.source else {
        return Err(Error::Other(format!(
            "「{}」的下载源待接入（见 renderers.rs 说明）",
            spec.name
        )));
    };

    let dir = install_dir(id);
    let staging = paths::runtime_dir()
        .join("renderers")
        .join(format!(".{id}.staging"));
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging)?;

    // 存储空间前置检查（v8 加固）：下载 + 解压副本，统一按 200MB 下限把关
    crate::space::ensure_free(&dir, 200 * 1024 * 1024, "下载渲染层")
        .map_err(crate::error::Error::Other)?;

    let report = |stage: &str, cur: u64, total: u64, file: String, done: bool| {
        let percent = if total > 0 {
            ((cur as f64 / total as f64) * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        };
        let _ = progress.try_send(DownloadProgress {
            stage: stage.into(),
            current: cur,
            total,
            percent,
            file,
            done,
            error: None,
        });
    };

    match source {
        PackSource::Raw(items) => {
            let mut total: u64 = 0;
            for (url, _) in items.iter() {
                total += head_len_async(client, url).await;
            }
            let mut done_bytes: u64 = 0;
            for (i, (url, name)) in items.iter().enumerate() {
                let resp = crate::mirror::get_stream(client, url).await?;
                let mut file_total = resp.content_length().unwrap_or(0);
                if file_total == 0 {
                    file_total = total.saturating_sub(done_bytes);
                }
                let mut stream = resp;
                let target = staging.join(name);
                let mut buf = tokio::io::BufWriter::new(
                    tokio::fs::File::create(&target)
                        .await
                        .map_err(|e| Error::Other(crate::error::io_context(&e, &target)))?,
                );
                use tokio::io::AsyncWriteExt;
                while let Some(chunk) = crate::mirror::next_chunk(&mut stream).await? {
                    buf.write_all(&chunk)
                        .await
                        .map_err(|e| Error::Other(crate::error::io_context(&e, &target)))?;
                    done_bytes += chunk.len() as u64;
                    report(
                        "renderer-download",
                        done_bytes,
                        total.max(done_bytes),
                        format!("[{}/{}] {}", i + 1, items.len(), name),
                        false,
                    );
                }
                buf.flush().await?;
            }
        }
        PackSource::ZipExtract(url, whitelist) => {
            // 与 ApkExtract 同款下载 + spawn_blocking 提取（zip 内任意路径
            // 按 basename 匹配，root 级平铺的驱动包无需目录约束）
            let resp = crate::mirror::get_stream(client, url).await?;
            let total = resp.content_length().unwrap_or(0);
            let part = staging.parent().unwrap().join(format!(".{id}.zip.part"));
            let mut cur: u64 = 0;
            let mut stream = resp;
            {
                use tokio::io::AsyncWriteExt;
                let mut file = tokio::io::BufWriter::new(
                    tokio::fs::File::create(&part)
                        .await
                        .map_err(|e| Error::Other(crate::error::io_context(&e, &part)))?,
                );
                while let Some(chunk) = crate::mirror::next_chunk(&mut stream).await? {
                    file.write_all(&chunk)
                        .await
                        .map_err(|e| Error::Other(crate::error::io_context(&e, &part)))?;
                    cur += chunk.len() as u64;
                    report("renderer-download", cur, total, format!("{id} zip"), false);
                }
                file.flush().await?;
            }
            let part2 = part.clone();
            let staging2 = staging.clone();
            tokio::task::spawn_blocking(move || extract_zip_libs(&part2, &staging2, whitelist))
                .await
                .map_err(|e| Error::Other(format!("提取线程崩溃：{e}")))??;
            let _ = std::fs::remove_file(&part);
        }
        PackSource::ApkExtract(url, whitelist) => {
            // v0.2.41：主源（本仓预发行版）全候选失败时回退官方源 —— 仅
            // mobileglues 配了 MOBILEGLUES_APK_FALLBACK（其余渲染层 zip 全在
            // 预发行版且有 GH 加速候选链，不再兜底外部链接）。
            // v0.2.44：mobilegl 同模式（官方 plugin APK 兜底）。
            let fallback = match id {
                "mobileglues" => Some(MOBILEGLUES_APK_FALLBACK),
                "mobilegl" => Some(MOBILEGL_APK_FALLBACK),
                _ => None,
            };
            let resp = match crate::mirror::get_stream(client, url).await {
                Ok(r) => r,
                Err(e) => match fallback {
                    Some(fb) => {
                        eprintln!("[quartz] 渲染层主源下载失败（{e}），回退官方源：{fb}");
                        crate::mirror::get_stream(client, fb).await?
                    }
                    None => return Err(e),
                },
            };
            let total = resp.content_length().unwrap_or(0);
            let part = staging.parent().unwrap().join(format!(".{id}.apk.part"));
            let mut cur: u64 = 0;
            let mut stream = resp;
            {
                use tokio::io::AsyncWriteExt;
                let mut file = tokio::io::BufWriter::new(
                    tokio::fs::File::create(&part)
                        .await
                        .map_err(|e| Error::Other(crate::error::io_context(&e, &part)))?,
                );
                while let Some(chunk) = crate::mirror::next_chunk(&mut stream).await? {
                    file.write_all(&chunk)
                        .await
                        .map_err(|e| Error::Other(crate::error::io_context(&e, &part)))?;
                    cur += chunk.len() as u64;
                    report("renderer-download", cur, total, format!("{id} APK"), false);
                }
                file.flush().await?;
            }
            // 提取 arm64 原生库（阻塞线程池；白名单/改名随包定义）
            let part2 = part.clone();
            let staging2 = staging.clone();
            tokio::task::spawn_blocking(move || extract_apk_libs(&part2, &staging2, whitelist))
                .await
                .map_err(|e| Error::Other(format!("提取线程崩溃：{e}")))??;
            let _ = std::fs::remove_file(&part);
        }
    }

    // 落位（原子改名）+ 校验
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    std::fs::rename(&staging, &dir)?;
    // v0.2.20：包代数标记（rev > 0 的包才落，is_installed 按此判定重装）
    if spec.rev > 0 {
        std::fs::write(dir.join(".pack-rev"), spec.rev.to_string())?;
    }
    if !is_installed(id) {
        // v0.2.21：缺什么列什么（此前固定报 egl_lib —— v0.2.20 zink 接缝事故
        // 实为 preload 缺当时落盘名的 zink DRI 驱动（libgallium_dri.so，
        // v0.2.22 已改回 参照实现 原名 libzink_dri.so），用户看到的却是「缺少
        // libEGL_mesa.so」）
        let mut missing: Vec<&str> = Vec::new();
        // v0.2.39：系统 EGL 特殊值不落盘，不进缺失清单（见 egl_lib_on_disk）。
        if let Some(e) = egl_lib_on_disk(spec) {
            if !dir.join(e).exists() {
                missing.push(e);
            }
        }
        if !dir.join(spec.gl_lib).exists() {
            missing.push(spec.gl_lib);
        }
        for p in spec.preload {
            if !dir.join(p).exists() {
                missing.push(p);
            }
        }
        let detail = if missing.is_empty() {
            format!(".pack-rev 标记不符（期望 {}）", spec.rev)
        } else {
            missing.join("、")
        };
        return Err(Error::Other(format!("渲染层安装不完整（缺 {detail}）")));
    }
    report("done", 1, 1, format!("{} 安装完成", spec.name), true);
    Ok(dir)
}

/// HEAD 取 Content-Length（逐候选源尝试；拿不到就 0，进度退化为计数）。
async fn head_len_async(client: &reqwest::Client, url: &str) -> u64 {
    for cand in crate::mirror::candidates(url) {
        let Ok(r) = client.head(&cand).send().await else {
            continue;
        };
        if r.status().is_success() {
            if let Some(len) = r.content_length() {
                return len;
            }
        }
    }
    0
}

/// EGL 库加载前须预载的同目录依赖（空表 = 无）。
pub fn preload_libs(id: &str) -> &'static [&'static str] {
    spec_for_any(id).map(|s| s.preload).unwrap_or(&[])
}

/// v0.2.17：从 zip 提取 .so/.json（basename 匹配，任意目录层级）。
/// whitelist 为空 = 提取全部 .so 与 .json；非空 = 仅 (basename, 落盘名) 列表，
/// v0.2.21 起为硬契约：包内缺任一条目 = Err 点名（制品↔清单错位当场暴露）。
fn extract_zip_libs(zip: &Path, dest: &Path, whitelist: &[(&str, &str)]) -> Result<usize> {
    let file = std::fs::File::open(zip)?;
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(file))?;
    let mut count = 0usize;
    // v0.2.21：白名单命中簿记 —— 非空白名单存在未命中条目即硬失败。
    // v0.2.20 zink 接缝事故：CI 把 zip 条目改名 libgallium_dri.so，App 清单
    // 仍找 libzink_dri.so，这里静默 continue → gallium 驱动未落盘 → 装完才
    // 报「安装不完整」且误报缺失对象。缺什么当场点名。
    let mut matched: Vec<String> = Vec::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(name) = entry.enclosed_name() else {
            continue;
        };
        let name = name.to_string_lossy();
        if !(name.ends_with(".so") || name.ends_with(".dylib") || name.ends_with(".metallib") || name.ends_with(".json")) {
            continue;
        }
        let src_name = name.rsplit('/').next().unwrap_or(&name);
        let out_name = if whitelist.is_empty() {
            src_name
        } else {
            match whitelist.iter().find(|(apk_name, _)| *apk_name == src_name) {
                Some((_, disk_name)) => {
                    matched.push(src_name.to_string());
                    *disk_name
                }
                None => continue,
            }
        };
        let out = dest.join(out_name);
        let mut out_file = std::fs::File::create(&out)?;
        std::io::copy(&mut entry, &mut out_file)?;
        count += 1;
    }
    // v0.2.21：非空白名单 = 制品↔清单契约，缺任一条目即硬失败
    //（v0.2.20 zink 接缝事故回归防线：CI 制品改名/裁剪而清单没跟上时，
    // 下载环节当场点名，不再拖到「安装不完整」且误报缺失对象）
    if !whitelist.is_empty() {
        let missing: Vec<&str> = whitelist
            .iter()
            .map(|(s, _)| *s)
            .filter(|s| !matched.iter().any(|m| m.as_str() == *s))
            .collect();
        if !missing.is_empty() {
            return Err(Error::Other(format!(
                "渲染层包与提取清单不符（包内缺：{}）—— 制品与白名单未对齐",
                missing.join("、")
            )));
        }
    }
    Ok(count)
}

/// 从 APK 提取 lib/arm64-v8a/*.so。whitelist 为空 = 全部提取；
/// 非空 = 仅提取 (APK 内文件名, 落盘文件名) 列出的条目（支持改名）。
fn extract_apk_libs(apk: &Path, dest: &Path, whitelist: &[(&str, &str)]) -> Result<usize> {
    let file = std::fs::File::open(apk)?;
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(file))?;
    let mut count = 0usize;
    // v0.2.21：与 extract_zip_libs 同款命中簿记（非空白名单缺条目硬失败）
    let mut matched: Vec<String> = Vec::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(name) = entry.enclosed_name() else {
            continue;
        };
        let name = name.to_string_lossy();
        if !name.starts_with("lib/arm64-v8a/") || !name.ends_with(".so") {
            continue;
        }
        let src_name = name.rsplit('/').next().unwrap_or(&name);
        let out_name = if whitelist.is_empty() {
            src_name
        } else {
            match whitelist.iter().find(|(apk_name, _)| *apk_name == src_name) {
                Some((_, disk_name)) => {
                    matched.push(src_name.to_string());
                    *disk_name
                }
                None => continue,
            }
        };
        let out = dest.join(out_name);
        let mut out_file = std::fs::File::create(&out)?;
        std::io::copy(&mut entry, &mut out_file)?;
        count += 1;
    }
    // v0.2.21：与 extract_zip_libs 同款严格校验（契约错位当场点名）
    if !whitelist.is_empty() {
        let missing: Vec<&str> = whitelist
            .iter()
            .map(|(s, _)| *s)
            .filter(|s| !matched.iter().any(|m| m.as_str() == *s))
            .collect();
        if !missing.is_empty() {
            return Err(Error::Other(format!(
                "渲染层 APK 与提取清单不符（包内缺：{}）—— 制品与白名单未对齐",
                missing.join("、")
            )));
        }
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_has_named_renderers() {
        // v0.2.37：参照实现六大后端全家族 + 扩展三件，全部在列且有真下载源
        for id in [
            "gl4es",
            "nggl4es",
            "zink",
            "freedreno",
            "panfrost",
            "virgl",
            "mobileglues",
            "angle",
            "vgpu",
        ] {
            let spec = spec_for(id).unwrap_or_else(|| panic!("缺 {id}"));
            assert!(spec.source.is_some(), "{id} 无下载源（占位残留）");
        }
        // 命名要求：MobileGlues / Zink / Krypton Wrapper / Panfrost / VirGL 在列
        assert_eq!(spec_for("mobileglues").unwrap().name, "MobileGlues");
        assert_eq!(
            spec_for("nggl4es").unwrap().name,
            "Krypton Wrapper (NG-GL4ES)"
        );
        assert_eq!(spec_for("panfrost").unwrap().name, "Panfrost (Mali)");
        assert_eq!(spec_for("virgl").unwrap().name, "VirGLRenderer");
        assert_eq!(spec_for("freedreno").unwrap().name, "Freedreno (Adreno)");
        // 新增渲染层 env 与 POJAV_RENDERER 契约：mesa 系须带 GALLIUM_DRIVER
        for (id, driver) in [
            ("panfrost", "panfrost"),
            ("freedreno", "freedreno"),
            ("virgl", "virpipe"),
        ] {
            let env = launch_env(id);
            assert!(
                env.iter()
                    .any(|(k, v)| k == "GALLIUM_DRIVER" && v == driver),
                "{id} 缺 GALLIUM_DRIVER={driver}"
            );
        }
        assert!(launch_env("virgl")
            .iter()
            .any(|(k, _v)| k == "VTEST_SOCKET_NAME"));
        assert!(launch_env("nggl4es")
            .iter()
            .any(|(k, v)| k == "LIBGL_GL" && v == "31"));
    }

    /// v0.2.39：系统 libEGL 特殊值不落盘 —— is_installed/安装校验必须跳过
    ///（v0.2.38 回归：gl4es/nggl4es 永远「未安装」且安装必败
    /// 「渲染层安装不完整（缺 libEGL.so）」，实机「各种资源依旧不行」根因之一）。
    #[test]
    fn system_egl_special_value_skipped_in_completeness() {
        let _guard = crate::runtime::tests::TEST_STATE_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let root = std::env::temp_dir().join(format!("qz-sysegl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        paths::set_runtime_root(root.clone());

        // gl4es：只落 gl_lib（libgl4es_114.so），无 egl_lib 文件、无 preload
        let dir = install_dir("gl4es");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("libgl4es_114.so"), b"x").unwrap();
        assert!(
            is_installed("gl4es"),
            "系统 libEGL 特殊值不得参与磁盘完整性校验"
        );

        // nggl4es：gl_lib + preload 两件（libc++_shared -> shaderconv），无 egl_lib
        let dir = install_dir("nggl4es");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("libng_gl4es.so"), b"x").unwrap();
        std::fs::write(dir.join("libc++_shared.so"), b"x").unwrap();
        std::fs::write(dir.join("libshaderconv.so"), b"x").unwrap();
        assert!(is_installed("nggl4es"));

        // 反例：egl_lib 真实落盘型（mobileglues）缺文件仍判未安装
        assert!(!is_installed("mobileglues"));
        // 反例：gl_lib 缺失仍判未安装
        assert!(!is_installed("zink"));

        paths::set_runtime_root(std::env::temp_dir().join("quartz-test-root"));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn default_active_and_toggle() {
        let _guard = crate::runtime::tests::TEST_STATE_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let root = std::env::temp_dir().join(format!("qz-rd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        paths::set_runtime_root(root.clone());
        // 重置进程级缓存
        *ACTIVE.lock().unwrap() = None;

        assert_eq!(active(), "gl4es");
        set_active("mobileglues").unwrap();
        assert_eq!(active(), "mobileglues");
        // 落盘可读回
        *ACTIVE.lock().unwrap() = None;
        assert_eq!(active(), "mobileglues");
        assert!(set_active("nope").is_err());

        *ACTIVE.lock().unwrap() = None;
        std::fs::remove_dir_all(&root).ok();
        paths::set_runtime_root(std::env::temp_dir().join("quartz-test-root"));
    }

    #[test]
    fn launch_env_per_renderer() {
        assert!(launch_env("gl4es").iter().any(|(k, _)| k == "LIBGL_ES"));
        assert!(!launch_env("mobileglues").is_empty());
        assert!(launch_env("angle").is_empty());
        // zink 注入配方与 参照实现 GameLauncher.kt needsZinkDriverOverride 分支逐项
        // 对齐（v0.2.20 一模一样）
        let zink = launch_env("zink");
        assert!(zink
            .iter()
            .any(|(k, v)| k == "MESA_LOADER_DRIVER_OVERRIDE" && v == "zink"));
        assert!(zink
            .iter()
            .any(|(k, v)| k == "GALLIUM_DRIVER" && v == "zink"));
        assert!(zink
            .iter()
            .any(|(k, v)| k == "MESA_ANDROID_NO_KMS_SWRAST" && v == "1"));
        // 参照实现 现行代码就是设版本覆盖（v0.2.20 实锤恢复，一模一样）
        assert!(zink
            .iter()
            .any(|(k, v)| k == "MESA_GL_VERSION_OVERRIDE" && v == "4.6"));
        assert!(zink
            .iter()
            .any(|(k, v)| k == "MESA_GLSL_VERSION_OVERRIDE" && v == "460"));
        assert!(zink
            .iter()
            .any(|(k, v)| k == "LIB_MESA_NAME" && v == "libglxshim.so"));
        assert!(zink.iter().any(|(k, _)| k == "LIBGL_ES"));
    }

    #[test]
    fn zink_pack_has_source_and_preload() {
        let spec = spec_for("zink").unwrap();
        // v0.2.20：制品来源 = 参照实现 官方提取包（ZipExtract，CI 从 参照实现 Release
        // APK 字节级提取，见 scripts/build_zinkpack.sh）；v0.2.22 rev=3。
        match &spec.source {
            Some(PackSource::ZipExtract(_, whitelist)) => {
                // v0.2.22 对齐 参照实现 本尊布局：libzink_dri.so 落盘名 = 原名
                //（磁盘文件名就是它，DT_SONAME libgallium_dri.so 只是链接器
                // 内部标识；Mesa 补丁版 loader 按 LD_LIBRARY_PATH 搜
                // libzink_dri.so）。
                assert!(whitelist
                    .iter()
                    .any(|(a, b)| *a == "libzink_dri.so" && *b == "libzink_dri.so"));
                assert!(whitelist.iter().any(|(a, _)| *a == "libEGL_mesa.so"));
                assert!(whitelist.iter().any(|(a, _)| *a == "libcutils.so"));
                // v0.2.21：CI 制品 ↔ App 契约逐条钉死 —— zip 条目名 = 参照实现 APK
                // lib/arm64-v8a 原名（build_zinkpack.sh 不改名），落盘名见右列；
                // 左列再错位，这里先红（v0.2.20 接缝事故回归防线）。
                let expected: &[(&str, &str)] = &[
                    ("libEGL_mesa.so", "libEGL_mesa.so"),
                    ("libglapi.so", "libglapi.so"),
                    ("libglxshim.so", "libglxshim.so"),
                    ("libzink_dri.so", "libzink_dri.so"),
                    ("libcutils.so", "libcutils.so"),
                    ("libc++_shared.so", "libc++_shared.so"),
                ];
                assert_eq!(whitelist.len(), expected.len());
                for (w, e) in whitelist.iter().zip(expected) {
                    assert_eq!((w.0, w.1), *e);
                }
            }
            _ => panic!("zink 应使用 ZipExtract 白名单提取（参照实现 制品包）"),
        }
        assert_eq!(spec.rev, ZINK_PACK_REV);
        assert!(spec.rev > 0);
        // 预载清单（v9 依赖拓扑）：libc++_shared -> cutils -> glapi ->
        // glxshim -> zink DRI 驱动（参照实现 磁盘名 libzink_dri.so）
        assert_eq!(
            spec.preload,
            [
                "libc++_shared.so",
                "libcutils.so",
                "libglapi.so",
                "libglxshim.so",
                "libzink_dri.so"
            ]
        );
        // 白名单必须包含 libc++_shared.so —— pack 的 libcutils.so 依赖它
        //（v9 实机根因：缺它则 libEGL_mesa 全链 dlopen 失败）
        match &spec.source {
            Some(PackSource::ZipExtract(_, whitelist)) => {
                assert!(whitelist.iter().any(|(a, _)| *a == "libc++_shared.so"));
            }
            _ => unreachable!(),
        }
        assert!(preload_libs("gl4es").is_empty());
        assert_eq!(preload_libs("zink").len(), 5);
    }

    /// v0.2.23：libcutils jniLibs 契约 —— Mesa 栈唯一无 DT_SONAME 的按名
    /// 依赖（libEGL_mesa/libzink_dri 的 DT_NEEDED "libcutils.so"）必须由
    /// APK jniLibs 携带（clns 搜索路径 = nativeLibraryDir，按文件名解析；
    /// :game 是 Zygote 派生进程，数据目录预载对按名解析无效 —— 参照实现 的
    /// APK lib/arm64-v8a 原样携带此文件，我们在 finalize_apk.sh 注入同款）。
    /// 本测试钉死仓库内契约件的 sha256 = 参照实现 2.8.2 APK 提取件（与
    /// renderer-zink zip 内 libcutils.so 逐字节相同）；文件被替换/损坏时
    /// 本测试先红，CI sha256 -c 再拦一道。
    #[test]
    fn zink_libcutils_jni_libs_contract() {
        const LIBCUTILS_SHA: &str =
            "04258bb1ccef8f5097ddc32ae1fb2d57142ffc5999e96fa36bfab85e02e9e347";
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../apps/shell-tauri/src-tauri/bridge/libcutils.so");
        let data = std::fs::read(&path)
            .unwrap_or_else(|e| panic!("参照实现 jniLibs 契约件缺失 {}：{e}", path.display()));
        assert_eq!(
            data.len(),
            21320,
            "libcutils.so 大小漂移（参照实现 2.8.2 原版 = 21320 B）"
        );
        let digest = {
            use sha2::Digest as _;
            let mut h = sha2::Sha256::new();
            sha2::Digest::update(&mut h, &data);
            let mut out = String::new();
            use std::fmt::Write as _;
            for b in sha2::Digest::finalize(h) {
                write!(out, "{b:02x}").unwrap();
            }
            out
        };
        assert_eq!(
            digest, LIBCUTILS_SHA,
            "libcutils.so sha256 漂移（参照实现 契约破坏）"
        );
    }

    /// v0.2.25：zink EGL 上下文链必须与 参照实现 gl_bridge.c 完全 1:1。
    ///
    /// 颜色畸变根因（game-1795863899976 实机实锤）：quartz-bridge 的 EGL
    /// 常量写错（0x12xx 系），Mesa 严格实现把阶梯 #0-#6（含 参照实现 原版
    /// 属性集）全部 EGL_BAD_ATTRIBUTE(0x3004) 拒掉 → 落「垃圾属性」拿到任意 config
    /// → kopper 按错配 config 选交换链格式 → MC 颜色畸变。修复 = ①常量改
    /// Khronos EGL/egl.h 真值；②zink 路径按 参照实现 gl_bridge.c 逐项对齐：
    /// 19 字符前缀 "opengles3_desktopgl" 分流、单次 eglChooseConfig
    /// （BLUE8 GREEN8 RED8 ALPHA8 DEPTH24 SURFACE_TYPE W|P RENDERABLE ES2）
    /// 取首个 config、bind EGL_OPENGL_API、上下文仅
    /// {EGL_CONTEXT_CLIENT_VERSION, LIBGL_ES}，删除自造 core 档阶梯。
    /// 本测试从源码层钉死以上每一条。
    ///
    /// v0.2.26 续实锤（game-1795866976312）：v0.2.25 修对 0x12xx 却误改
    /// EGL_NONE（0x3038→0x3053），属性表不终止 → Mesa 越界解析 →
    /// eglChooseConfig EGL_FALSE(0x3004) → 无上下文崩溃。本测试禁值清单
    /// 与 EGL_NONE 真值随之修正。
    #[test]
    fn gl_bridge_1_1_contract() {
        let bridge_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/quartz-bridge/src/bridge.rs");
        let raw = std::fs::read_to_string(&bridge_path)
            .unwrap_or_else(|e| panic!("bridge.rs 缺失 {}：{e}", bridge_path.display()));
        let sim_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/quartz-bridge/src/egl_sim.rs");
        let raw_sim = std::fs::read_to_string(&sim_path)
            .unwrap_or_else(|e| panic!("egl_sim.rs 缺失 {}：{e}", sim_path.display()));

        // ① EGL 常量 spec 真值（参照实现 经 <EGL/egl.h> 编译即为此值）
        for (needle, why) in [
            (
                "pub const EGL_SURFACE_TYPE: i32 = 0x3033;",
                "EGL_SURFACE_TYPE",
            ),
            ("pub const EGL_BLUE_SIZE: i32 = 0x3022;", "EGL_BLUE_SIZE"),
            ("pub const EGL_GREEN_SIZE: i32 = 0x3023;", "EGL_GREEN_SIZE"),
            ("pub const EGL_RED_SIZE: i32 = 0x3024;", "EGL_RED_SIZE"),
            ("pub const EGL_ALPHA_SIZE: i32 = 0x3021;", "EGL_ALPHA_SIZE"),
            ("pub const EGL_DEPTH_SIZE: i32 = 0x3025;", "EGL_DEPTH_SIZE"),
            (
                "pub const EGL_RENDERABLE_TYPE: i32 = 0x3040;",
                "EGL_RENDERABLE_TYPE",
            ),
            ("pub const EGL_NONE: i32 = 0x3038;", "EGL_NONE"),
        ] {
            assert!(
                raw.contains(needle),
                "EGL 常量 {why} 必须是 Khronos spec 真值"
            );
        }

        // ② 参照实现 分流判定：19 字符前缀（gl_bridge.c:114 strncmp 同语义）
        assert!(
            raw.contains(r#"starts_with("opengles3_desktopgl")"#),
            "必须按 参照实现 gl_bridge.c 同款 19 字符前缀 \"opengles3_desktopgl\" 分流桌面 GL"
        );

        // ③ 参照实现 config 属性序列（gl_bridge.c:79-89，顺序与值逐项一致）
        fn strip_comments(src: &str) -> String {
            let mut out = String::with_capacity(src.len());
            let mut in_block = false;
            for line in src.lines() {
                let mut out_line = String::new();
                let mut rest = line;
                while !rest.is_empty() {
                    if in_block {
                        match rest.find("*/") {
                            Some(i) => {
                                rest = &rest[i + 2..];
                                in_block = false;
                            }
                            None => rest = "",
                        }
                    } else {
                        let lc = rest.find("//");
                        let bs = rest.find("/*");
                        match (lc, bs) {
                            (Some(a), Some(b)) if a < b => {
                                out_line.push_str(&rest[..a]);
                                rest = "";
                            }
                            (_, Some(b)) => {
                                out_line.push_str(&rest[..b]);
                                rest = &rest[b + 2..];
                                in_block = true;
                            }
                            (Some(a), None) => {
                                out_line.push_str(&rest[..a]);
                                rest = "";
                            }
                            (None, None) => {
                                out_line.push_str(rest);
                                rest = "";
                            }
                        }
                    }
                }
                out.push_str(&out_line);
                out.push('\n');
            }
            out
        }
        let code = strip_comments(&raw);
        let squashed: String = code.chars().filter(|c| !c.is_whitespace()).collect();
        let gl_attrs_seq = "EGL_BLUE_SIZE,8,egl::EGL_GREEN_SIZE,8,egl::EGL_RED_SIZE,8,egl::EGL_ALPHA_SIZE,8,egl::EGL_DEPTH_SIZE,24,egl::EGL_SURFACE_TYPE,egl::EGL_WINDOW_BIT|egl::EGL_PBUFFER_BIT,egl::EGL_RENDERABLE_TYPE,egl::EGL_OPENGL_ES2_BIT,egl::EGL_NONE,0";
        assert!(
            squashed.contains(gl_attrs_seq),
            "pojavCreateContext 必须保留 参照实现 gl_bridge.c 原版 config 属性序列（顺序+值逐项一致）"
        );

        // ④ 自造 core 阶梯必须已删除（参照实现 蓝本无 profile mask / 版本降档）
        assert!(
            !code.contains("EGL_CONTEXT_OPENGL_PROFILE_MASK_KHR")
                && !code.contains("EGL_CONTEXT_MAJOR_VERSION_KHR"),
            "不得使用 EGL_KHR_create_context 的 profile/版本阶梯（参照实现 上下文属性仅 CLIENT_VERSION 一项）"
        );

        // ⑤ 历史错值禁止回归（剥注释后，代码不得出现 0x12xx 系与 0x3053 ——
        // 后者 = EGL_MATCH_NATIVE_PIXMAP，v0.2.25 曾误当 EGL_NONE 致属性表
        // 不终止、Mesa 越界解析、eglChooseConfig 整体失败
        //（game-1795866976312 无上下文崩溃）；EGL_NONE 真值 = 0x3038）
        let code_sim = strip_comments(&raw_sim);
        for bad in [
            "0x1240", "0x1233", "0x1222", "0x1223", "0x1224", "0x1221", "0x1225", "0x3053",
        ] {
            assert!(
                !code.contains(bad),
                "bridge.rs 代码不得出现历史错值 {bad}（Mesa 会以 EGL_BAD_ATTRIBUTE 拒掉整条属性档）"
            );
            assert!(
                !code_sim.contains(bad),
                "egl_sim.rs 代码不得出现历史错值 {bad}"
            );
        }

        // ⑥ sim 层查询键同步真值
        assert!(
            raw_sim.contains("0x3040 =>"),
            "egl_sim 查询键必须同步 RENDERABLE_TYPE 真值 0x3040"
        );
        assert!(
            raw_sim.contains("0x3033 =>"),
            "egl_sim 查询键必须同步 SURFACE_TYPE 真值 0x3033"
        );
    }

    /// v0.2.24：游戏表面必须是 TextureView（参照启动器 2.8.2 完全 1:1）。
    ///
    /// zink 90° 反转根因：kopper swapchain 以 `preTransform = currentTransform`
    /// 创建（Mesa 23.0-kopper-android fork zink_kopper.c），厂商驱动按
    /// 「已预旋转」标记送合成器；SurfaceView 的专用合成层直接吃该标记，
    /// 未 pre-rotate 的画面被转 90°。参照实现 官方 issue #1586/#1587 同款问题，
    /// 官方解法「Disable surfaceview rendering」，2.8.2 起源码内 SurfaceView
    /// 路径整体删除。本测试钉死 GameView.kt 不得回退 SurfaceView：
    /// ① 必须继承 TextureView；② 必须挂 SurfaceTextureListener
    /// （Surface(SurfaceTexture) 交接，参照实现 onSurfaceTextureAvailable 同款）；
    /// ③ 剥离注释后不得出现任何 SurfaceView/SurfaceHolder 用法。
    #[test]
    fn game_surface_textureview_contract() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(
            "../../apps/shell-tauri/src-tauri/gen/android/app/src/main/java/com/quartz/launcher/GameView.kt",
        );
        let raw = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("GameView.kt 缺失 {}：{e}", path.display()));
        // 剥离块注释与行注释（文档里可以提 SurfaceView 历史，代码不得用）
        let mut code = String::with_capacity(raw.len());
        let mut in_block = false;
        for line in raw.lines() {
            let mut out = String::new();
            let mut rest = line;
            while !rest.is_empty() {
                if in_block {
                    match rest.find("*/") {
                        Some(i) => {
                            rest = &rest[i + 2..];
                            in_block = false;
                        }
                        None => {
                            rest = "";
                        }
                    }
                } else {
                    let line_comment = rest.find("//");
                    let block_start = rest.find("/*");
                    match (line_comment, block_start) {
                        (Some(a), Some(b)) if a < b => {
                            out.push_str(&rest[..a]);
                            rest = "";
                        }
                        (_, Some(b)) => {
                            out.push_str(&rest[..b]);
                            rest = &rest[b + 2..];
                            in_block = true;
                        }
                        (Some(a), None) => {
                            out.push_str(&rest[..a]);
                            rest = "";
                        }
                        (None, None) => {
                            out.push_str(rest);
                            rest = "";
                        }
                    }
                }
            }
            code.push_str(&out);
            code.push('\n');
        }
        assert!(
            code.contains(": TextureView(context), TextureView.SurfaceTextureListener"),
            "GameView 必须是 TextureView + SurfaceTextureListener（参照实现 2.8.2 同款；SurfaceView 会被 kopper zink pre-rotation 标记转 90°）"
        );
        assert!(
            code.contains("GameIpc.sendSurface(Surface(st))"),
            "onSurfaceTextureAvailable 必须 Surface(SurfaceTexture) 交接（参照实现 同款）"
        );
        assert!(
            code.contains("setDefaultBufferSize(width, height)"),
            "onSurfaceTextureSizeChanged 必须 setDefaultBufferSize（参照实现 同款）"
        );
        assert!(
            !code.contains("SurfaceView") && !code.contains("SurfaceHolder"),
            "GameView 代码不得引用 SurfaceView/SurfaceHolder（参照实现 2.8.2 已删除该路径）"
        );
    }

    #[test]
    fn install_dir_follows_runtime() {
        let _guard = crate::runtime::tests::TEST_STATE_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let root = std::env::temp_dir().join("qz-rd2");
        paths::set_runtime_jres_root(root.clone());
        assert_eq!(install_dir("gl4es"), root.join("renderers/gl4es"));
        paths::set_runtime_jres_root(std::env::temp_dir().join("quartz-test-jres"));
    }

    /// v0.2.27：内嵌资产（显示桥 libpojavexec.so / 退出捕获 hook jar /
    /// tagfix shim）刷新必须是**内容级**比对 + 原子替换，禁止 size 判定。
    ///
    /// 事故实锤（game-1795870655964，Mali-G57 MC2）：v0.2.26 的 EGL_NONE
    /// 修复（0x3053→0x3038）是等长单字节改动，旧版 `m.len() != BRIDGE_SO.len()`
    /// 判定新鲜度 —— 覆盖安装后长度相等 → 跳过重写 → 设备继续运行 v0.2.25
    /// 旧桥 → eglChooseConfig 属性表永不终止 → Mesa 越界解析 →
    /// EGL_BAD_ATTRIBUTE(0x3004) → 无 GL 上下文崩溃。发布 APK 内修复字节
    /// 经逐字节 diff 实锤存在，但因漏刷从未落盘生效。本测试钉死：
    /// ①write_if_changed 内容比对 + 临时文件 rename 原子替换；
    /// ②桥/hook jar/tagfix shim 三处全部走该通道；
    /// ③size 判定写法整体禁入（剥注释后扫描）。
    #[test]
    fn embedded_assets_content_refresh_contract() {
        fn strip_comments(src: &str) -> String {
            let mut out = String::with_capacity(src.len());
            let mut in_block = false;
            for line in src.lines() {
                let mut out_line = String::new();
                let mut rest = line;
                while !rest.is_empty() {
                    if in_block {
                        match rest.find("*/") {
                            Some(i) => {
                                rest = &rest[i + 2..];
                                in_block = false;
                            }
                            None => rest = "",
                        }
                    } else {
                        let line_comment = rest.find("//");
                        let block_start = rest.find("/*");
                        match (line_comment, block_start) {
                            (Some(a), Some(b)) if a < b => {
                                out_line.push_str(&rest[..a]);
                                rest = "";
                            }
                            (_, Some(b)) => {
                                out_line.push_str(&rest[..b]);
                                rest = &rest[b + 2..];
                                in_block = true;
                            }
                            (Some(a), None) => {
                                out_line.push_str(&rest[..a]);
                                rest = "";
                            }
                            (None, None) => {
                                out_line.push_str(rest);
                                rest = "";
                            }
                        }
                    }
                }
                out.push_str(&out_line);
                out.push('\n');
            }
            out
        }

        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../apps/shell-tauri/src-tauri/src");
        let gb_path = base.join("game_bridge.rs");
        let gb_raw = std::fs::read_to_string(&gb_path)
            .unwrap_or_else(|e| panic!("game_bridge.rs 缺失 {}：{e}", gb_path.display()));
        let gb = strip_comments(&gb_raw);

        // ① 内容级比对 + 原子替换的实现本体
        assert!(
            gb.contains(
                "pub(crate) fn write_if_changed(dst: &Path, bytes: &[u8]) -> Result<bool, String>"
            ),
            "必须存在内容级刷新通道 write_if_changed"
        );
        assert!(
            gb.contains(
                "let unchanged = std::fs::read(dst).map(|cur| cur == bytes).unwrap_or(false);"
            ),
            "新鲜度判定必须逐字节比对既有文件内容（长度相等 ≠ 内容相同）"
        );
        assert!(
            gb.contains("std::fs::rename(&tmp, dst)"),
            "落盘必须临时文件 + rename 原子替换（老 :game 进程 mmap 保护）"
        );

        // ② 三处内嵌资产全部走内容级刷新
        assert!(
            gb.contains("write_if_changed(&dst, BRIDGE_SO)"),
            "显示桥 libpojavexec.so 必须经 write_if_changed 刷新（0x3004 事故主通道）"
        );
        assert!(
            gb.contains("write_if_changed(&dst, HOOK_JAR)"),
            "退出捕获 hook jar 必须经 write_if_changed 刷新（同类隐患）"
        );
        let lib_path = base.join("lib.rs");
        let lib_raw = std::fs::read_to_string(&lib_path)
            .unwrap_or_else(|e| panic!("lib.rs 缺失 {}：{e}", lib_path.display()));
        let lib = strip_comments(&lib_raw);
        assert!(
            lib.contains("game_bridge::write_if_changed(&dst, SHIM)"),
            "tagfix shim 必须经 write_if_changed 刷新（同类隐患）"
        );

        // ③ size 判定写法禁入（剥注释后扫描 —— 注释里的事故记载不算数）
        for banned in [
            "m.len() != BRIDGE_SO.len()",
            "m.len() != HOOK_JAR.len()",
            "meta.len() == SHIM.len()",
        ] {
            assert!(
                !gb.contains(banned) && !lib.contains(banned),
                "内嵌资产禁止 size 判定新鲜度（0x3004 漏刷事故根源）：{banned}"
            );
        }
        // ensure_bridge_lib 必须把刷新结果写进日志（实机日志自证桥版本）
        assert!(
            gb.contains("[quartz] 显示桥：内容变更，已刷新"),
            "显示桥刷新必须打日志（实机日志需能区分新旧桥）"
        );
    }

    /// v0.2.44：MobileGL（用户点名，与 MobileGlues 是两个项目）——
    /// 单库 EGL+GL 同构契约 + ApkExtract 白名单钉死（trace_replay 不进安装目录）。
    #[test]
    fn mobilegl_spec_contract() {
        let spec = spec_for("mobilegl").expect("mobilegl 应在目录");
        assert_eq!(spec.egl_lib, "libMobileGL.so");
        assert_eq!(spec.gl_lib, "libMobileGL.so");
        match &spec.source {
            Some(PackSource::ApkExtract(url, whitelist)) => {
                assert!(url.contains("renderer-mobilegl-aarch64.apk"));
                assert_eq!(whitelist.len(), 2);
                assert!(whitelist
                    .iter()
                    .any(|(a, b)| *a == "libMobileGL.so" && *b == "libMobileGL.so"));
                assert!(whitelist
                    .iter()
                    .any(|(a, b)| *a == "libMobileGLServer.so" && *b == "libMobileGLServer.so"));
                assert!(whitelist.iter().all(|(a, _)| !a.contains("trace_replay")));
            }
            _ => panic!("mobilegl 应使用 ApkExtract 白名单提取"),
        }
        assert!(preload_libs("mobilegl").is_empty());
        assert!(launch_env("mobilegl").is_empty());
        // 与 MobileGlues 是两个独立 id，目录同时可见。
        assert!(spec_for("mobileglues").is_some());
        assert!(catalog().iter().any(|s| s.id == "mobilegl"));
    }

    /// v0.2.17：turnip 伪渲染层 —— 不进 catalog（UI 不可见），但 spec_for
    /// 可解析（下载/安装/完整性检查复用）；set_active 明确拒绝。
    #[test]
    fn turnip_pack_wiring() {
        assert!(spec_for(TURNIP_PACK_ID).is_some());
        assert!(catalog().iter().all(|s| s.id != TURNIP_PACK_ID));
        assert!(set_active(TURNIP_PACK_ID).is_err());
        // is_installed 复用：驱动库存在即完整（egl==gl==驱动库）
        let _guard = crate::runtime::tests::TEST_STATE_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let root = std::env::temp_dir().join("qz-rd3");
        let _ = std::fs::remove_dir_all(&root);
        paths::set_runtime_jres_root(root.clone());
        let dir = install_dir(TURNIP_PACK_ID);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(!is_installed(TURNIP_PACK_ID));
        std::fs::write(turnip_driver_lib(), b"fake").unwrap();
        assert!(is_installed(TURNIP_PACK_ID));
        assert_eq!(
            turnip_driver_lib(),
            root.join("renderers/turnip/libvulkan_freedreno.so")
        );
        paths::set_runtime_jres_root(std::env::temp_dir().join("quartz-test-jres"));
        std::fs::remove_dir_all(&root).ok();
    }

    /// v0.2.17：ZipExtract 按 basename 提取 .so/.json（root 平铺 + 子目录）。
    #[test]
    fn zip_extract_pulls_so_and_json() {
        let work = std::env::temp_dir().join(format!("qz-zipx-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).unwrap();
        let zip_path = work.join("pack.zip");
        let file = std::fs::File::create(&zip_path).unwrap();
        let mut w = zip::ZipWriter::new(file);
        use std::io::Write as _;
        let opts: zip::write::SimpleFileOptions = Default::default();
        w.start_file("libvulkan_freedreno.so", opts).unwrap();
        std::io::Write::write_all(&mut w, b"so-bytes").unwrap();
        w.start_file("sub/dir/freedreno_icd.json", opts).unwrap();
        std::io::Write::write_all(&mut w, b"{}").unwrap();
        w.start_file("README", opts).unwrap();
        std::io::Write::write_all(&mut w, b"skip-me").unwrap();
        w.finish().unwrap().flush().unwrap();
        let dest = work.join("out");
        std::fs::create_dir_all(&dest).unwrap();
        let n = extract_zip_libs(&zip_path, &dest, &[]).unwrap();
        assert_eq!(n, 2);
        assert!(dest.join("libvulkan_freedreno.so").exists());
        assert!(dest.join("freedreno_icd.json").exists());
        assert!(!dest.join("README").exists());
        // 白名单模式：仅指定项，且支持改名
        let dest2 = work.join("out2");
        std::fs::create_dir_all(&dest2).unwrap();
        let n2 = extract_zip_libs(
            &zip_path,
            &dest2,
            &[("libvulkan_freedreno.so", "libvulkan_freedreno.so")],
        )
        .unwrap();
        assert_eq!(n2, 1);
        assert!(dest2.join("libvulkan_freedreno.so").exists());
        assert!(!dest2.join("freedreno_icd.json").exists());
        std::fs::remove_dir_all(&work).ok();
    }

    /// v0.2.21：白名单严格校验 —— 非空白名单缺条目必须硬失败并点名
    /// （v0.2.20 zink 接缝事故回归防线：CI 制品名与清单错位时，旧逻辑静默
    /// 跳过 → 安装不完整误报；现在下载环节当场报「包内缺 <名字>」）。
    #[test]
    fn zip_extract_strict_whitelist_fails_on_missing_entry() {
        let work = std::env::temp_dir().join(format!("qz-zipw-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).unwrap();
        let zip_path = work.join("pack.zip");
        let file = std::fs::File::create(&zip_path).unwrap();
        let mut w = zip::ZipWriter::new(file);
        use std::io::Write as _;
        let opts: zip::write::SimpleFileOptions = Default::default();
        w.start_file("libEGL_mesa.so", opts).unwrap();
        std::io::Write::write_all(&mut w, b"x").unwrap();
        w.finish().unwrap().flush().unwrap();
        let dest = work.join("out");
        std::fs::create_dir_all(&dest).unwrap();
        // 清单要 libzink_dri.so 而包内没有 —— 正是 v0.2.20 事故形态
        let err = extract_zip_libs(&zip_path, &dest, &[("libzink_dri.so", "libzink_dri.so")])
            .unwrap_err();
        assert!(
            err.to_string().contains("libzink_dri.so"),
            "报错应点名缺失条目：{err}"
        );
        assert!(!dest.join("libzink_dri.so").exists());
        // 空白名单（turnip 全提取模式）不受严格校验影响
        assert!(extract_zip_libs(&zip_path, &dest, &[]).is_ok());
        std::fs::remove_dir_all(&work).ok();
    }

    /// M-i2：iOS aarch64 渲染器规格条目存在性 —— 计划文档 §5 M-i2 第 2 条
    /// 口径（mobilegl-moltenvk 主推 + zink + gl4es），目录结构与 Android
    /// [`catalog`] 同构（同一 RendererSpec 数据结构）。
    #[test]
    fn ios_catalog_entries_exist() {
        for (id, egl, gl) in [
            ("ios-moltenvk", "libMoltenVK.dylib", "libMoltenVK.dylib"),
            (
                "ios-mobilegl-moltenvk",
                "libMobileGL.dylib",
                "libMobileGL.dylib",
            ),
            ("ios-mobileglues", "libmobileglues.dylib", "libmobileglues.dylib"),
            ("ios-zink26", "libOSMesa26.dylib", "libOSMesa26.dylib"),
            ("ios-zink", "libOSMesa.8.dylib", "libOSMesa.8.dylib"),
            ("ios-mobilegl2611", "libMobileGL.dylib", "libMobileGL.dylib"),
            ("ios-metallum", "libmetallum.dylib", "libmetallum.dylib"),
            ("ios-mithril", "libmithril.dylib", "libmithril.dylib"),
            ("ios-angle", "libEGL.dylib", "libtinygl4angle.dylib"),
            ("ios-nggl4es", "libEGL.dylib", "libgl4eszl2.dylib"),
        ] {
            let spec = spec_for_ios_renderer(id).unwrap_or_else(|| panic!("缺 {id}"));
            assert_eq!(spec.egl_lib, egl, "{id} egl_lib 漂移");
            assert_eq!(spec.gl_lib, gl, "{id} gl_lib 漂移");
            assert!(!spec.name.is_empty() && !spec.note.is_empty());
            // iOS 条目不进 Android 目录（spec_for/set_active 不受影响）
            assert!(spec_for(id).is_none(), "{id} 不得混入 Android catalog");
            assert!(spec_for("nope").is_none());
        }
    }

    #[test]
    fn ios_entries_online_downloadable() {
        for id in [
            "ios-moltenvk",
            "ios-mobilegl-moltenvk",
            "ios-mobileglues",
            "ios-zink26",
            "ios-zink",
            "ios-mobilegl2611",
            "ios-metallum",
            "ios-mithril",
            "ios-angle",
            "ios-nggl4es",
        ] {
            let spec = spec_for_ios_renderer(id).unwrap();
            assert!(spec.source.is_some(), "{id} 必须配置在线下载源");
            assert!(ios_renderer_downloadable(id), "{id} 必须支持在线下载");
            assert!(spec.rev >= 1, "{id} 在线包应带包代数");
        }
        // 未收录 id 一样返回 false（查询面安全）
        assert!(!ios_renderer_downloadable("ios-nope"));
        assert!(!ios_renderer_available("ios-nope"));
    }

    /// iOS 条目与 Android 条目结构同构断言：字段集一致（同一数据结构）、
    /// 后缀契约分离（Android .so / iOS .dylib）、iOS 条目 preload 空
    ///（依赖拓扑待收编制品确定后再填）。
    #[test]
    fn ios_entries_structurally_aligned_with_android() {
        let android = catalog();
        assert!(!android.is_empty());
        for s in android {
            assert!(s.egl_lib.ends_with(".so"), "Android 条目 {}", s.id);
            assert!(s.gl_lib.ends_with(".so"), "Android 条目 {}", s.id);
        }
        for s in catalog_ios() {
            assert!(s.egl_lib.ends_with(".dylib"), "iOS 条目 {}", s.id);
            assert!(s.gl_lib.ends_with(".dylib"), "iOS 条目 {}", s.id);
            assert!(
                s.preload.is_empty(),
                "iOS 条目 {} 待收编不得预设 preload",
                s.id
            );
            assert!(s.size_hint.contains("在线下载"));
        }
        // Android 条目全部 source 就绪（对照：iOS 全 None）
        assert!(android.iter().all(|s| s.source.is_some()));
    }

    /// quartz-bridge ios_bridge.rs egl_lib_for_pack 映射与本目录 egl_lib
    /// 字段同源钉死（文本级互指：quartz-bridge 不依赖 quartz-core，两侧
    /// 各自测试双向防漂移 —— 对齐 renderers.rs↔bridge.rs 的既有测试手法）。
    #[test]
    fn ios_egl_lib_matches_bridge_mapping() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/quartz-bridge/src/ios_bridge.rs");
        let raw = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("ios_bridge.rs 缺失 {}：{e}", path.display()));
        for s in catalog_ios() {
            let needle = format!("\"{}\" => Some(\"{}\")", s.id, s.egl_lib);
            assert!(
                raw.contains(&needle),
                "quartz-bridge egl_lib_for_pack 缺映射 {needle}（pack_id→dylib 双源漂移）"
            );
        }
    }
}

#[cfg(test)]
mod version_compat_tests {
    use super::*;

    #[test]
    fn parses_standard_and_loader_versions() {
        assert_eq!(parse_mc_version_tuple("1.5.2"), Some((1, 5, 2)));
        assert_eq!(parse_mc_version_tuple("1.16.5"), Some((1, 16, 5)));
        assert_eq!(parse_mc_version_tuple("1.20.1-forge-47.2.0"), Some((1, 20, 1)));
        assert_eq!(parse_mc_version_tuple("fabric-loader-0.16.5-1.21.5"), Some((1, 21, 5)));
        assert_eq!(parse_mc_version_tuple("26.3"), Some((26, 3, 0)));
    }

    #[test]
    fn ios_routes_legacy_modern_and_26() {
        let (r, msg) = resolve_effective_renderer("ios-mobilegl-moltenvk", "1.5.2", true);
        assert_eq!(r, "ios-nggl4es");
        assert!(msg.is_some());

        let (r, msg) = resolve_effective_renderer("ios-angle", "1.12.2", true);
        assert_eq!(r, "ios-angle");
        assert!(msg.is_none());

        let (r, msg) = resolve_effective_renderer("ios-moltenvk", "1.20.4", true);
        assert_eq!(r, "ios-mobilegl-moltenvk");
        assert!(msg.is_some());

        let (r, msg) = resolve_effective_renderer("ios-moltenvk", "26.3", true);
        assert_eq!(r, "ios-moltenvk");
        assert!(msg.is_none());
    }

    #[test]
    fn android_routes_legacy_and_modern() {
        let (r, msg) = resolve_effective_renderer("mobilegl", "1.7.10", false);
        assert_ne!(r, "mobilegl");
        assert!(msg.is_some());

        let (r, msg) = resolve_effective_renderer("gl4es", "1.21.5", false);
        assert_ne!(r, "gl4es");
        assert!(msg.is_some());

        let (r, msg) = resolve_effective_renderer("nggl4es", "26.2", false);
        assert_eq!(r, "nggl4es");
        assert!(msg.is_none());
    }
}
