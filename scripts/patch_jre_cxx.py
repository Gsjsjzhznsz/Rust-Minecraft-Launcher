#!/usr/bin/env python3
"""v0.2.46 252 第三根治：给线上 JRE 包注入 libc++_shared.so（一次性维护脚本）。

背景（2026-12-02 实机日志）：JRE 8/21/25（参照实现 Zalith APK 内置包谱系）
的全部 JNI 库 DT_NEEDED libc++_shared.so（NDK C++ 运行时）——参照实现由其
APK jniLibs 落位 nativeLibraryDir（classloader 命名空间搜索路径）自动解析，
Quartz APK 是纯 Rust 链路历史构建不带该件 → clns-7 命名空间
「library "libc++_shared.so" not found」→ libjli/libjava/…/libjvm 全线
dlopen 失败，游戏进程退出码 252。

三层修复中本脚本承担第②层（JRE 包自含）：
  ① APK quartz-jni/ 内置（build.gradle.kts sourceSets，已入库）；
  ② 本脚本：下载线上 jre8/21/25(-arm64) + jre17-arm64 包 → 实测 libjvm.so
     DT_NEEDED → 注入 libc++_shared.so（取自 renderer-nggl4es 包，同一
     Zalith APK lib/arm64-v8a 源）→ 重打包 → digest clobber 重传 +
     SHA256SUMS.txt 同步；
  ③ game_bridge.rs 5.6 预载 + libjvm 失败分支自动清理重下（已入库）。

assets_release.py merge_jre 已同步注入逻辑（未来全量重跑产出一致）。
jre17-arm / jre17-x86_64 不注入：参照实现 APK 只带 arm64 的 libc++_shared.so
（32 位/模拟器档源文件缺失，留待后续按需收编）。

用法：python3 scripts/patch_jre_cxx.py [--upload]
"""
import argparse
import hashlib
import io
import json
import os
import subprocess
import sys
import tarfile
import urllib.request
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
STAGE = os.path.join(ROOT, "download", "assets-staging")
REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"
TAG = "runtime-assets"
BASE = f"https://github.com/{REPO}/releases/download/{TAG}"
# 注入源：renderer-nggl4es 包里的 libc++_shared.so 与 Zalith APK
# lib/arm64-v8a/ 完全同源（assets_release.py from_ref_apk 从同一 sha256 锁定
# 的 APK 提取），免下 154MB 全量 APK。
CXX_ZIP = f"{BASE}/renderer-nggl4es-aarch64.zip"
CXX_MEMBER = "libc++_shared.so"
# (包名, 注入目录)：JDK9+ 泛布局 lib/，JDK8 老布局 lib/<arch>/
TARGETS = [
    ("jre25-arm64.tar.xz", "lib"),
    ("jre21-arm64.tar.xz", "lib"),
    ("jre8-arm64.tar.xz", "lib/aarch64"),
    ("jre17-arm64-20210825-release.tar.xz", "lib"),
]

os.makedirs(STAGE, exist_ok=True)


def dl(url, dest):
    if os.path.exists(dest) and os.path.getsize(dest) > 0:
        print(f"[cache] {os.path.basename(dest)} ({os.path.getsize(dest)//1024} KB)")
        return
    print(f"[dl] {url}")
    tmp = dest + ".part"
    urllib.request.urlretrieve(url, tmp)
    os.replace(tmp, dest)


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def elf_needed(path):
    """readelf -d 的 NEEDED 列表（本机 binutils；缺失返回 None）。"""
    try:
        out = subprocess.run(["readelf", "-d", str(path)], capture_output=True,
                             text=True, check=True).stdout
    except (OSError, subprocess.CalledProcessError):
        return None
    return [ln.split("[", 1)[1].rstrip("]")
            for ln in out.splitlines() if "(NEEDED)" in ln]


def tar_members(pkg):
    """包内全部条目名（不落地解包，保留原样含 ./ 前缀）。"""
    with tarfile.open(pkg, "r:xz") as t:
        return t.getnames()


def norm(name):
    """归一化 tar 条目名：剥 ./ 前缀与尾部斜杠。"""
    return name.rstrip("/").lstrip("./")


def find_jvm(names):
    """jvm 条目名（jre17 官方包是 ./ 前缀布局，归一化后匹配）。"""
    for n in names:
        if norm(n) in ("lib/server/libjvm.so", "lib/aarch64/server/libjvm.so"):
            return n
    return None


def inject_and_repack(pkg, cxx_dir, cxx_bytes):
    """tarfile 流式重打包：不落地解包，逐成员复制（保权限/软链/硬链），
    在 cxx_dir 目录条目之后插入 libc++_shared.so，再 xz -T0 -6 压回。
    条目名风格（./ 前缀与否）随包内目录条目原样继承。"""
    tmp_tar = pkg[:-7] + ".tar"  # 去掉 ".tar.xz"（7 字符），压回后恰为原路径
    inserted = False
    with tarfile.open(pkg, "r:xz") as src, tarfile.open(tmp_tar, "w") as dst:
        for m in src:
            if m.isfile():
                dst.addfile(m, src.extractfile(m))
            else:
                dst.addfile(m)
            if not inserted and norm(m.name) == cxx_dir:
                info = tarfile.TarInfo(
                    name=f"{m.name.rstrip('/')}/{CXX_MEMBER}")
                info.size = len(cxx_bytes)
                info.mode = 0o644
                info.mtime = int(m.mtime)
                dst.addfile(info, io.BytesIO(cxx_bytes))
                inserted = True
    if not inserted:
        raise SystemExit(f"{pkg}：tar 内找不到目录条目 {cxx_dir}（布局异常，人工核查）")
    subprocess.run(["xz", "-f", tmp_tar], check=True,
                   env=dict(os.environ, XZ_OPT="-T0 -6"))
    return f"{cxx_dir}/{CXX_MEMBER}"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--upload", action="store_true", help="digest clobber 重传变更包")
    args = ap.parse_args()

    cxx_zip = os.path.join(STAGE, ".patch-cxx-src.zip")
    dl(CXX_ZIP, cxx_zip)
    with zipfile.ZipFile(cxx_zip) as z:
        cxx_bytes = z.read(CXX_MEMBER)
    print(f"[cxx] 源文件 {len(cxx_bytes)//1024} KB")

    changed = []
    for name, cxx_dir in TARGETS:
        pkg = os.path.join(STAGE, name)
        dl(f"{BASE}/{name}", pkg)
        names = tar_members(pkg)
        cxx_name = f"{cxx_dir}/{CXX_MEMBER}"
        jvm = find_jvm(names)
        if jvm is None:
            print(f"[skip] {name}：找不到 libjvm.so，布局异常，人工核查")
            continue
        jvm_path = os.path.join(STAGE, f".patch-jvm-{name}.so")
        with tarfile.open(pkg, "r:xz") as t:
            fh = t.extractfile(jvm)
            jvm_path_bytes = fh.read() if fh else b""
        with open(jvm_path, "wb") as fh:
            fh.write(jvm_path_bytes)
        needed = elf_needed(jvm_path)
        os.remove(jvm_path)
        has_dep = needed is not None and "libc++_shared.so" in needed
        already = cxx_name in names or f"./{cxx_name}" in names
        print(f"[check] {name}: jvm={jvm} NEEDED={needed} "
              f"依赖libc++_shared={has_dep} 包内已有={already}")
        if not has_dep:
            print(f"[skip] {name}：libjvm 不依赖 libc++_shared.so，无需注入")
            continue
        if already:
            with tarfile.open(pkg, "r:xz") as t:
                fh = t.extractfile(cxx_name if cxx_name in names else f"./{cxx_name}")
                same = bool(fh) and fh.read() == cxx_bytes
            if same:
                print(f"[skip] {name}：包内 libc++_shared.so 已同源同字节")
                continue
        before = os.path.getsize(pkg)
        injected_name = inject_and_repack(pkg, cxx_dir, cxx_bytes)
        after = os.path.getsize(pkg)
        # 复核：重打包结果确实携带注入件
        names = tar_members(pkg)
        assert injected_name in names, f"{name} 注入复核失败"
        changed.append(name)
        print(f"[repack] {name}: {before//1024}KB → {after//1024}KB "
              f"（+{injected_name}，共 {len(names)} 项）")

    if not changed:
        print("[done] 无需变更")
        return

    # ---- SHA256SUMS.txt 同步（仅改变更项，其余保持线上现状） ----
    sums_path = os.path.join(STAGE, "SHA256SUMS.txt")
    dl(f"{BASE}/SHA256SUMS.txt", sums_path)
    new_hash = {n: sha256(os.path.join(STAGE, n)) for n in changed}
    lines = []
    for ln in open(sums_path, encoding="utf-8").read().splitlines():
        parts = ln.split()
        if len(parts) >= 2 and parts[1] in new_hash:
            lines.append(f"{new_hash[parts[1]]}  {parts[1]}")
        else:
            lines.append(ln)
    for n in changed:
        if n not in [l.split()[1] for l in lines if len(l.split()) >= 2]:
            lines.append(f"{new_hash[n]}  {n}")
    with open(sums_path, "w", encoding="utf-8") as fh:
        fh.write("\n".join(lines) + "\n")
    print(f"[sums] SHA256SUMS.txt 已更新 {changed}")

    if not args.upload:
        print(f"[done] 仅本地重打包（--upload 重传）：{changed}")
        for n in changed:
            print(f"  {n}  {os.path.getsize(os.path.join(STAGE, n))} 字节  ← runtime.rs spec_for 同步")
        return

    token = subprocess.run(["git", "config", "--get", "remote.origin.url"],
                           capture_output=True, text=True, cwd=ROOT).stdout.strip()
    token = token.removeprefix("https://").split("@")[0]
    if not token:
        sys.exit("拿不到 git token")
    hdr = {"Authorization": f"token {token}", "Accept": "application/vnd.github+json"}
    api = f"https://api.github.com/repos/{REPO}"
    rel = json.load(urllib.request.urlopen(
        urllib.request.Request(f"{api}/releases/tags/{TAG}", headers=hdr)))
    upload_url = rel["upload_url"].split("{")[0] + "?name={name}"
    by_name = {a["name"]: a for a in rel.get("assets", [])}

    for n in changed + ["SHA256SUMS.txt"]:
        p = os.path.join(STAGE, n)
        h = sha256(p)
        remote = by_name.get(n)
        if remote and remote.get("digest") == f"sha256:{h}":
            print(f"[skip] {n}（远端一致）")
            continue
        if remote:
            urllib.request.urlopen(urllib.request.Request(
                f"{api}/releases/assets/{remote['id']}", headers=hdr, method="DELETE"))
            print(f"[re-upload] {n}（旧资产已删）")
        data = open(p, "rb").read()
        urllib.request.urlopen(urllib.request.Request(
            upload_url.format(name=n), data=data,
            headers={"Authorization": f"token {token}",
                     "Content-Type": "application/octet-stream"},
            method="POST"))
        print(f"[upload] {n} ({len(data)//1024} KB)  sha256={h[:16]}…")

    print("[done] runtime-assets 已同步")
    for n in changed:
        print(f"  runtime.rs spec_for：{n} → {os.path.getsize(os.path.join(STAGE, n))}")


if __name__ == "__main__":
    main()
