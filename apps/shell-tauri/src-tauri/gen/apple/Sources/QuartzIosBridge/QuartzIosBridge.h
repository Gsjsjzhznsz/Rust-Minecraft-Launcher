// Quartz iOS 游戏启动桥（ObjC）——契约层，M-i0 地基（v0.2.46）。
//
// 架构参照（docs/IOS-ADAPTATION-PLAN.md §4）：
//   Android 端 Quartz 用 :game 独立进程 + dlopen libjvm.so → JNI_CreateJavaVM；
//   iOS 禁 fork，Prisma/Pojav 谱系统一走「同进程 dlopen libjli.dylib →
//   JLI_Launch（分线程）」，本文件是同一机制的 Quartz iOS 版。
//
// 错误码与 Prisma JavaLauncher.h 对齐（负数为启动器侧错误）：
//   -1  JIT 未启用 / legacy JIT 脚本需要重启（M-i1 接入 JIT 引导后返回）
//   -2  JLI_Launch 符号缺失
//   -3  无可用 JRE 运行时（libjli.dylib 或 libjvm.dylib 缺失）
//   -4  dlopen libjli 失败（dlerror 原文经 quartz_ios_last_error 读回）
//   -5  进程内 JVM 已创建过（同进程二次 JLI_Launch 必崩，需重启 app）
//   -100 plan_json 解析失败
//   -101 参数为空（jre_root 缺失）
//   0   JVM 已在本线程启动完成并返回（Prisma 语义：JLI_Launch 的返回值）
//
// 进程内 JVM 只能创建一次：任何一次 JLI_Launch（游戏或 headless）后本进程
// 不可再次启动，调用方据此提示用户重启 app。
//
// M-i0 边界（刻意留空，防止"能跑但跑不对"）：
//   * 渲染链（EGL 桥 / IOSurface / 渲染器 dylib）M-i2 落地，launch 成功也不
//     挂窗口——JLI 阶段即可验证 JVM/运行时/签名三条根因；
//   * JIT 引导 UI（StikDebug/SideStore 深链 + 120s 有界等待）M-i1 落地；
//   * exit 抑制（headless 装 Forge）M-i1 落地。

#pragma once
#include <Foundation/Foundation.h>

NS_ASSUME_NONNULL_BEGIN

// ---------------------------------------------------------------------------
// C ABI（Rust 侧 extern "C" 调用；libapp.a 同链接单元，符号直接解析）
// ---------------------------------------------------------------------------

// 探测启动环境，写 JSON 到 out_buf（截断安全）。
// 返回 0；JSON 字段：
//   jit_state        0=未启用 1=已启用（get-task-allow）2=TrollStore 自动 JIT
//   jre_ready        bool（QUARTZ_JRE_ROOT 下 libjli+libjvm 均存在）
//   jre_root         解析出的 JRE 根目录（空串=未配置）
//   jvm_used         bool（本进程 JVM 是否已创建过）
//   device_model     UIDevice model（iPad/iPhone）
//   os_version       iOS 版本串
int quartz_ios_probe_environment(char *out_buf, int out_len);

// 启动游戏 JVM（同进程 JLI_Launch）。
// plan_json 字段（quartz-core LaunchPlan 序列化）：
//   jvm_args[] / classpath[] / main_class / game_args[] / working_dir
// jre_root：JRE pack 根目录（含 lib/libjli.dylib）。
// 阻塞语义：在调用线程完成 env 装配 + dlopen + argv 装配，JLI_Launch 在
// 独立线程跑（HACK_IGNORE_START_ON_FIRST_THREAD=1）；返回值=JLI 启动结果。
int quartz_ios_launch_game(const char *plan_json, const char *jre_root);

// 最近一次失败的 dlerror / 诊断原文（UTF-8，空串安全）。
int quartz_ios_last_error(char *out_buf, int out_len);

// ---------------------------------------------------------------------------
// v0.2.59 权威路径导出（路径自愈 + 内置 JRE 锚点；Rust 侧 extern "C" 消费）
// ---------------------------------------------------------------------------

// iOS 权威 Documents 目录（NSSearchPathForDirectoriesInDomains 直解，
// 替代 HOME 拼接 —— v0.2.59 路径自愈锚点）。返回 0 = 成功；-1 = 解析失败。
int quartz_ios_documents_dir_c(char *out_buf, int out_len);

// 应用包 resourcePath（内置 JRE 装载根：<bundle>/jres/jre<主版本>）。
// 返回 0 = 成功；-1 = 解析失败。
int quartz_ios_bundle_path_c(char *out_buf, int out_len);

// ---------------------------------------------------------------------------
// v0.2.55：JIT 自开轨判定面 + 连续 VA 预检（Prisma main.m/utils 直译）。
// ---------------------------------------------------------------------------

// 进程 CS_DEBUGGED 位实况（仅 csops，不含 entitlement 快路径）。
// main.mm PT_TRACE_ME 自开流程在一切初始化之前消费：子进程分支（argc==2）
// 与主进程 spawn 判定都用它。
int quartz_ios_cs_debugged(void);

// no-sandbox entitlement 签名真值（SecTask，Prisma getEntitlementValue 口径）。
// TrollStore 渠道为 YES —— main.mm 据此决定是否 posix_spawnp 自重拉起开 JIT。
// 普通侧载包内核不兑现该权限，spawn 会被沙盒拒（EPERM）—— 未签即跳过自开轨，
// 走既有深链门禁（ensure_jit_ready）。
BOOL quartz_ios_has_no_sandbox_ent(void);

// 连续 VA 预检（Prisma validateVirtualMemorySpace 同款）：试探 mb MB 连续
// 地址空间可否 mmap 预留（MAP_ANONYMOUS，成功即释放）。返回 1 = 可行。
// QuartzMemory.h 在 -Xmx 定值前消费（512MB 步进降档，下限 1024MB）。
int quartz_ios_validate_va_space(int mb);

// ---------------------------------------------------------------------------
// UIKit owns the CAMetalLayer. QuartzRender.c owns EGL and presentation.
int quartz_ios_surface_create(int width, int height);
void quartz_ios_surface_dispose(void);
int quartz_ios_surface_resize(int width, int height);

NS_ASSUME_NONNULL_END
