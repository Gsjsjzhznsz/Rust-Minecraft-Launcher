#!/usr/bin/env python3
"""构建 Quartz 安卓 LWJGL3 运行时包（v3+，FCL 1.3.5.0 来源）。

背景（v0.2.51 闪退根治）：
  gladiolus(2025-01-17) 的 lwjgl-glfw-classes.jar 缺 GLFW 3.4 API —— MC 26.2
  的 GLX._initGlfw 调 GLFW.glfwPlatformSupported(int) 直接 NoSuchMethodError
  崩溃（launch-1796310489 实机）。FCL 1.3.5.0（2026-12-02，支持最新 MC 的活跃
  移植）的 LWJGL 3.3.3 组件集经字节码比对：
  - GLFW.class 150 方法（含 glfwPlatformSupported/glfwGetPlatform/glfwInitHint
    全套 GLFW 3.4 API，Java 实现，无需桥新增 native —— 仅多一个
    nativeInitializeGLFWNativeBridge()V，桥侧 no-op 导出即可）；
  - 12 个 native 方法中 11 个与 quartz-bridge 现有导出逐一对应
    （CallbackBridge 4 个也一致）；Functions 表 dlsym 的 pojav* C 符号与
    桥 #[export_name] 导出完全同名；
  - keyDownBuffer/mouseDownBuffer/internalChangeMonitorSize/
    internalWindowSizeChanged 等桥依赖成员全部在位。
  另收编 FCL 的按 JNA 版本构建的 bionic libjnidispatch.so（5.13.0–5.19.1），
  根治 MC 26.2（jna 5.17.0 期望 JNI 7.0.4）与旧包 6.1.6 的版本错位噪音。

r3（v0.2.55，MC 26.2 VulkanBackend 实机崩溃根治）：合并集补入
  lwjgl-vulkan.jar（2754 类，纯 Java 绑定，与 core 3.3.3 同源配对）。
  旧假设「MC tryLoadingVulkan 是 catch-WARN，缺 vulkan 类无害」被
  launch-1796398912 实机证伪 —— MC 26.2 的
  PreferredGraphicsApi.getBackendsToTry（Minecraft.<init>）会无条件
  类加载 com.mojang.blaze3d.vulkan.VulkanBackend，其 <clinit> 引用
  org.lwjgl.vulkan.VkPhysicalDeviceProperties2，NoClassDefFoundError
  不被捕获直接崩（桌面版 MC 每份安装都带 lwjgl-vulkan.jar，MC 从不
  处理其缺失）。补类后 <clinit> 可过；真到 Vulkan 初始化阶段
  （FCL 无 bionic liblwjgl_vulkan.so）UnsatisfiedLinkError 走
  tryLoadingVulkan / backend try 循环的 catch-WARN 路径回落 OpenGL
  （mobilegl/EGL 桥），与桌面「无 Vulkan 运行时」同语义。

r5（v0.2.56，MC 26.2 GLFWPreeditCallbackI 实机崩溃根治）：组件集整体
  升级为 FCL 的 LWJGL 3.4.1 目录。MC 26.2 KeyboardHandler.setup 引用
  org.lwjgl.glfw.GLFWPreeditCallbackI（GLFW 3.4 IME 绑定，launch-1796446345
  实机 NoClassDefFoundError 崩溃 —— r4 的 3.3.3 组件集无此类）；且下一
  步必碰 GLFW.glfwSetPreeditCallback（3.3.3 GLFW.class 亦无 →
  NoSuchMethodError）。FCL 3.4.1 集：全套 Preedit/IME 回调类 +
  glfwSetPreeditCallback 等 Java 实现（FCL 桩，无新增 pojav* dlsym 符号）
  + internalGetGamepadDataPointer / CallbackBridge 新增 4 个 gamepad/notify
  native（quartz-bridge 同步 no-op stub 兑底）。桥 ABI 比对：3.4.1
  GLFW.class 的 pojavexec/libpojavexec.so/POJAV_RENDERER/CallbackBridge
  钩子与 3.3.3 同机制，原有 12+4 native 名字不变。

产物布局（quartz-lwjgl3-android-arm64.zip）：
  lwjgl-glfw-classes.jar        合并类 jar（core+glfw/opengl+openal+stb+tinyfd+freetype）
  natives/liblwjgl*.so ...      FCL 3.3.3 bionic natives + libopenal + 默认 jnidispatch(5.17.0)
  jna/<ver>/libjnidispatch.so   按 JNA 版本专用（启动时按 classpath 的 jna 版本注入 boot path）
  pack-version                  文本标记

用法：python3 scripts/build_lwjgl33_pack.py [--apk /path/to/fcl.apk] [--out out.zip]
"""
import argparse
import io
import pathlib
import struct
import sys
import zipfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

# FCL 1.3.5.0 APK 内的 LWJGL 组件 jar（合并入 classes.jar）。
# r5 起切换 3.4.1 目录：MC 26.2 需要 GLFWPreeditCallbackI 等 GLFW 3.4 IME
# 绑定（3.3.3 组件集无此类的实机崩溃见模块头注释）。
# r3 起补入 lwjgl-vulkan.jar：MC 26.2 VulkanBackend.<clinit> 无条件类加载
# org.lwjgl.vulkan.*，缺失即 NoClassDefFoundError 崩溃（桌面 MC 必带此 jar）。
FCL_LWJGL_DIR = "assets/app_runtime/lwjgl/3.4.1"
FCL_JARS = [
    f"{FCL_LWJGL_DIR}/lwjgl.jar",
    f"{FCL_LWJGL_DIR}/lwjgl-3.4.1-merged-modules.jar",
    f"{FCL_LWJGL_DIR}/lwjgl-openal.jar",
    f"{FCL_LWJGL_DIR}/lwjgl-stb.jar",
    f"{FCL_LWJGL_DIR}/lwjgl-tinyfd.jar",
    f"{FCL_LWJGL_DIR}/lwjgl-freetype.jar",
    f"{FCL_LWJGL_DIR}/lwjgl-vulkan.jar",
]
# 排除：lwjgl-lwjglx（LWJGL2 兼容，1.20+ 不需要）、nanovg/vma/shaderc/spvc
# （MC 不用）。vulkan 无 bionic natives（FCL 同样不带），类加载后真初始化
# UnsatisfiedLinkError 由 MC 的 tryLoadingVulkan / backend try 循环兜住回落
# OpenGL —— 与桌面无 Vulkan 运行时同语义。
FCL_NATIVES = [
    f"{FCL_LWJGL_DIR}/natives/arm64-v8a/liblwjgl.so",
    f"{FCL_LWJGL_DIR}/natives/arm64-v8a/liblwjgl_opengl.so",
    f"{FCL_LWJGL_DIR}/natives/arm64-v8a/liblwjgl_stb.so",
    f"{FCL_LWJGL_DIR}/natives/arm64-v8a/liblwjgl_tinyfd.so",
    f"{FCL_LWJGL_DIR}/natives/arm64-v8a/libfreetype.so",
    "lib/arm64-v8a/libopenal.so",
]
JNA_VERSIONS = ["5.13.0", "5.14.0", "5.15.0", "5.16.0", "5.17.0", "5.18.0", "5.19.1"]
DEFAULT_JNA = "5.17.0"  # MC 26.x 的 jna 版本

PACK_VERSION = "fcl-1.3.5.0-lwjgl3.4.1-r5"


def elf_machine_aarch64(data: bytes) -> bool:
    return data[:4] == b"\x7fELF" and data[4] == 2 and data[18] == 0xB7 and data[19] == 0


def merge_jars(apk: zipfile.ZipFile) -> bytes:
    """按 FCL_JARS 顺序合并为单一 jar；同名类字节不同即硬失败。"""
    merged: dict[str, bytes] = {}
    meta: list[tuple[str, bytes]] = []
    dirs: set[str] = set()
    for jar_path in FCL_JARS:
        data = apk.read(jar_path)
        with zipfile.ZipFile(io.BytesIO(data)) as j:
            for info in j.infolist():
                if info.filename.endswith("/"):
                    dirs.add(info.filename)
                    continue
                payload = j.read(info.filename)
                if info.filename.startswith("META-INF/"):
                    # 各 jar 的签名/MANIFEST 互相冲突，全部丢弃；合并产物统一
                    # 用第一个 jar 的 MANIFEST（LWJGL 类未签名，去签名不影响加载）。
                    continue
                if info.filename in merged:
                    if merged[info.filename] != payload:
                        raise SystemExit(
                            f"合并冲突：{info.filename} 在多来源 jar 中字节不同"
                        )
                    continue
                merged[info.filename] = payload
    # MANIFEST 从第一个 jar 保留
    first = zipfile.ZipFile(io.BytesIO(apk.read(FCL_JARS[0])))
    manifest = first.read("META-INF/MANIFEST.MF")

    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as out:
        out.writestr("META-INF/MANIFEST.MF", manifest)
        for d in sorted(dirs):
            out.writestr(zipfile.ZipInfo(d), b"")
        for name in sorted(merged):
            out.writestr(name, merged[name])
    return buf.getvalue()


def class_contains(jar_bytes: bytes, cls: str, needle: bytes) -> bool:
    with zipfile.ZipFile(io.BytesIO(jar_bytes)) as z:
        return needle in z.read(cls)


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--apk", default="/tmp/qzdiag/fcl.apk")
    ap.add_argument("--out", default="/tmp/qzdiag/quartz-lwjgl3-android-arm64.zip")
    args = ap.parse_args()

    apk_path = pathlib.Path(args.apk)
    if not apk_path.exists():
        raise SystemExit(f"APK 不存在：{apk_path}（先下载 FCL release arm64 APK）")
    apk = zipfile.ZipFile(apk_path)

    jar = merge_jars(apk)

    # ---- 契约自检（构建期钉死，错包当场红） ----
    glfw = "org/lwjgl/glfw/GLFW.class"
    for needle in (b"glfwPlatformSupported", b"glfwGetPlatform", b"internalChangeMonitorSize",
                   b"internalWindowSizeChanged", b"keyDownBuffer", b"mouseDownBuffer",
                   b"nativeInitializeGLFWNativeBridge", b"pojavexec"):
        assert needle in bytes(jar) or class_contains(jar, glfw, needle), (
            f"合并 jar 缺关键符号 {needle.decode()}"
        )
    # GLFW.class 与核心类必须在位（freetype 在 3.3.x 位于 org/lwjgl/util/freetype）
    with zipfile.ZipFile(io.BytesIO(jar)) as z:
        names = set(z.namelist())
        for req in (glfw, "org/lwjgl/Version.class", "org/lwjgl/system/JNI.class",
                    "org/lwjgl/opengl/GL11C.class", "org/lwjgl/openal/AL10.class",
                    "org/lwjgl/stb/STBImage.class",
        # r5：MC 26.2 KeyboardHandler.setup 必需（3.3.3 组件集缺 → 实机
        # NoClassDefFoundError，launch-1796446345）
        "org/lwjgl/glfw/GLFWPreeditCallback.class",
        "org/lwjgl/glfw/GLFWPreeditCallbackI.class",
        "org/lwjgl/glfw/GLFWPreeditCandidateCallbackI.class",
        "org/lwjgl/glfw/GLFWIMEStatusCallbackI.class",
        # r3：MC 26.2 VulkanBackend.<clinit> 必需（缺则 NoClassDefFoundError 崩）
        "org/lwjgl/vulkan/VK.class",
        "org/lwjgl/vulkan/VkPhysicalDeviceProperties2.class",
        "org/lwjgl/vulkan/VkInstance.class"):
            assert req in names, f"合并 jar 缺 {req}"
        vk_count = sum(1 for n in names if n.startswith("org/lwjgl/vulkan/")
                       and n.endswith(".class"))
        assert vk_count >= 2500, f"vulkan 类仅 {vk_count}（<2500，vulkan 模块漏并）"
        ft_count = sum(1 for n in names if n.startswith("org/lwjgl/util/freetype/")
                       and n.endswith(".class"))
        assert ft_count >= 200, f"freetype 类仅 {ft_count}（<200，模块漏并）"
        manifest = z.read("META-INF/MANIFEST.MF").decode("utf-8", "replace")
        assert "Multi-Release: true" in manifest, (
            "合并 jar MANIFEST 缺 Multi-Release: true（META-INF/versions 覆盖类将不生效）"
        )
        # 逐类抽验 GLFW 3.4 API 方法真存在（防只看到常量字符串）
        from cfparse_lite import parse_methods  # 内联小解析器（scripts/cfparse_lite.py）
        ms = parse_methods(z.read(glfw))
        natives = [n for n, d, f in ms if f == "N"]
        assert "nativeInitializeGLFWNativeBridge" in natives, "GLFW 桥初始化钩子缺失"
        # r5：3.4.1 = 12 个原有 + internalGetGamepadDataPointer（桥已 stub 兑底）
        assert len(natives) == 13, f"GLFW native 方法数 {len(natives)} != 13"
        assert "internalGetGamepadDataPointer" in natives, "3.4.1 新增 gamepad native 缺失"
        jnames = [n for n, d, f in ms]
        for m in ("glfwPlatformSupported", "glfwGetPlatform", "glfwInitHint",
                  # r5：MC 26.2 IME 链（Java 实现，FCL 桩）
                  "glfwSetPreeditCallback", "glfwSetPreeditCandidateCallback",
                  "glfwSetIMEStatusCallback"):
            assert m in jnames, f"GLFW 3.4 API 缺 {m}"
        # r5：CallbackBridge 契约（桥同步 stub 4 个新增 native）
        cb = parse_methods(z.read("org/lwjgl/glfw/CallbackBridge.class"))
        cb_natives = [n for n, d, f in cb if f == "N"]
        for m in ("nativeSendData", "nativeSetInputReady", "nativeClipboard",
                  "nativeSetGrabbing", "nativeNotifyLauncher",
                  "nativeEnableGamepadDirectInput", "nativeCreateGamepadButtonBuffer",
                  "nativeCreateGamepadAxisBuffer"):
            assert m in cb_natives, f"CallbackBridge native 缺 {m}"

    out = pathlib.Path(args.out)
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("pack-version", PACK_VERSION + "\n")
        z.writestr("lwjgl-glfw-classes.jar", jar)
        for src in FCL_NATIVES:
            data = apk.read(src)
            assert elf_machine_aarch64(data), f"{src} 非 aarch64 ELF"
            z.writestr("natives/" + src.rsplit("/", 1)[1], data)
        # 逐 JNA 版本专用 bionic libjnidispatch（jna.boot.library.path 注入点）
        jna_blobs: dict[str, bytes] = {}
        for ver in JNA_VERSIONS:
            data = apk.read(f"assets/app_runtime/jna/{ver}/natives/arm64-v8a/libjnidispatch.so")
            assert elf_machine_aarch64(data), f"jna/{ver} 非 aarch64 ELF"
            jna_blobs[ver] = data
            z.writestr(f"jna/{ver}/libjnidispatch.so", data)
        # 默认份 jnidispatch（natives/ 内，未收录 jna 版本的回落 —— r1 首发漏写
        # 致设备端「包内缺少条目：natives/libjnidispatch.so」全量复现，r2 补齐）
        z.writestr("natives/libjnidispatch.so", jna_blobs[DEFAULT_JNA])

    # ---- 终检：与 quartz-core 消费端契约逐条对账（错包当场红） ----
    # 契约来源：crates/quartz-core/src/lwjgl.rs 的 PACK_MEMBERS + JNA_VERSIONS。
    REQUIRED = {
        "pack-version",
        "lwjgl-glfw-classes.jar",
        "natives/liblwjgl.so",
        "natives/liblwjgl_opengl.so",
        "natives/liblwjgl_stb.so",
        "natives/liblwjgl_tinyfd.so",
        "natives/libfreetype.so",
        "natives/libopenal.so",
        "natives/libjnidispatch.so",
    } | {f"jna/{v}/libjnidispatch.so" for v in JNA_VERSIONS}
    with zipfile.ZipFile(out) as zz:
        names = set(zz.namelist())
    missing = REQUIRED - names
    extra = names - REQUIRED
    assert not missing, f"pack 缺消费端必需条目：{sorted(missing)}"
    if extra:
        print(f"WARN pack 含未约定条目（消费端按清单忽略）：{sorted(extra)}")

    size = out.stat().st_size
    print(f"OK {out} {size} 字节（pack={PACK_VERSION}，jar={len(jar)}，契约 {len(REQUIRED)} 条目对账通过）")


if __name__ == "__main__":
    main()
