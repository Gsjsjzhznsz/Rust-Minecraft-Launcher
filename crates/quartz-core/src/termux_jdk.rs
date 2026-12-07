//! Termux openjdk-25（Android 修补 JDK）：Mojang 只给 linux/windows/macOS
//! 分发（[`crate::sunrise::java_runtime_platform`] 对 Android 返回空），
//! 但 targetSdk 28（Termux/Pojav 同款方案）放行 exec() 应用目录文件，
//! Android 上完全可以像 Termux 一样拉起 bionic 构建的 JDK。
//!
//! 方案（2026-12-07 用户裁定「肯定能修补，降级 28 就行了，termux 的方案」）：
//! 直接下载 Termux 主仓库的 openjdk-25 deb（bionic aarch64，bin/java +
//! bin/javac 齐备，exporter 的预编译 bundle 缺失时也能在设备上编译），连同
//! 其依赖库包（libjvm.so DT_NEEDED `libandroid-spawn.so`；libjli.so
//! DT_NEEDED `libz.so.1`（Termux zlib，soname 与系统 libz.so 不同）；
//! libjsound → `libasound.so`；liblcms → `liblcms2.so`；libjavajpeg →
//! `libjpeg.so.8`；libawt → `libiconv.so`；以及这批库自身的传递依赖
//! `libandroid-shmem.so` / `libandroid-sysv-semaphore.so` / `libc++_shared.so`
//! —— 最后者在壳层 nativeLibraryDir，经 LD_LIBRARY_PATH 解析）一起落进
//! [`crate::sunrise::java_runtime_dir`]，布局与官方 Mojang 分发一致
//! （`bin/java` / `bin/javac`），`sunrise-prepare` 无感知复用。
//!
//! deb 结构（全部实测）：ar 归档（`!<arch>\n` + 60 字节成员头）里的
//! `data.tar.xz`（Termux 全部用 xz，非 zstd）→ tar 内路径固定为
//! `data/data/com.termux/files/usr/...`；JDK home 在
//! `usr/lib/jvm/java-25-openjdk/`，依赖库在 `usr/lib/*.so`。解包复用
//! [`crate::runtime::extract_tar_xz`]，零新依赖。

use crate::download::{DownloadTask, HashSpec, ProgressEvent, Source};
use crate::error::{Error, Result};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use tokio::sync::mpsc;

/// Termux 主仓库 aarch64 池基址（Packages 索引 2026-12-07 实测）。
const TERMUX_POOL: &str = "https://packages.termux.dev/apt/termux-main";
/// 国内教育网镜像（TUNA 同步 termux-main），官方源不可达时整批重试。
const TERMUX_POOL_MIRROR: &str = "https://mirrors.tuna.tsinghua.edu.cn/termux/apt/termux-main";

/// deb 内 tar 条目的固定前缀（Termux $PREFIX 布局）。
const TERMUX_PREFIX: &str = "data/data/com.termux/files/usr";
/// deb 内 JDK home 子路径（termux openjdk-25 build.sh 安装位）。
const JVM_SUBPATH: &str = "lib/jvm/java-25-openjdk";

/// deb 清单项：（包名，池内相对路径，sha256 钉住）。
/// openjdk-25 的依赖闭包按「解包后 readelf -d 全量扫描 DT_NEEDED」实测钉死；
/// 上游升级需同步改版本号 + sha256（Packages 索引同步重取）。
const DEBS: &[(&str, &str, &str)] = &[
    (
        "openjdk-25",
        "o/openjdk-25/openjdk-25_25.0.5.1_aarch64.deb",
        "cd22260ea1797be2b776854f59ad70402298172cf948a17452c2ce098362224b",
    ),
    (
        "alsa-lib",
        "a/alsa-lib/alsa-lib_1.2.16.1_aarch64.deb",
        "34d850de4cf6a832b638a125ac2b029a46697e7a44c66f88fb388486c93314a5",
    ),
    (
        "libandroid-spawn",
        "liba/libandroid-spawn/libandroid-spawn_0.3_aarch64.deb",
        "7988fa788ef48ab5da9660443905a2e4099ac36221739d72f5c39acc644b4d1c",
    ),
    (
        "libandroid-shmem",
        "liba/libandroid-shmem/libandroid-shmem_0.7_aarch64.deb",
        "0da3a24d558b93c92bcf8d611e0826a99ff96e396b148e6cdf33b47c47c57ff6",
    ),
    (
        "libandroid-sysv-semaphore",
        "liba/libandroid-sysv-semaphore/libandroid-sysv-semaphore_0.1-1_aarch64.deb",
        "c3369a92814690d56278d0455ae6df7bf2ad7678ae9543e86d1e3aa433937c69",
    ),
    (
        "libiconv",
        "libi/libiconv/libiconv_1.19.1_aarch64.deb",
        "a1c6323eff4f660e16ae6f5832356444b3269c19a4f61146355a49e7c4be5ed1",
    ),
    (
        "libjpeg-turbo",
        "libj/libjpeg-turbo/libjpeg-turbo_3.2.1_aarch64.deb",
        "3e46721f2fbb10d5f53a45b99e2549d18a34ca3751aa4b704b3404fcdea5f8e7",
    ),
    (
        "littlecms",
        "l/littlecms/littlecms_2.20_aarch64.deb",
        "20be10d39b67e50366e172d11e7f3895fa2a71b5a86139713a101fa1d3b8d015",
    ),
    (
        "zlib",
        "z/zlib/zlib_1.4_aarch64.deb",
        "e3027565ae50bcd8ba5113c988b589754ae192c9cc3e6afbe3e4ed7c06b2598e",
    ),
];

/// deb 下载落位目录（安装成功后整目录清理；失败保留供断点续传）。
fn deb_scratch_dir() -> PathBuf {
    crate::sunrise::dir().join("java").join("termux-debs")
}

/// Termux deb 下载任务（sha256 钉住，label 供 UI/事件日志）。
fn deb_tasks(pool_base: &str) -> Vec<DownloadTask> {
    let dir = deb_scratch_dir();
    DEBS.iter()
        .map(|(name, rel, sha256)| DownloadTask {
            source: Source::Url(format!("{pool_base}/pool/main/{rel}")),
            dest: dir.join(format!("{name}.deb")),
            hash: Some(HashSpec::sha256(*sha256)),
            size: None,
            label: format!("termux:jdk:{name}"),
        })
        .collect()
}

/// 确保 Termux openjdk-25 就绪并返回 JDK home（[`crate::sunrise::java_runtime_dir`]）。
/// 流程：marker 校验 → 下载（官方源 → TUNA 镜像整批重试）→ 解包安装 → marker。
pub async fn ensure(
    client: &reqwest::Client,
    events: mpsc::Sender<ProgressEvent>,
) -> Result<PathBuf> {
    let dest = crate::sunrise::java_runtime_dir();
    let marker = dest.join(".quartz-ok");
    if marker.is_file() {
        return Ok(dest);
    }
    // 防御性建目录：安装/解包各步虽都会 create_dir_all，这里先把 JDK 目标
    // 目录立起来，避免「JDK 目录未创建」类 io NotFound 在任何路径复发。
    std::fs::create_dir_all(&dest)?;
    // 官方源整批失败 → 镜像整批重试（执行器逐任务计数不中断，见 download::execute）
    let conc = crate::settings::effective_download_concurrency();
    let plan = crate::download::DownloadPlan::new(deb_tasks(TERMUX_POOL));
    let summary = crate::download::execute(&plan, client, conc, events.clone()).await?;
    if summary.failed > 0 {
        crate::eventlog::warn(
            "DL",
            &format!(
                "termux jdk 官方源 {TERMUX_POOL} 有 {} 个失败任务，整批走 TUNA 镜像重试",
                summary.failed
            ),
        );
        let plan = crate::download::DownloadPlan::new(deb_tasks(TERMUX_POOL_MIRROR));
        let summary2 = crate::download::execute(&plan, client, conc, events.clone()).await?;
        if summary2.failed > 0 {
            return Err(Error::Other(format!(
                "termux jdk 下载失败（官方源 {}/{} 项、镜像 {}/{} 项）—— 见事件日志逐任务错误",
                summary.failed,
                summary.done + summary.failed,
                summary2.failed,
                summary2.done + summary2.failed
            )));
        }
    }
    let _ = events
        .send(ProgressEvent::TaskStart {
            label: "termux:jdk:install".into(),
        })
        .await;
    install(&deb_scratch_dir(), &dest).map_err(|e| {
        Error::Other(format!(
            "termux jdk 安装失败：{e}（deb 已保留，修复后可重试）"
        ))
    })?;
    std::fs::write(&marker, b"termux-openjdk-25\n")?;
    // 安装成功才清 scratch（116MB+）；失败保留供断点续传
    let _ = std::fs::remove_dir_all(deb_scratch_dir());
    let _ = events
        .send(ProgressEvent::TaskDone {
            label: "termux:jdk:install".into(),
            bytes: 0,
        })
        .await;
    crate::eventlog::event("DL", "termux openjdk-25 就绪（bin/java + bin/javac）");
    Ok(dest)
}

/// 解包安装：逐 deb 取出 data.tar.xz → 解到统一 staging → [`install_staged`]
/// 按 Termux 布局映射进 JDK home → 清 staging。
pub fn install(deb_dir: &Path, jdk: &Path) -> Result<()> {
    let parent = jdk
        .parent()
        .ok_or_else(|| Error::Other("termux jdk：JDK 目录缺父级".into()))?;
    let staging = parent.join("termux-stage");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging)?;
    for (name, _, _) in DEBS {
        let deb = deb_dir.join(format!("{name}.deb"));
        if !deb.is_file() {
            return Err(Error::Other(format!(
                "termux jdk：deb 缺失 {}",
                deb.display()
            )));
        }
        let data = staging.join(format!("{name}.data.tar.xz"));
        extract_deb_data_tar_xz(&deb, &data)?;
        crate::runtime::extract_tar_xz(
            &data,
            &staging.join(name),
            tokio::sync::mpsc::channel(1).0,
        )?;
        let _ = std::fs::remove_file(&data);
    }
    install_staged(&staging, jdk)
}

/// 布局映射（staging 已含 9 个 deb 的解包产物）：JVM 子树整体 rename 到
/// [`jdk`]，usr/lib 顶层依赖库拷到 `<jdk>/lib`（与 JDK 自带库同目录，
/// LD_LIBRARY_PATH 单条即可），修 bin/ 执行位，清 staging。
fn install_staged(staging: &Path, jdk: &Path) -> Result<()> {
    let parent = jdk
        .parent()
        .ok_or_else(|| Error::Other("termux jdk：JDK 目录缺父级".into()))?;
    // 布局映射：9 个 deb 解包后的共同前缀 data/data/com.termux/files/usr/
    let prefix = staging.join(DEBS[0].0).join(TERMUX_PREFIX);
    let jvm_src = prefix.join(JVM_SUBPATH);
    if !jvm_src.is_dir() {
        return Err(Error::Other(format!(
            "termux jdk：解包产物缺 JDK 子树 {}",
            jvm_src.display()
        )));
    }
    // 覆盖旧的部分安装（marker 未写 = 未完成态）
    let _ = std::fs::remove_dir_all(jdk);
    std::fs::create_dir_all(parent)?;
    std::fs::rename(&jvm_src, jdk)?;
    // 依赖库：各依赖包 usr/lib 顶层 .so* → <jdk>/lib（含 symlink 解引拷贝；
    // openjdk-25 自身的 usr/lib 只有 jvm/ 子树，跳过）
    let lib_dest = jdk.join("lib");
    std::fs::create_dir_all(&lib_dest)?;
    for (name, _, _) in DEBS {
        let lib_src = staging.join(name).join(TERMUX_PREFIX).join("lib");
        let Ok(entries) = std::fs::read_dir(&lib_src) else {
            continue;
        };
        for entry in entries.flatten() {
            // JVM 子树已 rename 走；依赖包的 usr/lib 只剩顶层库与
            // pkgconfig 之类（只收 .so，其余跳过）
            let file_name = entry.file_name();
            let file_name = file_name.to_string_lossy();
            if !file_name.contains(".so") {
                continue;
            }
            let p = entry.path();
            if !p.is_file() && !p.is_symlink() {
                continue;
            }
            let to = lib_dest.join(&*file_name);
            let _ = std::fs::remove_file(&to);
            std::fs::copy(&p, &to)?;
        }
    }
    fix_exec_bits(&jdk.join("bin"));
    let _ = std::fs::remove_dir_all(staging);
    Ok(())
}

/// 流式取出 deb 内 `data.tar.xz` 成员（ar 格式：`!<arch>\n` + 60 字节成员头，
/// 成员名尾缀 `/`，数据按偶数对齐补 NUL）。逐成员拷贝，不整读 116MB 进内存。
fn extract_deb_data_tar_xz(deb: &Path, out: &Path) -> Result<()> {
    let mut f = std::fs::File::open(deb)?;
    let mut magic = [0u8; 8];
    f.read_exact(&mut magic)?;
    if magic != *b"!<arch>\n" {
        return Err(Error::Other(format!(
            "termux jdk：{} 不是 deb（ar 魔数不符）",
            deb.display()
        )));
    }
    loop {
        let mut hdr = [0u8; 60];
        match f.read_exact(&mut hdr) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e.into()),
        }
        let name = String::from_utf8_lossy(&hdr[0..16])
            .trim_end()
            .trim_end_matches('/')
            .to_string();
        let size_str = String::from_utf8_lossy(&hdr[48..58]);
        let size: u64 = size_str
            .trim()
            .parse()
            .map_err(|_| Error::Other(format!("termux jdk：ar 成员头大小非法（{size_str:?}）")))?;
        let data_end = f.stream_position()? + size;
        if name.starts_with("data.tar") {
            let mut out_f = std::fs::File::create(out)?;
            std::io::copy(&mut f.take(size), &mut out_f)?;
            return Ok(());
        }
        f.seek(SeekFrom::Start(data_end))?;
        // GNU ar 偶数对齐
        if size % 2 == 1 {
            let _ = f.seek(SeekFrom::Current(1));
        }
    }
    Err(Error::Other(format!(
        "termux jdk：{} 内未找到 data.tar 成员",
        deb.display()
    )))
}

/// 递归把目录下普通文件权限设为 rwxr-xr-x（JDK bin/ 一层；
/// 个别 ROM 解包后丢执行位，与 runtime::ensure_exec_dir 同语义）。
fn fix_exec_bits(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ar 流式提取：合成 deb（奇偶两种成员尺寸）→ 只取 data.tar.xz 成员。
    #[test]
    fn extract_deb_data_tar_xz_takes_only_data_member() {
        let dir = tempfile_dir("termux-ar");
        std::fs::create_dir_all(&dir).unwrap();
        let member = |name: &str, data: &[u8]| -> Vec<u8> {
            let mut hdr = vec![0u8; 60];
            let n = name.len().min(16);
            hdr[..n].copy_from_slice(&name.as_bytes()[..n]);
            hdr[0..name.len()].copy_from_slice(name.as_bytes());
            hdr[48..58].copy_from_slice(format!("{:>10}", data.len()).as_bytes());
            let mut out = hdr;
            out.extend_from_slice(data);
            if data.len() % 2 == 1 {
                out.push(0);
            }
            out
        };
        let payload = b"tar-xz-bytes";
        let mut blob = b"!<arch>\n".to_vec();
        blob.extend_from_slice(&member("debian-binary/", b"2.0\n"));
        blob.extend_from_slice(&member("control.tar.xz/", b"ctl"));
        blob.extend_from_slice(&member("data.tar.xz/", payload));
        let deb = dir.join("fake.deb");
        std::fs::write(&deb, &blob).unwrap();
        let out = dir.join("data.tar.xz");
        extract_deb_data_tar_xz(&deb, &out).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), payload);
        // 非 deb 输入必须报错
        std::fs::write(&deb, b"not an ar archive at all").unwrap();
        assert!(extract_deb_data_tar_xz(&deb, &out).is_err());
    }

    /// 布局映射：staging（JVM 子树 + usr/lib 依赖库）→ JDK home，bin 执行位修复。
    #[cfg(unix)]
    #[test]
    fn install_maps_jvm_subtree_and_dep_libs() {
        use std::os::unix::fs::PermissionsExt;
        let root = tempfile_dir("termux-install");
        let staging = root.join("termux-stage");
        let jdk = root.join("java-runtime-epsilon");
        // 合成第一个 deb 的解包产物（install 的 staging 输入约定：staging/<包名>/<前缀>/…）
        let jvm_src = staging
            .join("openjdk-25")
            .join(TERMUX_PREFIX)
            .join(JVM_SUBPATH);
        std::fs::create_dir_all(jvm_src.join("bin")).unwrap();
        std::fs::create_dir_all(jvm_src.join("lib/server")).unwrap();
        std::fs::write(jvm_src.join("bin/java"), b"elf-java").unwrap();
        // bin 无执行位 → install 后必须被修复
        std::fs::set_permissions(
            jvm_src.join("bin/java"),
            std::fs::Permissions::from_mode(0o644),
        )
        .unwrap();
        std::fs::write(jvm_src.join("lib/libjli.so"), b"elf-jli").unwrap();
        std::fs::write(jvm_src.join("lib/server/libjvm.so"), b"elf-jvm").unwrap();
        // 依赖库包解包产物（usr/lib 顶层）
        for (name, body) in [
            ("libz.so.1", b"elf-z".as_slice()),
            ("libandroid-spawn.so", b"elf-spawn".as_slice()),
        ] {
            let p = staging
                .join("zlib")
                .join(TERMUX_PREFIX)
                .join("lib")
                .join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, body).unwrap();
        }
        // 非 .so 顶层文件（pkgconfig 等）必须被跳过
        let pc = staging
            .join("zlib")
            .join(TERMUX_PREFIX)
            .join("lib")
            .join("pkgconfig");
        std::fs::create_dir_all(&pc).unwrap();
        std::fs::write(pc.join("zlib.pc"), b"junk").unwrap();
        install_staged(&staging, &jdk).unwrap();
        // JVM 子树整体落位 + 执行位修复
        assert_eq!(std::fs::read(jdk.join("bin/java")).unwrap(), b"elf-java");
        let mode = std::fs::metadata(jdk.join("bin/java"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111, "bin/java 必须可执行");
        assert!(jdk.join("lib/libjli.so").is_file());
        assert!(jdk.join("lib/server/libjvm.so").is_file());
        // 依赖库并入 <jdk>/lib
        assert_eq!(std::fs::read(jdk.join("lib/libz.so.1")).unwrap(), b"elf-z");
        assert_eq!(
            std::fs::read(jdk.join("lib/libandroid-spawn.so")).unwrap(),
            b"elf-spawn"
        );
        assert!(
            !jdk.join("lib/pkgconfig").exists(),
            "非 .so 不得进入 jdk/lib"
        );
        // staging 清理
        assert!(!staging.exists());
    }

    fn tempfile_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("qz-termux-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }
}
