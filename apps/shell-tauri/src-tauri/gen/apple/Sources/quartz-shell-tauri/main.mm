#import "../QuartzIosBridge/QuartzRuntimeProbe.h"
// Quartz iOS 入口。
// ffi::start_app 由 quartz_shell_lib 的 #[tauri::mobile_entry_point] 导出
// （apps/shell-tauri/src-tauri/src/lib.rs run()），iOS 上 Tauri 在 Rust 侧
// 创建 WKWebView 并装配 UI。ObjC 启动桥（QuartzIosBridge）经 libapp.a 同链接
// 单元导出 C ABI，由 Rust launch_game 的 iOS 分支 extern 调用。
//
// v0.2.55：no-sandbox 渠道 JIT 自开轨（Prisma-Minecraft-iOS-Launcher2
// Natives/main.m PT_TRACE_ME 流程同款直译）——
//   主进程无 JIT 且签名带 com.apple.private.security.no-sandbox（TrollStore
//   渠道才被内核兑现）→ posix_spawnp 重拉自身（argv 里带空参 ""，子进程
//   argc==2）；子进程 main 最顶端 ptrace(PT_TRACE_ME)：内核随即把父子两个
//   进程都打上 CS_DEBUGGED，子进程停在 SIGSTOP；父 waitpid(WUNTRACED) 收住 →
//   PT_DETACH → SIGTERM → wait() 收尾 —— 此后本进程 csops 查得 CS_DEBUGGED，
//   W^X JIT 可用（MAP_JIT/可执行页放行），无需 StikJIT/SideStore 等外部工具。
//   普通侧载包无 no-sandbox（内核不兑现）→ 跳过自开轨，仍走既有深链门禁。
//   硬约束（Prisma main.m:1117 注释）：两个分支必须置于一切初始化之前，
//   尤其子进程分支 —— 子进程只做 ptrace 后立刻返回，绝不能跑 Tauri/ObjC 装配。

#include "bindings/bindings.h"

#include <signal.h>
#include <spawn.h>
#include <sys/wait.h>

// iOS SDK（iphoneos）不暴露 sys/ptrace.h（macOS 专属头）—— Prisma/Amethyst
// 谱系同款手写声明：PT_TRACE_ME=0 / PT_DETACH=11（BSD ptrace 请求码）。
// 符号在 libsystem_kernel，C 链接直接可解析。
#ifndef PT_TRACE_ME
#define PT_TRACE_ME 0
#endif
#ifndef PT_DETACH
#define PT_DETACH 11
#endif
extern "C" int ptrace(int request, int pid, void *addr, int data);

extern "C" {
    // QuartzIosBridge.m（libapp.a 同链接单元，链接期符号解析）
    int quartz_ios_cs_debugged(void);
    bool quartz_ios_has_no_sandbox_ent(void);
}

extern char **environ;

extern "C" {
    // QuartzIosBridge.m（v0.2.63）：libjli（macOS/iOS 移植版）apple_main 线程
    // dlsym(RTLD_DEFAULT, "main") 重入契约 —— 机制详见 QuartzIosBridge.m
    // 重入块注释。Prisma/Amethyst 谱系 main() 顶端契约同款直译。
    int quartz_jvm_reentry_active(void);
    int quartz_jvm_reentry_main(int argc, char *argv[]);
}

int main(int argc, char * argv[]) {
        // ---- 0) libjli apple_main 重入分支（必须最先于一切初始化判定：
        //      重入时 argv 是 java 命令行（argc=31 等），任何 JIT 子进程判定 /
        //      ptrace / posix_spawn / Tauri 装配都不得执行 —— Prisma
        //      main.m:1117 硬约束同款。成功路径本分支永不返回（JVM 终结即
        //      进程 exit）。----
        if (quartz_jvm_reentry_active()) {
                return quartz_jvm_reentry_main(argc, argv);
        }
        // ---- 子进程分支（父进程 spawn 自身时传入 ""，argc==2）。必须最先判定：
        //      内核已把本进程标 CS_DEBUGGED 并停在 SIGSTOP，父进程 waitpid 收住
        //      后 DETACH+SIGTERM；本进程只做 ptrace 后返回，绝不进入 Tauri 装配。----
        if (argc == 2 && !quartz_ios_cs_debugged()) {
                int ret = ptrace(PT_TRACE_ME, 0, 0, 0);
                return ret;
        }
        // ---- 主进程：无 JIT + 持 no-sandbox entitlement → 自重拉起开 JIT。
        //      spawn 失败（权限/沙盒拒）静默走原路径 —— 深链门禁兜底。----
        if (!quartz_ios_cs_debugged() && quartz_ios_has_no_sandbox_ent()) {
                pid_t pid = -1;
                char *child_argv[] = { argv[0], (char *)"", nullptr };
                int rc = posix_spawnp(&pid, argv[0], nullptr, nullptr, child_argv, environ);
                if (rc == 0) {
                        waitpid(pid, nullptr, WUNTRACED);
                        ptrace(PT_DETACH, pid, nullptr, 0);
                        kill(pid, SIGTERM);
                        wait(nullptr);
                }
        }
        quartz_probe_install();
        ffi::start_app();
        return 0;
}
