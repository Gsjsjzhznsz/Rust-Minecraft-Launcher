// QuartzDyldLVBypass.h —— TXM / UniversalJIT26Extension 握手 + dyld Library
// Validation bypass（v0.2.84，Prisma-Minecraft-iOS-Launcher2 机制整编移植）。
//
// 病历（用户装机：iPad Air M4 / iPadOS 27.0.1 / 非越狱 LiveContainer /
// StikDebug 侧 JIT，CS_DEBUGGED 已就绪）：精简 IPA（BUNDLE_JRES=false）的
// JRE 与非核心渲染器走运行期在线下载（Documents/quartz-game/），下载 dylib
// 无代码签名 → 启动 MC 1.20.4 时 dlopen libjli.dylib 报
//   code signature invalid (errno=1)
// 同机同 LC 下参考仓库 Prisma-Minecraft-iOS-Launcher2 可正常 dlopen
// Documents/ 下在线下载的 .dylib —— 其手段 = 启动前 TXM 探测 +
// UniversalJIT26Extension.js 调试器握手（保持调试器挂载）+ dyld mmap/fcntl
// 补丁（redirectFunctionMirrored 变体）。本文件把该机制移植进 Quartz 桥层。
//
// 机制全景（移植自 Prisma2 main 分支）：
//   Natives/dyld_bypass_validation.m —— dyld 内 mmap/fcntl 系统调用桩补丁
//       （hooked_mmap / hooked___fcntl，三变体 redirectFunction + Dopamine 兜底）
//   Natives/utils.m                  —— JIT26 裸函数族（brk #0x69 / #0xf00d
//       调试器通道）、SIGTRAP 安全网（JIT26TrapCatch + sigsetjmp）、TXM 探测
//       （/private/preboot FUD 扫描 + MobileGestalt 启发式回退）、JITFlags
//   Natives/JavaLauncher.m           —— launchJVM 握手序列（Task91/301/302/342）
//
// 时序要求：本进程第一次 dlopen 任何在线下载 dylib（libjli / 渲染器）之前
// 必须完成 —— quartz_ios_launch_game() 在 quartz_ios_host_launch() 之前、
// quartz_ios_renderer_load() 在 Rust 侧 dlopen 之前各触发一次（幂等）。

#pragma once
#include <Foundation/Foundation.h>

NS_ASSUME_NONNULL_BEGIN

// ---------------------------------------------------------------------------
// 幂等主入口：TXM / UniversalJIT26 握手 + DyldLVBypass 初始化。
//
// 幂等语义：成功（0）后本进程内后续调用直接短路返回 0；失败态（1/2/3）不
// 缓存 —— 用户修复外部条件（脚本指派 / 调试器附加）后重调可重试。底层
// dyld 补丁本身一次性（对齐 Prisma static bypassed 语义，失败需重启 app）。
//
// 返回值：
//   0 = bypass 已就绪（TXM 握手成功并完成 dyld 补丁，或非 TXM 设备直装补丁）
//   1 = legacy JIT 脚本（探针区域地址非 Universal 口径）：已自动把
//       UniversalJIT26.js 写入 LiveContainer LCAppInfo.plist（jitLaunchScriptJs）
//       或导出到 Documents/ —— 需重启 LiveContainer / 在 StikDebug 重指派脚本
//   2 = JIT26 调试器未应答 brk #0x69（探针区域创建超时/失败，SIGTRAP 安全网
//       已兜底）—— 调试器未附加或已死，dlopen 下载 dylib 必然签名失败
//   3 = 包内缺 UniversalJIT26(.Extension).js 资源（构建面问题）
//   4 = dyld 补丁未完成（mmap/fcntl 搜索-补丁失败且 Dopamine 兜底未命中）
//       —— 需重启 app 重试；日志含逐变体诊断
// 非 0 时调用方应优雅中止启动并透出 quartz_ios_last_error（继续只会以
// dlopen code signature invalid 收场，徒增误诊）。
// ---------------------------------------------------------------------------
void quartz_ios_set_log_file(const char *_Nullable path);
void quartz_ios_log_line(NSString *msg);
int quartz_dyldlv_prepare(void);
int quartz_ios_needs_mirrored_codecache(void);
BOOL DeviceHasTXM(void);
BOOL quartz_dyld_prepare_rx_region_if_txm(void *addr, size_t len);

NS_ASSUME_NONNULL_END
