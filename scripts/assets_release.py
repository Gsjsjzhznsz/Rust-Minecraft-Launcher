#!/usr/bin/env python3
"""runtime-assets 预发行版维护脚本（v0.2.37 起）。

线上运行时资源（渲染器 pack / JRE / LWJGL 源 APK）统一收进本仓 GitHub
预发行版 `runtime-assets`（fixed tag、prerelease=true，独立于版本发布），
App 全部经固定直链消费：

  https://github.com/Gsjsjzhznsz/Rust-Minecraft-Launcher/releases/download/runtime-assets/<file>

替换维护 = 改一个上游文件后重跑：
  python3 scripts/assets_release.py            # 下载 + 打包（缓存优先）
  python3 scripts/assets_release.py --upload   # 打包 + 上传（clobber 覆盖）

资产清单（与 crates/quartz-core/src/renderers.rs / lwjgl.rs / runtime.rs 对账）：
  renderer-gl4es-aarch64.zip        Pojav v3_openjdk jniLibs libgl4es_114.so
  renderer-nggl4es-aarch64.zip      参照实现 2.8.2 APK：libng_gl4es/libshaderconv/libc++_shared
  renderer-panfrost-aarch64.zip     参照实现 2.8.2 APK：libOSMesa_2300d.so
  renderer-freedreno-aarch64.zip    参照实现 2.8.2 APK：libOSMesa_8.so
  renderer-virgl-aarch64.zip        参照实现 2.8.2 APK：libOSMesa_2121 + libvirgl_test_server
  renderer-zink-aarch64.zip         scripts/build_zinkpack.sh 产物（参照实现 2.8.2 六件）
  renderer-turnip-aarch64.zip       本仓 CI build_turnip.sh 产物（取自最近版本 Release）
  renderer-angle-aarch64.zip        FCL main jniLibs：libEGL_angle + libGLESv2_angle
  renderer-vgpu-aarch64.zip         FCL main jniLibs：libvgpu.so
  renderer-mobileglues-aarch64.apk  MobileGL-Dev 官方 V2.0.0 APK（原样）
  renderer-mobilegl-aarch64.apk     MobileGL-Dev/MobileGL 官方 plugin APK（v0.2.44 收编，原样）
  pojavlauncher-gladiolus.apk       Pojav gladiolus 官方 APK（LWJGL pack 提取源）
  authlib-injector.jar              官方 latest jar 快照（v0.2.41 收编，外置登录主源）
  easytier-linux-{aarch64,x86_64}-2.6.4.zip  联机内核（v0.2.41 收编，官方源兜底）
  jre17-arm64/arm/x86_64.tar.xz     PojavLauncherTeam jre17-ec28559 官方 tar.xz
  jre8/21/25-arm64.tar.xz           参照实现 APK assets/runtimes 内置双包合并
                                    （universal + bin-arm64 → 顶层 bin/java 单包）
"""
import argparse
import hashlib
import io
import json
import os
import shutil
import subprocess
import sys
import tarfile
import urllib.request
import zipfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
STAGE = os.path.join(ROOT, "download", "assets-staging")
CACHE = os.path.join(ROOT, ".ref-cache")
REPO = "Gsjsjzhznsz/Rust-Minecraft-Launcher"
TAG = "runtime-assets"
REF_APK = os.path.join(CACHE, "ZalithLauncher-2.8.2-arm64-v8a.apk")
参照实现_SHA = "532503adeb3a9a5b7236ba027f2c9473fd3fb19a1cf0e1970262dca52294fca8"

os.makedirs(STAGE, exist_ok=True)
os.makedirs(CACHE, exist_ok=True)


def dl(url, dest):
    """缓存优先下载（断点续传语义交给 urllib 整文件覆盖）。"""
    if os.path.exists(dest) and os.path.getsize(dest) > 0:
        print(f"[cache] {os.path.basename(dest)} ({os.path.getsize(dest)//1024} KB)")
        return
    print(f"[dl] {url}")
    tmp = dest + ".part"
    urllib.request.urlretrieve(url, tmp)
    os.replace(tmp, dest)


def zip_files(zipname, members):
    """members: [(源, zip内名)]；源为字符串路径或 (apk路径, APK内条目名) 二元组。"""
    out = os.path.join(STAGE, zipname)
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
        for src, arcname in members:
            if isinstance(src, tuple):
                apk_path, entry = src
                with zipfile.ZipFile(apk_path) as apk:
                    z.writestr(arcname, apk.read(entry))
            else:
                z.write(src, arcname)
    print(f"[zip] {zipname}: {[a for _, a in members]}")


def from_ref_apk(entries):
    if not os.path.exists(REF_APK):
        url = "https://github.com/ZalithLauncher/ZalithLauncher2/releases/download/2.8.2/ZalithLauncher-2.8.2-arm64-v8a.apk"
        dl(url, REF_APK)
    sha = hashlib.sha256(open(REF_APK, "rb").read()).hexdigest()
    if sha != 参照实现_SHA:
        sys.exit(f"参照实现 APK sha256 不符：{sha}")
    return [((REF_APK, f"lib/arm64-v8a/{n}"), n) for n in entries]


def merge_jre(java_major):
    """JVM 8/21/25：参照实现 APK 内置包（assets/runtimes/jre-<m>/）为 Pojav 运行时
    拆分格式 —— universal.tar.xz（跨架构类库）+ bin-arm64.tar.xz（arm64 本体：
    bin/java、release、架构专属 lib）。合并 = universal 先铺、bin-arm64 覆盖，
    得到与 jre17 官方单包一致的顶层布局（./bin/java + lib*/server/libjvm.so +
    release）。注意 JRE8 的 libjvm 在 lib/aarch64/server/（JDK8 老布局，
    runtime.rs 的 jvm_lib 已兼容）。"""
    out_name = f"jre{java_major}-arm64.tar.xz"
    out_path = os.path.join(STAGE, out_name)
    if os.path.exists(out_path):
        print(f"[cache] {out_name} ({os.path.getsize(out_path)//1024} KB)")
        return out_path
    if not os.path.exists(REF_APK):
        sys.exit("参照实现 APK 不在缓存（merge_jre 依赖其内置 JVM 包）")
    work = os.path.join(STAGE, f".jre-{java_major}-merge")
    shutil.rmtree(work, ignore_errors=True)
    os.makedirs(work)
    with zipfile.ZipFile(REF_APK) as apk:
        for entry in (f"assets/runtimes/jre-{java_major}/universal.tar.xz",
                      f"assets/runtimes/jre-{java_major}/bin-arm64.tar.xz"):
            with tarfile.open(fileobj=io.BytesIO(apk.read(entry)), mode="r:xz") as t:
                t.extractall(work, filter="data")  # noqa: S202 — 上游字节，sha256 锁定
    # v0.2.46 252 第三根治：JRE 全部 JNI 库 DT_NEEDED libc++_shared.so（NDK
    # C++ 运行时；参照实现由其 APK jniLibs 落位 nativeLibraryDir 提供到
    # classloader 命名空间搜索路径）—— Quartz APK 是纯 Rust 链路本不带，
    # 现已由 gen/android/app/quartz-jni/ 内置兑底（game_bridge.rs 5.6 节
    # soname 预载），JRE 包内再注入一份（JDK9+ 泛布局 lib/；JDK8 老布局
    # lib/<arch>/）供包内绝对路径预载兑底 + 自动清理重下路径闭环。
    # 注意：改注入逻辑后须删 download/assets-staging/ 内 jre* 缓存重跑。
    cxx_dir = "lib/aarch64" if java_major == 8 else "lib"
    with zipfile.ZipFile(REF_APK) as apk:
        cxx_bytes = apk.read("lib/arm64-v8a/libc++_shared.so")
    cxx_dst = os.path.join(work, cxx_dir, "libc++_shared.so")
    os.makedirs(os.path.dirname(cxx_dst), exist_ok=True)
    with open(cxx_dst, "wb") as fh:
        fh.write(cxx_bytes)
    print(f"[inject] jre{java_major}: {cxx_dir}/libc++_shared.so ({len(cxx_bytes)//1024} KB)")
    merged = []
    for root, dirs, names in os.walk(work):
        for n in dirs + names:
            p = os.path.join(root, n)
            merged.append((p, os.path.relpath(p, work)))
    merged.sort(key=lambda x: x[1])
    if not merged:
        sys.exit(f"jre{java_major} 合并结果为空 —— 提取步骤失效，禁止产出空包")
    if not os.path.exists(os.path.join(work, "bin", "java")):
        sys.exit(f"jre{java_major} 合并后缺 bin/java —— 布局异常")
    with tarfile.open(out_path, "w:xz", preset=6) as out:
        for p, rel in merged:
            out.add(p, arcname=rel, recursive=False)
    shutil.rmtree(work, ignore_errors=True)
    print(f"[merge] {out_name} ({os.path.getsize(out_path)//1024} KB, {len(merged)} 项)"
          f" <- universal + bin-arm64")
    return out_path


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--upload", action="store_true", help="上传到 GitHub 预发行版")
    args = ap.parse_args()

    ref_apk = lambda *names: from_ref_apk(names)

    # ---- 渲染器 pack ----
    dl("https://raw.githubusercontent.com/PojavLauncherTeam/PojavLauncher/v3_openjdk/app_pojavlauncher/src/main/jniLibs/arm64-v8a/libgl4es_114.so",
       os.path.join(STAGE, "libgl4es_114.so"))
    zip_files("renderer-gl4es-aarch64.zip", [(os.path.join(STAGE, "libgl4es_114.so"), "libgl4es_114.so")])

    zip_files("renderer-nggl4es-aarch64.zip", ref_apk("libng_gl4es.so", "libshaderconv.so", "libc++_shared.so"))
    zip_files("renderer-panfrost-aarch64.zip", ref_apk("libOSMesa_2300d.so"))
    zip_files("renderer-freedreno-aarch64.zip", ref_apk("libOSMesa_8.so"))
    zip_files("renderer-virgl-aarch64.zip", ref_apk("libOSMesa_2121.so", "libvirgl_test_server.so"))

    egl_a = os.path.join(STAGE, "libEGL_angle.so")
    gles_a = os.path.join(STAGE, "libGLESv2_angle.so")
    dl("https://raw.githubusercontent.com/FCL-Team/FoldCraftLauncher/main/FCL/src/main/jniLibs/arm64-v8a/libEGL_angle.so", egl_a)
    dl("https://raw.githubusercontent.com/FCL-Team/FoldCraftLauncher/main/FCL/src/main/jniLibs/arm64-v8a/libGLESv2_angle.so", gles_a)
    zip_files("renderer-angle-aarch64.zip", [(egl_a, "libEGL_angle.so"), (gles_a, "libGLESv2_angle.so")])

    vgpu = os.path.join(STAGE, "libvgpu.so")
    dl("https://raw.githubusercontent.com/FCL-Team/FoldCraftLauncher/main/FCL/src/main/jniLibs/arm64-v8a/libvgpu.so", vgpu)
    zip_files("renderer-vgpu-aarch64.zip", [(vgpu, "libvgpu.so")])

    dl("https://github.com/MobileGL-Dev/MobileGlues-release/releases/download/V2.0.0/MobileGlues_2.0.0.apk",
       os.path.join(STAGE, "renderer-mobileglues-aarch64.apk"))

    # v0.2.44 收编：MobileGL（MobileGL-Dev/MobileGL，桌面 GL 3.2 实现，与
    # MobileGlues 是两个项目）—— 官方 plugin APK 原样。App 侧 renderers.rs
    # ApkExtract 白名单提取 libMobileGL.so + libMobileGLServer.so。
    dl("https://github.com/MobileGL-Dev/MobileGL/releases/download/v26.11-alpha.2/MobileGL-plugin-v26.11-alpha.2.apk",
       os.path.join(STAGE, "renderer-mobilegl-aarch64.apk"))

    subprocess.run(["sh", os.path.join(ROOT, "scripts", "build_zinkpack.sh")], check=True)
    zink = os.path.join(ROOT, "download", "renderer-zink-aarch64.zip")
    if not os.path.exists(zink):
        sys.exit("zink pack 构建失败")
    import shutil
    shutil.copy(zink, os.path.join(STAGE, "renderer-zink-aarch64.zip"))

    # turnip：v0.2.38 起本地构建（build_turnip.sh，Mesa 源码自建）—— 不再依赖
    # 版本 Release 资产（renderer zip 自该版起已从 android.yml 剥离，版本
    # Release 不再上传；runtime-assets 是唯一线上入口，自给自足）。
    turnip = os.path.join(STAGE, "renderer-turnip-aarch64.zip")
    if os.path.exists(turnip) and os.path.getsize(turnip) > 0:
        print(f"[cache] renderer-turnip-aarch64.zip ({os.path.getsize(turnip)//1024} KB)")
    else:
        subprocess.run(["sh", os.path.join(ROOT, "scripts", "build_turnip.sh")], check=True)
        built = os.path.join(ROOT, "download", "renderer-turnip-aarch64.zip")
        if not os.path.exists(built):
            sys.exit("turnip pack 构建失败")
        import shutil
        shutil.copy(built, turnip)

    # ---- LWJGL 源 APK ----
    dl("https://github.com/PojavLauncherTeam/PojavLauncher/releases/download/gladiolus/PojavLauncher.apk",
       os.path.join(STAGE, "pojavlauncher-gladiolus.apk"))

    # ---- JRE ----
    # JRE17：Pojav 官方单包（tag jre17-ec28559，三架构）。
    jbase = "https://github.com/PojavLauncherTeam/android-openjdk-build-multiarch/releases/download/jre17-ec28559"
    for name in ("jre17-arm64-20210825-release.tar.xz", "jre17-arm-20210914-release.tar.xz", "jre17-x86_64-20210825-release.tar.xz"):
        dl(f"{jbase}/{name}", os.path.join(STAGE, name))
    # JRE 8 / 21 / 25：参照实现 APK 内置双包合并（v0.2.37 起补齐，跟参照实现一模一样）。
    # APK 只带 arm64 本体，故这三档仅 arm64 收录（本 APK 也只出 aarch64）。
    for major in (8, 21, 25):
        merge_jre(major)

    # ---- v0.2.41 收编（用户裁定「下载链接指引到仓库预发行版」）----
    # authlib-injector：官方 latest jar 快照（authlib.rs 主源 runtime-assets/
    # authlib-injector.jar，重跑即刷新快照；客户端 404 时回退官方 latest）。
    _req = urllib.request.Request(
        "https://api.github.com/repos/yggdrasil/authlib-injector/releases/latest",
        headers={"Accept": "application/vnd.github+json", "User-Agent": "quartz-assets-release"})
    _rel = json.load(urllib.request.urlopen(_req))
    _jar = next(a for a in _rel["assets"]
                if a["name"].startswith("authlib-injector-") and a["name"].endswith(".jar"))
    dl(_jar["browser_download_url"], os.path.join(STAGE, "authlib-injector.jar"))
    print(f"[authlib] 官方 latest = {_rel['tag_name']}（{_jar['name']}）")
    # EasyTier 联机内核：双架构 zip（multiplayer.rs MP_VERSION 同步）。
    # v0.2.42：官方资产名带 v 前缀（easytier-linux-<arch>-v2.6.4.zip，无 v 名 404），
    # 收编落盘名保持无 v（multiplayer.rs release_zip_url_primary 同名对账）。
    for _arch in ("aarch64", "x86_64"):
        dl(f"https://github.com/EasyTier/EasyTier/releases/download/v2.6.4/easytier-linux-{_arch}-v2.6.4.zip",
           os.path.join(STAGE, f"easytier-linux-{_arch}-2.6.4.zip"))

    # ---- 指纹 ----
    # 散装中间件不入发行版（已打进各自 zip）
    for f in ("libgl4es_114.so", "libEGL_angle.so", "libGLESv2_angle.so", "libvgpu.so"):
        p = os.path.join(STAGE, f)
        if os.path.exists(p):
            os.remove(p)
    manifest = {}
    for f in sorted(os.listdir(STAGE)):
        if f.startswith(".jre-"):
            continue
        h = hashlib.sha256(open(os.path.join(STAGE, f), "rb").read()).hexdigest()
        manifest[f] = h
        print(f"{h[:16]}…  {f}  ({os.path.getsize(os.path.join(STAGE, f))//1024} KB)")
    with open(os.path.join(STAGE, "SHA256SUMS.txt"), "w") as fh:
        for f, h in manifest.items():
            fh.write(f"{h}  {f}\n")
    manifest["SHA256SUMS.txt"] = hashlib.sha256(
        open(os.path.join(STAGE, "SHA256SUMS.txt"), "rb").read()).hexdigest()

    if not args.upload:
        print("[done] 仅打包（--upload 上传）")
        return

    token = subprocess.run(
        ["git", "config", "--get", "remote.origin.url"], capture_output=True, text=True, cwd=ROOT
    ).stdout.strip()
    token = token.removeprefix("https://").removesuffix("@*")
    token = token.split("@")[0]
    if not token:
        sys.exit("拿不到 git token")

    api = f"https://api.github.com/repos/{REPO}"
    hdr = {"Authorization": f"token {token}", "Accept": "application/vnd.github+json"}

    req = urllib.request.Request(f"{api}/releases/tags/{TAG}", headers=hdr)
    try:
        rel = json.load(urllib.request.urlopen(req))
        print(f"[release] {TAG} 已存在（id={rel['id']}）")
    except Exception:
        body = json.dumps({
            "tag_name": TAG,
            "target_commitish": "main",
            "name": "运行时资源仓（Runtime Assets）",
            "body": "线上运行时资源统一入口（预发行版，独立于版本发布）：渲染器 pack / JRE / LWJGL 源 APK。\n\n"
                    "替换维护：修改上游文件后重跑 `scripts/assets_release.py --upload`（clobber 覆盖同名资产）。\n\n"
                    f"当前资产指纹见 SHA256SUMS.txt（生成于 2026-11-30，v0.2.37）。",
            "draft": False,
            "prerelease": True,
        }).encode()
        req = urllib.request.Request(f"{api}/releases", data=body, headers=hdr, method="POST")
        rel = json.load(urllib.request.urlopen(req))
        print(f"[release] 已创建 {TAG}（id={rel['id']}）")

    upload_url = rel["upload_url"].split("{")[0] + "?name={name}"
    assets_by_name = {a["name"]: a for a in rel.get("assets", [])}

    files = sorted(os.listdir(STAGE))
    for f in files:
        if f.startswith(".jre-"):
            continue
        path = os.path.join(STAGE, f)
        local = manifest[f]
        remote = assets_by_name.get(f)
        # 内容一致跳过（GitHub 资产 digest = sha256），替换维护只传变更文件
        if remote and remote.get("digest") == f"sha256:{local}":
            print(f"[skip] {f}（远端一致）")
            continue
        if remote:
            urllib.request.urlopen(urllib.request.Request(
                f"{api}/releases/assets/{remote['id']}", headers=hdr, method="DELETE"))
            print(f"[re-upload] {f}（旧资产已删）")
        data = open(path, "rb").read()
        req = urllib.request.Request(upload_url.format(name=f), data=data,
                                     headers={"Authorization": f"token {token}",
                                              "Content-Type": "application/octet-stream"},
                                     method="POST")
        urllib.request.urlopen(req)
        print(f"[upload] {f} ({len(data)//1024} KB)")
    print("[done] runtime-assets 预发行版已同步")


if __name__ == "__main__":
    main()
