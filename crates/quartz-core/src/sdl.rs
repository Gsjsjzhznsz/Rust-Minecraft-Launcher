//! MC 26.3+ SDL3 运行时管理（v0.2.45 全量适配）。
//!
//! MC 26.3 snapshot 4 起 GLFW → SDL3（Mojira MC-311954；Modrinth Free Cursor
//! 变更注记「Input and windowing in 26.3 use SDL3 instead of GLFW」；Controlify#920）。
//! Quartz 采用 ZL2 2.9（commit 95cdcd1，移植自 AAMC Amethyst-Android）验证过的
//! 组合：官方 LWJGL 3.4.1（org.lwjgl.sdl 绑定已并入 liblwjgl.so 核心）+
//! 官方 SDL3（libsdl-org 3.4.22 AAR，org.libsdl.app Java 层 + libSDL3.so）。
//!
//! 材料包 `lwjgl34-sdl-aarch64.zip`（scripts/build_sdl34_groundwork.py 收编并
//! 上传至本仓 runtime-assets 预发行版）：
//! ```text
//! lwjgl/3.4.1/lwjgl-3.4.1-merged-modules.jar   官方 3.4.1 全 jar（含 ≥500 个 org.lwjgl.sdl 类）
//! lwjgl/3.4.1/natives/arm64-v8a/*.so           ZL2 构建 bionic natives
//! sdl3/libSDL3.so                              官方 AAR arm64-v8a 提取
//! sdl3/SDL3-3.4.22.aar                         官方 AAR 原样
//! ```
//!
//! 集成架构（与 GLFW 路线并存的第二窗口管线，v0.2.45）：
//! - `org.libsdl.app` Java 层收编进壳层 APK（gen/android .../org/libsdl/app/，
//!   SDL release-3.4.22 原样），`GameSdlActivity`（:game 进程，透明不可触摸）
//!   承载官方 `SDLActivity` 生命周期 —— SDLSurface 的 surface 供 SDL_CreateWindow，
//!   窗口 FLAG_NOT_TOUCHABLE 使触摸透传主进程 overlay，控件经 GameControls
//!   直挂本 Activity（SurfaceView 默认 z-order under → 控件画在游戏画面之上）；
//! - libSDL3.so 由两侧同路径加载共享全局状态：ART 侧（GameSdlActivity
//!   System.load + SDL.setupJNI，SDL JNI/JavaVM）+ JVM 侧（quartz-bridge
//!   dlopen RTLD_GLOBAL，LWJGL org.lwjgl.sdl 直调 C ABI）—— bionic 同进程
//!   同路径 dlopen 返回同一句柄；
//! - 渲染层接管：SDL_SetHintWithPriority(SDL_VIDEO_EGL_DRIVER / SDL_VIDEO_GL_DRIVER
//!   指渲染层库) + ZL2 实机坑位 hint（SRGB framebuffer 关、回车键收 IME）；
//! - 输入：GameControls 出口经 GameIpc.sdlDirect 分支直调 SDLActivity
//!   onNativeKeyDown/onNativeMouse/onNativeTouch/nativeGenerateScancodeForUnichar。

use crate::error::{Error, Result};
use crate::paths;
use std::path::{Path, PathBuf};

/// 材料包下载地址（本仓 runtime-assets 预发行版，build_sdl34_groundwork.py 上传）。
const SDL_PACK_URL: &str =
    "https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/lwjgl34-sdl-aarch64.zip";

/// 包内关键件（解压后逐一定位，缺一即硬失败）。
const REQUIRED_MEMBERS: &[&str] = &[
    "lwjgl/3.4.1/lwjgl-3.4.1-merged-modules.jar",
    "lwjgl/3.4.1/natives/arm64-v8a/liblwjgl.so",
    "sdl3/libSDL3.so",
];

/// MC 版本是否需要 SDL3 运行时（26.3+/27.x/26w 周快照/更大主版本）。
/// v0.2.44 自壳层 lib.rs::requires_sdl_runtime 移入（唯一权威，两侧共用）。
fn check_sdl_token(tok: &str) -> bool {
    if let Some(rest) = tok.strip_prefix("26.") {
        let minor = rest.split(['.', '-', '_']).next().unwrap_or("");
        return minor.parse::<u32>().map(|n| n >= 3).unwrap_or(false);
    }
    if let Some(rest) = tok.strip_prefix("27.") {
        let minor = rest.split(['.', '-', '_']).next().unwrap_or("");
        return minor.parse::<u32>().is_ok();
    }
    if tok.len() >= 4
        && tok.as_bytes()[2] == b'w'
        && tok[..2].parse::<u32>().map(|y| y >= 26).unwrap_or(false)
    {
        return true;
    }
    if let Some(first) = tok.split('.').next() {
        if let Ok(m) = first.parse::<u32>() {
            return m > 26 && !tok.starts_with("1.");
        }
    }
    false
}

pub fn needs_sdl(version_id: &str) -> bool {
    let id = version_id.trim().to_ascii_lowercase();
    if check_sdl_token(&id) {
        return true;
    }
    // 支持 Fabric / NeoForge / Quilt 等带前缀的版本 ID（如 "fabric-loader-0.19.5-26.3" / "neoforge-26.4"）
    for seg in id.split(['-', '_']) {
        if seg.contains('.') && check_sdl_token(seg) {
            return true;
        }
    }
    false
}

/// 安装根目录：runtime_dir()/lwjgl34-sdl/。
pub fn install_dir() -> PathBuf {
    paths::runtime_dir().join("lwjgl34-sdl")
}

/// LWJGL 3.4.1 官方合并 jar（org.lwjgl.sdl 模块在内，替代 3.3.x glfw-classes）。
pub fn merged_jar() -> PathBuf {
    install_dir().join("lwjgl/3.4.1/lwjgl-3.4.1-merged-modules.jar")
}

/// libSDL3.so（官方 AAR arm64-v8a）。
pub fn sdl3_so() -> PathBuf {
    install_dir().join("sdl3/libSDL3.so")
}

/// LWJGL 3.4.1 bionic natives 目录（ZL2 构建；liblwjgl.so/core、
/// liblwjgl_opengl.so 等在 java.library.path 前部命中 3.4.1 版本）。
pub fn lwjgl34_natives_dir() -> PathBuf {
    install_dir().join("lwjgl/3.4.1/natives/arm64-v8a")
}

/// 安装完整性：三关键件齐 + 非空。
pub fn is_installed() -> bool {
    REQUIRED_MEMBERS.iter().all(|m| {
        install_dir()
            .join(m)
            .metadata()
            .map(|s| s.len() > 0)
            .unwrap_or(false)
    })
}

/// 下载 + 解压 + 校验（幂等：已装且校验通过直接返回）。
pub async fn ensure_installed() -> Result<()> {
    if is_installed() {
        return Ok(());
    }
    let root = install_dir();
    let staging = paths::runtime_dir().join(".lwjgl34-sdl.staging");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging)
        .map_err(|e| Error::Other(format!("SDL 暂存目录创建失败：{e}")))?;
    let part = staging.join("lwjgl34-sdl-aarch64.zip");

    let client = crate::meta::http_client();
    // 逐候选源下载（mirror 候选链；404/网络失败落下一个）
    let mut last_err = String::from("未知错误");
    let mut ok = false;
    for cand in crate::mirror::candidates(SDL_PACK_URL) {
        match download_to(&client, &cand, &part).await {
            Ok(()) => {
                ok = true;
                break;
            }
            Err(e) => last_err = e.to_string(),
        }
    }
    if !ok {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(Error::Other(format!(
            "SDL3 运行时包下载失败：{last_err}（需 ~35MB，可在网络恢复后重试启动）"
        )));
    }

    // zip 解压（enclosed_name 防路径穿越）
    if let Err(e) = unpack_zip(&part, &root) {
        let _ = std::fs::remove_dir_all(&staging);
        let _ = std::fs::remove_dir_all(&root);
        return Err(Error::Other(format!("SDL3 运行时包解压失败：{e}")));
    }
    let _ = std::fs::remove_dir_all(&staging);

    // 完整性契约：三关键件 + org.lwjgl.sdl 类数 + libSDL3.so ELF/ABI
    verify_layout(&root)?;
    eprintln!("[quartz] SDL3 运行时就绪：{}", root.display());
    Ok(())
}

/// 流式下载（Content-Length 进度日志）。reqwest/io/zip 错误经 thiserror
/// #[from] 自动转换；自检项（包过小）手动 Error::Other。
async fn download_to(client: &reqwest::Client, url: &str, dest: &PathBuf) -> Result<()> {
    let resp = client.get(url).send().await?;
    if !resp.status().is_success() {
        return Err(Error::Other(format!("HTTP {}", resp.status())));
    }
    let mut file = std::fs::File::create(dest)?;
    let mut stream = resp;
    use std::io::Write;
    let mut total = 0u64;
    while let Some(chunk) = stream.chunk().await? {
        file.write_all(&chunk)?;
        total += chunk.len() as u64;
    }
    file.flush()?;
    if total < 10_000_000 {
        return Err(Error::Other(format!("包不完整（{total} 字节）")));
    }
    Ok(())
}

/// zip 解包到 root（enclosed_name 阻断路径穿越）。
fn unpack_zip(zip_path: &PathBuf, root: &PathBuf) -> Result<()> {
    let file = std::fs::File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(std::io::BufReader::new(file))?;
    std::fs::create_dir_all(root).map_err(|e| Error::Other(format!("SDL 目录创建失败：{e}")))?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(rel) = entry.enclosed_name() else {
            continue;
        };
        let out = root.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out).ok();
            continue;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).ok();
        }
        let mut out_file = std::fs::File::create(&out)?;
        std::io::copy(&mut entry, &mut out_file)?;
        #[cfg(unix)]
        {
            // 保留可执行位（natives 无需执行位，但保守恢复权限）
            use std::os::unix::fs::PermissionsExt;
            if let Some(mode) = entry.unix_mode() {
                let _ = std::fs::set_permissions(&out, std::fs::Permissions::from_mode(mode));
            }
        }
    }
    Ok(())
}

/// 解压后校验：关键件存在 + merged jar 内 org.lwjgl.sdl 类数 ≥500
/// （3.3.x 无 sdl 模块 —— 错包/截包当场点名）+ libSDL3.so ELF aarch64。
fn verify_layout(root: &Path) -> Result<()> {
    for m in REQUIRED_MEMBERS {
        let p = root.join(m);
        match p.metadata() {
            Ok(s) if s.len() > 0 => {}
            Ok(_) => return Err(Error::Other(format!("SDL3 运行时包异常：{m} 为空文件"))),
            Err(_) => return Err(Error::Other(format!("SDL3 运行时包异常：缺 {m}"))),
        }
    }
    // merged jar 契约：org/lwjgl/sdl/ 类数 ≥500
    let jar = std::fs::File::open(merged_jar())?;
    let mut jarzip = zip::ZipArchive::new(std::io::BufReader::new(jar))?;
    let sdl_classes = (0..jarzip.len())
        .filter_map(|i| jarzip.by_index(i).ok().map(|e| e.name().to_string()))
        .filter(|n| n.starts_with("org/lwjgl/sdl/") && n.ends_with(".class"))
        .count();
    if sdl_classes < 500 {
        return Err(Error::Other(format!(
            "SDL3 运行时包异常：org.lwjgl.sdl 仅 {sdl_classes} 类（<500，疑似 3.3.x 错包）"
        )));
    }
    // libSDL3.so ELF 头：64-bit + AArch64（machine 0xB7）
    let so = std::fs::read(sdl3_so())?;
    if so.len() < 20 || &so[0..4] != b"\x7fELF" {
        return Err(Error::Other("SDL3 运行时包异常：libSDL3.so 非 ELF".into()));
    }
    if so[4] != 2 {
        return Err(Error::Other(
            "SDL3 运行时包异常：libSDL3.so 非 64 位 ELF".into(),
        ));
    }
    let machine = u16::from_le_bytes([so[18], so[19]]);
    if machine != 0xB7 {
        return Err(Error::Other(format!(
            "SDL3 运行时包异常：libSDL3.so 架构不符（ELF machine=0x{machine:X}，需 0xB7/aarch64）"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_sdl_version_matrix() {
        // 26.3+ / 快照 / 未来主版本 → true
        assert!(needs_sdl("26.3"));
        assert!(needs_sdl("26.3-snapshot-4"));
        assert!(needs_sdl("26.4"));
        assert!(needs_sdl("27.0"));
        assert!(needs_sdl("26w45a"));
        // 26.2 及以下 / 旧版本线 → false
        assert!(!needs_sdl("26.2"));
        assert!(!needs_sdl("26.2-snapshot-1"));
        assert!(!needs_sdl("1.21.4"));
        assert!(!needs_sdl("1.20.4"));
        assert!(!needs_sdl("25w46a"));
        assert!(!needs_sdl("12w22a"));
        assert!(!needs_sdl("1.19.4"));
    }

    #[test]
    fn sdl_layout_paths() {
        assert!(merged_jar()
            .to_string_lossy()
            .contains("lwjgl34-sdl/lwjgl/3.4.1/lwjgl-3.4.1-merged-modules.jar"));
        assert!(sdl3_so().to_string_lossy().contains("sdl3/libSDL3.so"));
        assert!(lwjgl34_natives_dir()
            .to_string_lossy()
            .contains("natives/arm64-v8a"));
    }

    #[test]
    fn verify_layout_rejects_garbage() {
        let root = std::env::temp_dir().join(format!("q-sdl-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for m in REQUIRED_MEMBERS {
            let p = root.join(m);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, b"x").unwrap();
        }
        // 关键件存在但 merged jar 非法 → Err 点名（不 panic）
        assert!(verify_layout(&root).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
