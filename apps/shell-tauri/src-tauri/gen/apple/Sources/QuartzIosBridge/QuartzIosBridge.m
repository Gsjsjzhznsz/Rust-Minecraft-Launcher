#include <errno.h>
#import "QuartzRuntimeProbe.h"
// Quartz iOS 游戏启动桥实现 —— M-i0 契约层（v0.2.46）。
// 机制与错误码见 QuartzIosBridge.h 头注释；方案文档 docs/IOS-ADAPTATION-PLAN.md。
//
// JLI_Launch 签名（OpenJDK jli 目标头，Pojav iOS / Prisma 同款）：
//   jint JLI_Launch(int argc, char **argv,
//                   int jargc, const char **jargv,
//                   int appclassc, const char **appclassv,
//                   const char *fullversion, const char *dotversion,
//                   const char *pname, const char *lname,
//                   jboolean javaargs, jboolean cpwildcard,
//                   jboolean javaw, jint ergo);
// argv[0] 约定为 java 可执行名，后续依次是 jvm 参数、-cp、主类、游戏参数。

#import "QuartzIosBridge.h"
#include <dlfcn.h>
#include <execinfo.h>
#include <fcntl.h>
#include <mach/mach.h>
#include <math.h>
#include <objc/runtime.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/sysctl.h>
#include "QuartzLaunchGate.h"
#include "QuartzInput.h"
#include "QuartzEvents.h"
#include "QuartzMemory.h"
#include <time.h>
#include <unistd.h>

#import <UIKit/UIKit.h>

#include "QuartzJVM.h"

static char gQuartzLastError[2048] = {0};          // 诊断原文（dlerror 族）
static void *gQuartzJliHandle = NULL;              // libjli.dylib dlopen 句柄
// v0.2.64：_main trampoline hook dylib（jlihook/QuartzJliHook.c）句柄 ——
// apple_main 的 dlsym(RTLD_DEFAULT, "main") 在主二进制导出 trie 缺 _main
// （ld-prime 默认不导出可执行符号）时的确定性命中点，详见 dylib 源文件头注。
static void *gQuartzJliHookHandle = NULL;

static void quartz_set_last_error(NSString *msg) {
    if (!msg) return;
    // 调用方均在 launch_game 串行路径上，无并发写风险；直接拷贝。
    strlcpy(gQuartzLastError, msg.UTF8String, sizeof(gQuartzLastError));
    NSLog(@"[QuartzIosBridge] error: %@", msg);
}

// ---------------------------------------------------------------------------
// JIT 状态探测（Prisma 口径：签名 entitlement 判定，csops 不依赖私有框架）
// ---------------------------------------------------------------------------

// csops 系统调用（不在公开头，sys/types 自带常量足够）
extern int csops(pid_t pid, unsigned int ops, void *userau, size_t usersize);
#ifndef CS_OPS_ENTITLEMENTS_BITSET
#define CS_OPS_ENTITLEMENTS_BITSET 7
#endif
// get-task-allow 在 entitlement 位图中的位（Prisma/Amethyst 同款常量）
#ifndef CS_GET_TASK_ALLOW_ENTITLEMENT
#define CS_GET_TASK_ALLOW_ENTITLEMENT 0x00000001
#endif

// ---- v0.2.53：SecTask 签名 entitlement 读取（Prisma getEntitlementValue 同款；
//      Security.framework 已链接，iOS 侧无需额外依赖）----
extern void *SecTaskCreateFromSelf(void *allocator);
extern CFTypeRef SecTaskCopyValueForEntitlement(void *task, CFStringRef entitlement, CFErrorRef *error);

static BOOL quartz_entitlement_bool(NSString *key) {
    void *task = SecTaskCreateFromSelf(NULL);
    if (!task) return NO;
    CFTypeRef value = SecTaskCopyValueForEntitlement(task, (__bridge CFStringRef)key, NULL);
    CFRelease(task);
    if (!value) return NO;
    BOOL result = YES;
    if ([(__bridge id)value isKindOfClass:[NSNumber class]]) {
        result = [(__bridge id)value boolValue];
    }
    CFRelease(value);
    return result;
}

// ---- v0.2.53：Jetsam 任务限额自改 + 进程内存权威读数 ----
// memorystatus_control（libsystem_kernel 私有导出）：需
// com.apple.private.memorystatus entitlement 才被内核兑现（TrollStore 渠道），
// 限额单位 MB（MEMORYSTATUS_CMD_SET_JETSAM_HIGH_WATER_MARK）。
extern int memorystatus_control(uint32_t command, int32_t pid, uint32_t flags, void *buffer, size_t buffersize);
#ifndef MEMORYSTATUS_CMD_SET_JETSAM_HIGH_WATER_MARK
#define MEMORYSTATUS_CMD_SET_JETSAM_HIGH_WATER_MARK 1
#endif
// os_proc_available_memory（iOS 13+，libSystem）：「距 Jetsam 击杀还剩多少字节」
// 的权威读数。SDK 已自带声明（size_t 返回）—— 不再裸 extern（Xcode 16.4
// iPhoneOS18.5 实锤 conflicting types），只确认头可见性（Foundation/UIKit
// 模块已引入 os/proc.h）。
#include <os/proc.h>

// ---- v0.2.53：CS_OPS_STATUS + CS_DEBUGGED（JIT 实际就绪判定）----
#ifndef CS_OPS_STATUS
#define CS_OPS_STATUS 0
#endif
#define QUARTZ_CS_DEBUGGED 0x10000000

static BOOL quartz_is_trollstore_real(void) {
    // Prisma Task91 真伪判定：签名标记 AND bundle 旁 _TrollStore 目录。
    // 单靠 entitlement 会把普通侧载包（签名如实含预写标记）误判进
    // apple-magnifier:// 死路 —— JIT 永远无法自动开启（Prisma 装机实锤）。
    if (!quartz_entitlement_bool(@"jb.pmap_cs.custom_trust")) return NO;
    NSString *tsPath = [NSString stringWithFormat:@"%@/../_TrollStore",
                        NSBundle.mainBundle.bundlePath];
    return access(tsPath.fileSystemRepresentation, F_OK) == 0;
}

// JIT 可用判定（Prisma isJITEnabled(false) 同口径）：
// dynamic-codesigning（特权 entitlement）/ TrollStore pmap 信任链 / 越狱
// → 无需调试器直接 YES；否则 CS_DEBUGGED 单独决定（StikJIT/SideStore 等
// 外部工具附加后的持久态；csops 失败按未启用，不用栈垃圾）。
static BOOL quartz_jit_enabled(void) {
    if (quartz_entitlement_bool(@"dynamic-codesigning")) return YES;
    if (quartz_is_trollstore_real()) return YES;
    if (access("/var/jb/usr/bin/trollstore", F_OK) == 0) return YES; // rootless 越狱兜底
    int flags = 0;
    if (csops(getpid(), CS_OPS_STATUS, &flags, sizeof(flags)) == 0) {
        return (flags & QUARTZ_CS_DEBUGGED) != 0;
    }
    return NO;
}

// This bundled JRE uses the debugger mapping protocol in mirrored mode.
// A persistent JIT grant does not imply that the protocol is still serviced.
static BOOL quartzNeedsSession(void) {
    return quartzUsesMirror(NSProcessInfo.processInfo.operatingSystemVersion.majorVersion);
}

// Diagnostic only. A registered exception handler alone is not a debugger.
static int quartzBreakpointHandler(void) {
    exception_mask_t masks[EXC_TYPES_COUNT];
    mach_port_t ports[EXC_TYPES_COUNT];
    exception_behavior_t behaviors[EXC_TYPES_COUNT];
    thread_state_flavor_t flavors[EXC_TYPES_COUNT];
    mach_msg_type_number_t count=EXC_TYPES_COUNT;
    if(task_get_exception_ports(mach_task_self(),EXC_MASK_BREAKPOINT,masks,&count,
        ports,behaviors,flavors)!=KERN_SUCCESS) return -1;
    int present=0;
    for(mach_msg_type_number_t i=0;i<count;i++) {
        if(MACH_PORT_VALID(ports[i])) {
            present=1;
            mach_port_deallocate(mach_task_self(),ports[i]);
        }
    }
    return present;
}

static QuartzGate quartzLaunchStatus(void) {
    BOOL needs=quartzNeedsSession();
    int connected=-1,queryError=0;
    if(needs) {
        int query[]={CTL_KERN,KERN_PROC,KERN_PROC_PID,getpid()};
        struct kinfo_proc info={0};
        size_t size=sizeof info;
        if(sysctl(query,4,&info,&size,NULL,0)!=0) queryError=errno;
        else if(size==sizeof info)
            connected=(info.kp_proc.p_flag & P_TRACED)!=0;
    }
    BOOL jit=quartz_jit_enabled();
    QuartzGate gate=quartz_gate(needs,jit,connected);
    quartz_probe_event([NSString stringWithFormat:@"Q7H gate pid=%d session_required=%d jit=%d attached=%d state=%d query_errno=%d breakpoint_handler=%d os=%@",
        getpid(),needs,jit,connected,gate,queryError,needs ? quartzBreakpointHandler() : -1,NSProcessInfo.processInfo.operatingSystemVersionString]);
    return gate;
}

// ---- v0.2.55：PT_TRACE_ME 自开 JIT 轨判定面（Prisma main.m isJITEnabled(true)
//      同口径直译 —— 仅 csops，不含 entitlement 快路径：entitlement 已授 JIT
//      的设备无需自开。main.mm 在一切初始化之前消费）----
int quartz_ios_cs_debugged(void) {
    int flags = 0;
    if (csops(getpid(), CS_OPS_STATUS, &flags, sizeof(flags)) == 0) {
        return (flags & QUARTZ_CS_DEBUGGED) != 0;
    }
    return 0;
}

BOOL quartz_ios_has_no_sandbox_ent(void) {
    return quartz_entitlement_bool(@"com.apple.private.security.no-sandbox");
}

static BOOL quartz_is_trollstore(void) {
    // 兼容旧探测（quartz_detect_jit_state 消费）：真实判定优先，历史路径互证兜底。
    if (quartz_is_trollstore_real()) return YES;
    if (access("/var/jb/usr/bin/trollstore", F_OK) == 0) return YES;
    if (access("/var/containers/Shared/AppGroup/TrollStore", F_OK) == 0) return YES;
    return NO;
}

static int quartz_detect_jit_state(void) {
    // 1) TrollStore：永久签名 + 自动 JIT（设置 no-sandbox 后由 TrollStore 代开）
    if (quartz_is_trollstore()) return 2;
    // 2) 签名 entitlement：get-task-allow 位（AltStore/SideStore 开发证书直签、
    //    Xcode 直跑均置位）
    uint32_t ent[8] = {0};
    size_t ent_size = sizeof(ent);
    if (csops(getpid(), CS_OPS_ENTITLEMENTS_BITSET, ent, ent_size) == 0) {
        // bitset 首 32 位含 get-task-allow（位 0）
        if (ent[0] & CS_GET_TASK_ALLOW_ENTITLEMENT) return 1;
    }
    return 0;
}

// ---------------------------------------------------------------------------
// JIT 门禁执行链（v0.2.53，Prisma PLJITGate / ame169 同口径移植）
// ---------------------------------------------------------------------------

// 深链拉起（主线程 openURL + 3s 回执等待；Prisma Task185 口径：无人接管时
// 返回 NO，调用方即时降级提示而非盲等 120s）。
static BOOL quartz_open_url_wait(NSURL *url) {
    __block BOOL handled = NO;
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    dispatch_async(dispatch_get_main_queue(), ^{
        [[UIApplication sharedApplication] openURL:url options:@{} completionHandler:^(BOOL ok) {
            handled = ok;
            dispatch_semaphore_signal(sem);
        }];
    });
    dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(3 * NSEC_PER_SEC)));
    return handled;
}

// 后台任务断言（stikjit:// 深链必然切后台；无断言 iOS 立即挂起本进程，等待环
// 被冻结 —— Prisma Task172 装机实锤）。
// 注意：UIBackgroundTaskInvalid 在现代 SDK 是 extern const（非编译期常量），
// 不能作静态初始化器（Xcode 16.4 实锤 "initializer element is not a
// compile-time constant"）—— 静态零初始化 + 布尔有效位，运行时才写入真值。
static UIBackgroundTaskIdentifier gQuartzJitBgTask;
static BOOL gQuartzJitBgValid = NO;
static void quartz_jit_bg_task_begin(void) {
    dispatch_sync(dispatch_get_main_queue(), ^{
        gQuartzJitBgTask = [[UIApplication sharedApplication]
            beginBackgroundTaskWithName:@"quartz-jit-wait" expirationHandler:^{}];
        gQuartzJitBgValid = YES;
    });
}
static void quartz_jit_bg_task_end(void) {
    dispatch_sync(dispatch_get_main_queue(), ^{
        if (gQuartzJitBgValid) {
            [[UIApplication sharedApplication] endBackgroundTask:gQuartzJitBgTask];
            gQuartzJitBgValid = NO;
        }
    });
}

// JIT 等待环（Prisma ame169 有界版同口径）：200ms 轮询，10s 心跳日志；两次迭代
// 间隔 >2s 视为挂起间隙（深链切后台进程被冻结），起点前推 —— 挂起多久都不消耗
// 等待预算（Prisma Task179 病历：墙钟走满 120s 即超时闪退的根修）。
static BOOL quartz_jit_wait_bounded(double timeout_seconds) {
    NSDate *start = [NSDate date];
    NSDate *lastIter = [NSDate date];
    int cs0 = 0;
    csops(getpid(), CS_OPS_STATUS, &cs0, sizeof(cs0));
    NSLog(@"[QuartzJIT] wait begin: csdbg=%d troll=%d",
          (cs0 & QUARTZ_CS_DEBUGGED) != 0, quartz_is_trollstore_real());
    for (;;) {
        if (quartz_jit_enabled()) {
            NSLog(@"[QuartzJIT] condition satisfied after %.1fs", -[start timeIntervalSinceNow]);
            return YES;
        }
        NSTimeInterval gap = -[lastIter timeIntervalSinceNow];
        if (gap > 2.0) {
            NSLog(@"[QuartzJIT] suspension gap of %.0fs excluded from timeout budget", gap);
            start = [start dateByAddingTimeInterval:gap];
        }
        lastIter = [NSDate date];
        double waited = -[start timeIntervalSinceNow];
        if (waited >= timeout_seconds) {
            NSLog(@"[QuartzJIT] wait TIMED OUT after %.0fs", waited);
            return NO;
        }
        if (fmod(waited, 10.0) < 0.2) {
            NSLog(@"[QuartzJIT] still waiting after %.0fs", waited);
        }
        usleep(1000 * 200);
    }
}

static void quartz_write_json_out(NSDictionary *info, char *out_buf, int out_len) {
    NSData *json = [NSJSONSerialization dataWithJSONObject:info options:0 error:nil];
    NSString *text = [[NSString alloc] initWithData:json encoding:NSUTF8StringEncoding];
    if (out_buf && out_len > 0) {
        strlcpy(out_buf, text.UTF8String, (size_t)out_len);
    }
}

/// JIT 门禁总入口（Rust 壳层 launch 前调用）：已开启 → 立即就绪；未开启时按
/// auto 口径分发开启工具深链（Prisma Task134）：TrollStore → apple-magnifier://
///（TrollStore 代开）；iOS >= 17.4 → stikjit://（带 pid，外部工具按 pid 附加
/// 进程）；16.7-17.3.1 → sidestore://sidejit-enable。随后后台断言 + 有界等待。
/// 返回 1 = 就绪；0 = 超时/失败。结果 JSON：ready/waited_ms/enabler/deep_link_ok。
int quartz_ios_ensure_jit_ready(int timeout_seconds, char *out_buf, int out_len) {
    @autoreleasepool {
        NSDate *t0 = [NSDate date];
        if (quartz_jit_enabled()) {
            quartz_write_json_out(@{ @"ready": @YES, @"waited_ms": @0,
                                     @"enabler": @"", @"deep_link_ok": @YES },
                                  out_buf, out_len);
            return 1;
        }
        NSString *bid = NSBundle.mainBundle.bundleIdentifier ?: @"com.quartz.launcher";
        NSURL *url = nil;
        NSString *enabler = @"";
        if (quartz_is_trollstore_real()) {
            enabler = @"apple-magnifier";
            url = [NSURL URLWithString:[NSString stringWithFormat:
                @"apple-magnifier://enable-jit?bundle-id=%@", bid]];
        } else if (@available(iOS 17.4, *)) {
            enabler = @"stikjit";
            url = [NSURL URLWithString:[NSString stringWithFormat:
                @"stikjit://enable-jit?bundle-id=%@&pid=%d", bid, getpid()]];
        } else {
            enabler = @"sidestore";
            url = [NSURL URLWithString:[NSString stringWithFormat:
                @"sidestore://sidejit-enable?pid=%d", getpid()]];
        }
        BOOL linkOk = url ? quartz_open_url_wait(url) : NO;
        NSLog(@"[QuartzJIT] enabler=%@ deep link -> %d", enabler, linkOk);
        quartz_jit_bg_task_begin();
        BOOL ready = quartz_jit_wait_bounded((double)timeout_seconds);
        quartz_jit_bg_task_end();
        quartz_write_json_out(@{ @"ready": @(ready),
                                 @"waited_ms": @((int)(-[t0 timeIntervalSinceNow] * 1000.0)),
                                 @"enabler": enabler,
                                 @"deep_link_ok": @(linkOk) },
                              out_buf, out_len);
        return ready ? 1 : 0;
    }
}

// ---------------------------------------------------------------------------
// 内存解除（v0.2.53，Prisma ame141 / ame173 / ame355 同口径移植）
// ---------------------------------------------------------------------------

int quartz_ios_physical_memory_mb(void) {
    return (int)(NSProcessInfo.processInfo.physicalMemory >> 20);
}

/// Jetsam 安全堆顶（-Xmx 钳制基准）：
/// 权威路径 = os_proc_available_memory + phys_footprint（= jetsam 上限的稳定
/// 口径，与调用时机无关 —— Prisma ame355 根修）- 1200MB 原生预留（JVM 非堆 +
/// 渲染器表面，ame173）；权威路径不加下限（3GB 设备宁可小堆 GC，超顶即 jetsam
/// 击杀）。回退路径 = 物理内存 60%（下限 1024MB）。
int quartz_ios_safe_heap_ceiling_mb(void) {
    static int cached = -1;
    if (cached > 0) return cached;
    int ceiling = 0;
    size_t avail = os_proc_available_memory();
    if (avail > 0) {
        int availMB = (int)(avail >> 20);
        task_vm_info_data_t vmInfo;
        mach_msg_type_number_t cnt = TASK_VM_INFO_COUNT;
        int64_t footMB = -1;
        if (task_info(mach_task_self(), TASK_VM_INFO, (task_info_t)&vmInfo, &cnt) == KERN_SUCCESS) {
            footMB = (int64_t)(vmInfo.phys_footprint >> 20);
        }
        if (footMB >= 0) {
            int limitMB = availMB + (int)footMB;
            ceiling = limitMB - 1200;
            NSLog(@"[QuartzMem] safe heap ceiling: jetsam limit=%dMB (avail=%dMB + footprint=%lldMB) -> %dMB",
                  limitMB, availMB, footMB, ceiling);
        } else {
            ceiling = availMB - 1200;
            NSLog(@"[QuartzMem] safe heap ceiling: available=%dMB -> %dMB (task_info unavailable)",
                  availMB, ceiling);
        }
    }
    if (ceiling <= 0) {
        ceiling = (int)(quartz_ios_physical_memory_mb() * 0.6);
        if (ceiling < 1024) ceiling = 1024;
        NSLog(@"[QuartzMem] safe heap ceiling fallback: 60%% of physical = %dMB", ceiling);
    }
    cached = ceiling;
    return ceiling;
}

/// Jetsam 任务限额自抬（memorystatus_control，MB 口径）。返回 0 = 成功；
/// 非 0 = 内核拒绝（无 com.apple.private.memorystatus 权限）。
int quartz_ios_raise_jetsam_limit(int limit_mb) {
    int rc = memorystatus_control(MEMORYSTATUS_CMD_SET_JETSAM_HIGH_WATER_MARK,
                                  getpid(), (uint32_t)limit_mb, NULL, 0);
    NSLog(@"[QuartzMem] jetsam limit -> %dMB rc=%d (memorystatus entitlement required)",
          limit_mb, rc);
    return rc;
}

/// 连续 VA 预检（Prisma JavaLauncher validateVirtualMemorySpace 同款直译）：
/// mmap PROT_READ|PROT_WRITE MAP_PRIVATE|MAP_ANONYMOUS 试探 mb MB 连续预留，
/// 成功即 munmap 返回 1。M 系设备 VA 总额有限（extended-virtual-addressing
/// 未授权约 27GB），8GB 滑条下 JVM 预留失败会「永远停在主页」—— 启动前把
/// -Xmx 压到实际可预留档位（512MB 步进，Rust 侧 ios_bridge.rs 消费）。
int quartz_ios_validate_va_space(int mb) {
    if (mb <= 0) return 0;
    size_t len = (size_t)mb * 1024ULL * 1024ULL;
    void *p = mmap(NULL, len, PROT_READ | PROT_WRITE,
                   MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
    if (p == MAP_FAILED) return 0;
    munmap(p, len);
    return 1;
}


uint32_t quartz_ios_resolve_heap(uint32_t requested) {
    int physical=quartz_ios_physical_memory_mb();
    int available=(int)(os_proc_available_memory() >> 20);
    int ceiling=quartz_ios_safe_heap_ceiling_mb();
    int heap=quartzHeap(requested,physical,available,ceiling,
        quartz_entitlement_bool(@"com.apple.private.memorystatus"),
        quartz_entitlement_bool(@"com.apple.developer.kernel.increased-memory-limit"),
        quartz_ios_validate_va_space,quartz_ios_raise_jetsam_limit);
    NSLog(@"[QuartzMem] requested=%u physical=%d available=%d ceiling=%d heap=%d VA1024=%d",
          requested,physical,available,ceiling,heap,quartz_ios_validate_va_space(1024));
    return heap;
}
// ---------------------------------------------------------------------------
// 环境探测（C ABI）
// ---------------------------------------------------------------------------

int quartz_ios_probe_environment(char *out_buf, int out_len) {
    @autoreleasepool {
        const char *jre_root = getenv("QUARTZ_JRE_ROOT");
        BOOL jre_ready = NO;
        NSString *jreRootStr = @"";
        if (jre_root && strlen(jre_root) > 0) {
            jreRootStr = [NSString stringWithUTF8String:jre_root];
            // dylib 候选路径（与 quartz-core runtime.rs ios_jli_paths/ios_jvm_paths
            // 逐位对齐）：JDK9+ lib/libjli.dylib，JDK8 老布局 lib/jli/；
            // libjvm 统一 lib/server/（平铺 lib/ 兑底接受）。
            NSString *jli = [jreRootStr stringByAppendingPathComponent:@"lib/libjli.dylib"];
            NSString *jli8 = [jreRootStr stringByAppendingPathComponent:@"lib/jli/libjli.dylib"];
            NSString *jvm = [jreRootStr stringByAppendingPathComponent:@"lib/server/libjvm.dylib"];
            NSString *jvmFlat = [jreRootStr stringByAppendingPathComponent:@"lib/libjvm.dylib"];
            BOOL jliOk = access(jli.fileSystemRepresentation, R_OK) == 0
                || access(jli8.fileSystemRepresentation, R_OK) == 0;
            BOOL jvmOk = access(jvm.fileSystemRepresentation, R_OK) == 0
                || access(jvmFlat.fileSystemRepresentation, R_OK) == 0;
            if (jliOk && jvmOk) {
                jre_ready = YES;
            }
        }
        NSDictionary *info = @{
            @"jit_state": @(quartz_detect_jit_state()),
            @"jre_ready": @(jre_ready),
            @"jre_root": jreRootStr,
            @"jvm_used": @(quartzJvmUsed()),
            @"device_model": [UIDevice currentDevice].model ?: @"",
            @"os_version": [UIDevice currentDevice].systemVersion ?: @"",
            // v0.2.53：JIT 真就绪态 + 权限/内存面（Prisma getEntitlementValue
            // 口径 —— 按签名如实读取，杜绝普通侧载包预写标记假「已启用」）
            @"jit_enabled": @(quartz_jit_enabled()),
            @"is_trollstore": @(quartz_is_trollstore_real()),
            @"has_memorystatus_ent": @(quartz_entitlement_bool(@"com.apple.private.memorystatus")),
            @"has_increased_mem_ent": @(quartz_entitlement_bool(@"com.apple.developer.kernel.increased-memory-limit")),
            // v0.2.55：Pre-Init 权限快照补全（Prisma printEntitlementAvailability
            // 口径 —— 装机日志可判「权限根本没签上」）
            @"has_no_sandbox_ent": @(quartz_entitlement_bool(@"com.apple.private.security.no-sandbox")),
            @"has_dynamic_codesigning_ent": @(quartz_entitlement_bool(@"dynamic-codesigning")),
            @"has_extended_va_ent": @(quartz_entitlement_bool(@"com.apple.developer.kernel.extended-virtual-addressing")),
            @"phys_mem_mb": @(quartz_ios_physical_memory_mb()),
            @"safe_heap_ceiling_mb": @(quartz_ios_safe_heap_ceiling_mb()),
        };
        NSData *json = [NSJSONSerialization dataWithJSONObject:info options:0 error:nil];
        NSString *text = [[NSString alloc] initWithData:json encoding:NSUTF8StringEncoding];
        if (out_buf && out_len > 0) {
            strlcpy(out_buf, text.UTF8String, (size_t)out_len);
        }
        return 0;
    }
}

int quartz_ios_last_error(char *out_buf, int out_len) {
    if (out_buf && out_len > 0) {
        strlcpy(out_buf, gQuartzLastError, (size_t)out_len);
    }
    return 0;
}

// ---------------------------------------------------------------------------
// v0.2.59 权威路径导出（Rust 侧 paths::ios_documents_dir /
// runtime::bundle_jres_root 经 extern "C" 消费 —— libapp.a 同链接单元）
// ---------------------------------------------------------------------------

/// iOS 权威 Documents 目录（NSSearchPathForDirectoriesInDomains 直解，
/// 替代 HOME 拼接 —— v0.2.59 路径自愈锚点）。
int quartz_ios_documents_dir_c(char *out_buf, int out_len) {
    @autoreleasepool {
        NSArray *docs = NSSearchPathForDirectoriesInDomains(NSDocumentDirectory, NSUserDomainMask, YES);
        if (docs.count == 0) return -1;
        strlcpy(out_buf, [docs[0] fileSystemRepresentation], (size_t)out_len);
        return 0;
    }
}

/// 应用包 resourcePath（内置 JRE 装载根：<bundle>/jres/jre<主版本>）。
int quartz_ios_bundle_path_c(char *out_buf, int out_len) {
    @autoreleasepool {
        NSString *res = [[NSBundle mainBundle] resourcePath];
        if (!res) return -1;
        strlcpy(out_buf, res.fileSystemRepresentation, (size_t)out_len);
        return 0;
    }
}

// ---------------------------------------------------------------------------
// 崩溃捕获 + 启动阶段日志（P0：Java 闪退取证 —— 用户拿不到 log 的解法）
// ---------------------------------------------------------------------------

// 崩溃目录在 install 时（主线程，ObjC 可用）算好缓存进静态缓冲 —— 信号路径
// 只做 open/write/close，不碰 ObjC/堆。UEH 路径（ObjC 异常）仍可走完整格式化。
static char g_quartz_crash_dir[256] = "";
static char g_quartz_crash_stage[128] = "startup";

// ObjC 异常路径（NSSetUncaughtExceptionHandler 回调，非信号上下文）：
// 异常原因 + Mach-O 回溯写入 crash 目录。
static void quartz_crash_write_log(NSString *reason) {
    if (!g_quartz_crash_dir[0]) return;
    NSDateFormatter *fmt = [[NSDateFormatter alloc] init];
    fmt.dateFormat = @"yyyyMMdd-HHmmss";
    NSString *path = [NSString stringWithFormat:@"%s/objc-crash-%@.log",
        g_quartz_crash_dir, [fmt stringFromDate:[NSDate date]]];
    NSMutableString *body = [NSMutableString stringWithFormat:
        @"Quartz iOS crash: %@\nstage: %s\ntime: %@\n", reason,
        g_quartz_crash_stage, [fmt stringFromDate:[NSDate date]]];
    void *frames[128];
    int n = backtrace(frames, 128);
    char **syms = backtrace_symbols(frames, n);
    [body appendString:@"\nbacktrace:\n"];
    for (int i = 0; i < n; i++) [body appendFormat:@"  #%d %s\n", i, syms ? syms[i] : "?"];
    free(syms);
    int fd = open(path.fileSystemRepresentation, O_WRONLY | O_CREAT | O_APPEND, 0644);
    if (fd >= 0) {
        NSData *d = [body dataUsingEncoding:NSUTF8StringEncoding];
        write(fd, d.bytes, d.length);
        close(fd);
        NSLog(@"[QuartzIosBridge] crash log: %@", path);
    }
}

// 旧 UEH handler（NSGetUncaughtExceptionHandler 取回 —— NSSetUncaught-
// ExceptionHandler 本身无返回值，取不回旧链，须显式 getter）。
static NSUncaughtExceptionHandler *g_quartz_prev_ueh = NULL;

static void quartz_crash_uncaught_handler(NSException *exception) {
    quartz_crash_write_log([NSString stringWithFormat:@"NSException: %@\n%@",
        exception.name, exception.reason ?: @"(no reason)"]);
    if (g_quartz_prev_ueh) g_quartz_prev_ueh(exception);
}

// 安装（幂等，dispatch_once）：在 JVM 装载链路前调用。
static void quartz_crash_hooks_install(void) {
    static dispatch_once_t once;
    dispatch_once(&once, ^{
        NSString *docs = NSSearchPathForDirectoriesInDomains(
            NSDocumentDirectory, NSUserDomainMask, YES).firstObject;
        NSString *dir = [docs stringByAppendingPathComponent:@"quartz-game/crash"];
        [[NSFileManager defaultManager] createDirectoryAtPath:dir
                                  withIntermediateDirectories:YES
                                                   attributes:nil
                                                        error:nil];
        strlcpy(g_quartz_crash_dir, dir.fileSystemRepresentation, sizeof(g_quartz_crash_dir));
        g_quartz_prev_ueh = NSGetUncaughtExceptionHandler();
        NSSetUncaughtExceptionHandler(quartz_crash_uncaught_handler);
        // HotSpot owns POSIX signal handling. Keep the Objective-C exception logger only.
        NSLog(@"[QuartzIosBridge] crash hooks installed (dir: %@)", dir);
    });
}

// 阶段标记：写入当前阶段（崩溃时进 crash log）+ 追加到启动日志 fd。
static void quartz_stage_mark(int lfd, const char *stage) {
    snprintf(g_quartz_crash_stage, sizeof(g_quartz_crash_stage), "%s", stage);
    if (lfd >= 0) {
        char line[256];
        time_t now = time(NULL);
        struct tm tmv;
        localtime_r(&now, &tmv);
        int n = snprintf(line, sizeof(line),
            "[quartz-stage %02d:%02d:%02d] %s\n", tmv.tm_hour, tmv.tm_min, tmv.tm_sec, stage);
        if (n > 0) {
            size_t length = MIN((size_t)n, sizeof(line)-1);
            line[length-1] = '\n';
            write(lfd, line, length);
        }
    }
    NSLog(@"[QuartzIosBridge] stage: %s", stage);
}

// ---------------------------------------------------------------------------
// JLI_Launch 装载
// ---------------------------------------------------------------------------

// argv 构建：java + jvm_args + (-cp classpath) + main_class + game_args
static const char *quartzStringAt(const void *list,size_t index) {
    NSArray *array=(__bridge NSArray *)list;
    id value=array[index];
    return [value isKindOfClass:NSString.class] ? [value UTF8String] : NULL;
}
static QuartzStrings quartzStrings(NSArray *list) {
    return (QuartzStrings){(__bridge const void *)list,list.count};
}
static int quartz_launch_with_jli(NSString *jreRoot, NSDictionary *plan) {
    NSArray *jvmArgs = plan[@"jvm_args"] ?: @[];
    NSArray *classpath = plan[@"classpath"] ?: @[];
    NSString *mainClass = plan[@"main_class"] ?: @"";
    NSArray *gameArgs = plan[@"game_args"] ?: @[];
    NSString *workingDir = plan[@"working_dir"] ?: NSHomeDirectory();

    NSFileManager *files = NSFileManager.defaultManager;
    BOOL readableJLI = [files isReadableFileAtPath:[jreRoot stringByAppendingPathComponent:@"lib/libjli.dylib"]]
        || [files isReadableFileAtPath:[jreRoot stringByAppendingPathComponent:@"lib/jli/libjli.dylib"]];
    BOOL readableJVM = [files isReadableFileAtPath:[jreRoot stringByAppendingPathComponent:@"lib/server/libjvm.dylib"]]
        || [files isReadableFileAtPath:[jreRoot stringByAppendingPathComponent:@"lib/libjvm.dylib"]];
    NSUInteger missing = 0, cpFlags = 0;
    for (id item in classpath) {
        if (![item isKindOfClass:NSString.class] || ![files isReadableFileAtPath:item]) missing++;
    }
    for (id arg in jvmArgs) {
        if (![arg isKindOfClass:NSString.class]) continue;
        NSString *key = [[arg componentsSeparatedByString:@"="] firstObject];
        if ([@[@"-cp", @"-classpath", @"--class-path"] containsObject:key]) cpFlags++;
    }
    quartz_probe_event([NSString stringWithFormat:
        @"PLAN jli_readable=%d jvm_readable=%d main_present=%d cp_entries=%lu unreadable=%lu cp_flags_in=%lu",
        readableJLI, readableJVM, mainClass.length > 0, (unsigned long)classpath.count,
        (unsigned long)missing, (unsigned long)cpFlags]);

    if (mainClass.length == 0) {
        quartz_set_last_error(@"plan.main_class 为空");
        return -100;
    }

    // P0 取证链路：崩溃钩子（进程级一次性）先装，各阶段进度同步进启动日志。
    quartz_crash_hooks_install();

    // --- 环境变量（JVM 启动前必须就位）---
    setenv("JAVA_HOME", jreRoot.UTF8String, 1);
    NSString *jreLib = [jreRoot stringByAppendingPathComponent:@"lib"];
    NSString *jreLibJli = [jreLib stringByAppendingPathComponent:@"jli"];
    NSString *jreLibServer = [jreLib stringByAppendingPathComponent:@"server"];
    NSString *jreBin = [jreRoot stringByAppendingPathComponent:@"bin"];
    // LD_LIBRARY_PATH 先行：libjvm 依赖 libjava/libverify/libzip 族
    // （Android v0.2.45 依赖先行教训同款），dyld 自行解析；iOS pack 的
    // libjvm 在 lib/server/，JDK8 libjli 在 lib/jli/ —— 三级全部入库。
    setenv("LD_LIBRARY_PATH", [NSString stringWithFormat:@"%@:%@:%@:%@:%@",
        jreLib, jreLibJli, jreLibServer, jreBin, jreLib].UTF8String, 1);
    setenv("PATH", [NSString stringWithFormat:@"%@:/usr/bin:/bin:%@", jreBin, NSHomeDirectory()].UTF8String, 1);
    setenv("HACK_IGNORE_START_ON_FIRST_THREAD", "1", 1);
    // JVM 不吃 CWD 参数（jvmops 已把 -XX:ErrorFile 等写成绝对路径）；
    // chdir 到游戏目录供相对路径资源访问。
    int cwdResult = chdir(workingDir.fileSystemRepresentation);
    quartz_probe_event(cwdResult == 0 ? @"CWD OK" : @"CWD FAIL");
    setenv("QUARTZ_GAME_CWD", workingDir.UTF8String, 1);

    // stdout/stderr → 启动日志文件（Rust 侧已建且 UI 可读的 logs/launch-*.log）。
    // JVM/游戏全部输出（含 hs_err 落盘前的 panic 打印）进同一文件，app 崩溃后
    // 重进可读 —— 同进程无崩溃隔离（fork 禁止）时的取证通道。
    NSString *logFile = plan[@"log_file"];
    int lfd = -1;
    if (logFile.length > 0) {
        lfd = open(logFile.fileSystemRepresentation, O_WRONLY | O_CREAT | O_APPEND, 0644);
        if (lfd >= 0) {
            // 阶段日志（dup2 前后都写）：fd 保留不 close —— dup2 副本已接管
            // stdout/stderr，原 fd 供后续 quartz_stage_mark 继续追加（进程
            // 生命周期内多一个日志 fd，无副作用）。
            quartz_stage_mark(lfd, "env: JAVA_HOME/LD_LIBRARY_PATH/PATH set");
            dup2(lfd, STDOUT_FILENO);
            dup2(lfd, STDERR_FILENO);
            NSLog(@"[QuartzIosBridge] stdout/stderr -> %@", logFile);
        }
    }

    // --- dlopen libjli.dylib（候选路径：JDK9+ lib/，JDK8 lib/jli/）---
    NSString *jliPath = nil;
    for (NSString *cand in @[ [jreLib stringByAppendingPathComponent:@"libjli.dylib"],
                             [jreLib stringByAppendingPathComponent:@"jli/libjli.dylib"] ]) {
        if (access(cand.fileSystemRepresentation, R_OK) == 0) { jliPath = cand; break; }
    }
    if (jliPath == nil) {
        quartz_stage_mark(lfd, "FAIL: no libjli.dylib found");
        quartz_set_last_error([NSString stringWithFormat:@"无可用 JRE 运行时：%@/lib[/jli]/libjli.dylib 均不存在（QUARTZ_JRE_ROOT=%@）", jreRoot, jreRoot]);
        return -3;
    }
    if (!gQuartzJliHandle) {
        quartz_stage_mark(lfd, [[NSString stringWithFormat:@"dlopen: %@", jliPath] UTF8String]);
        quartz_probe_event(@"JLI LOAD_BEGIN");
        gQuartzJliHandle = dlopen(jliPath.fileSystemRepresentation, RTLD_GLOBAL | RTLD_NOW);
        if (!gQuartzJliHandle) {
            const char *dl = dlerror();
            NSString *reason = dl ? [NSString stringWithUTF8String:dl] : @"(no dlerror)";
            BOOL invalid = [reason containsString:@"code signature invalid"];
            quartz_probe_event(invalid ? @"JLI LOAD_FAIL signature_invalid" : @"JLI LOAD_FAIL");
            quartz_stage_mark(lfd, [[NSString stringWithFormat:@"FAIL: dlopen libjli: %@",reason] UTF8String]);
            quartz_set_last_error([NSString stringWithFormat:@"dlopen libjli 失败：%@",reason]);
            return -4;
        }
    }
    quartz_probe_event(@"JLI LOAD_OK");
    quartz_stage_mark(lfd, "dlsym: JLI_Launch");
    JLI_Launch_t jli = (JLI_Launch_t)dlsym(gQuartzJliHandle, "JLI_Launch");
    quartz_probe_event(jli ? @"JLI SYMBOL_OK" : @"JLI SYMBOL_FAIL");
    if (!jli) {
        quartz_set_last_error(@"JLI_Launch 符号缺失（libjli 版本不匹配或裁剪版）");
        dlclose(gQuartzJliHandle);
        gQuartzJliHandle = NULL;
        return -2;
    }

    quartz_stage_mark(lfd, "jlihook: install _main trampoline");
    // v0.2.64：装载 _main trampoline hook dylib 并注入 JLI_Launch 指针（在首遍
    // jli() 调用前 —— apple_main 在 jli() 内部 spawn，随即 dlsym(RTLD_DEFAULT,
    // "main") 按加载序扫全图，本 hook 的导出 _main 是主二进制 trie 缺符号时的
    // 确定性命中点，机制详见 jlihook/QuartzJliHook.c 头注）。缺失/装载失败不
    // 阻断 —— 主二进制若已导出 _main（未来链接器修复 exported_symbols_list）
    // 则无需 hook。
    if (!gQuartzJliHookHandle) {
        NSString *hookPath = [[NSBundle mainBundle] pathForResource:@"libquartzjlihook" ofType:@"dylib"];
        if (hookPath.length > 0) {
            gQuartzJliHookHandle = dlopen(hookPath.fileSystemRepresentation, RTLD_GLOBAL | RTLD_NOW);
            if (gQuartzJliHookHandle) {
                void (*hookSet)(void *) = (void (*)(void *))dlsym(gQuartzJliHookHandle, "quartz_jlihook_set");
                if (hookSet) hookSet((void *)jli);
                quartz_probe_event(hookSet ? @"JLI HOOK_READY" : @"JLI HOOK_SYMBOL_MISSING");
                NSLog(@"[QuartzIosBridge] jlihook loaded: %@ (set=%d)", hookPath, hookSet != NULL);
            } else {
                const char *dl = dlerror();
                NSLog(@"[QuartzIosBridge] jlihook dlopen 失败（继续主二进制导出兜底）: %@",
                      dl ? [NSString stringWithUTF8String:dl] : @"(no dlerror)");
            }
        } else {
            NSLog(@"[QuartzIosBridge] jlihook dylib 不在包内（旧包/重签丢失？继续主二进制导出兜底）");
        }
    }

    QuartzArgs args={0};
    if(!quartzBuildArgs(&args,quartzStrings(jvmArgs),quartzStrings(classpath),
        mainClass.UTF8String,quartzStrings(gameArgs),quartzStringAt)) {
        quartz_set_last_error(@"JLI 参数无效或内存不足");
        return -100;
    }
    int argc=args.count;
    if(quartzNeedsSession() && quartzLaunchStatus()!=QReady) {
        quartzFreeArgs(&args);
        quartz_set_last_error(@"Java 启动前调试连接已断开");
        quartz_probe_event(@"Q7H stopped before JLI");
        return -1;
    }
    NSLog(@"[QuartzIosBridge] JLI_Launch argc=%d main=%@", argc, mainClass);
    quartz_stage_mark(lfd,"JLI_Launch entry");
    quartz_probe_event([NSString stringWithFormat:@"JLI BEGIN argc=%d", argc]);
    int rc=quartzJvmStart(jli,&args);
    quartz_probe_event([NSString stringWithFormat:@"JLI RETURN rc=%d", rc]);
    quartzFreeArgs(&args);
    if (rc != 0) {
        quartz_set_last_error([NSString stringWithFormat:@"JLI_Launch 返回 %d", rc]);
    }
    return (int)rc;
}

// ---------------------------------------------------------------------------
// v0.2.63 Java 版启动闪退根修：libjli（macOS/iOS 移植版 java_md_macosx.m）
// 的 apple_main 线程经 dlsym(RTLD_DEFAULT, "main") 找宿主入口并以 java 参数
// 重入（exit(main_fptr(args->argc, args->argv))），找不到即
// "error locating main entrypoint" exit(1) —— iOS app 二进制默认 main 不参与
// dlsym 解析即 launch-1796489375.log 闪退根因。
// 启动器全流（出厂 libjli 二进制验证 + openjdk/mobile java_md_macosx.m 对读）：
//   首遍 JLI_Launch（本文件 UI 线程）→ CreateExecutionEnvironment →
//   MacOSXStartup spawn apple_main → ParkEventLoop 永久驻留（CFRunLoop*
//   导入在位，成功路径 jli() 不返回）→ apple_main 重入宿主 main（带 java
//   命令行）→ 二遍 JLI_Launch（MacOSXStartup 见 started 标志直接返回）→
//   LoadJavaVM → JVMInit → JavaMain 跑主类。重入的 main 是唯一跑 JavaMain
//   的路径 —— 这就是 Prisma/Amethyst 谱系 main() 顶部
//   `if (pJLI_Launch) return pJLI_Launch(...)` 契约的由来。
// 本文件导出重入查询/入口；main.mm 最顶端判定（必须先于一切初始化 ——
//   重入时 argv 是 java 命令行，任何 UIKit/Rust 装配都不得执行，
//   Prisma main.m:1117 硬约束同款）。
// ---------------------------------------------------------------------------

/// main.mm 最顶端调用：JLI_Launch 已发起（C 入口已发布）→ 本次 main 是
/// apple_main 重入，返回 1 并转交 quartz_jvm_reentry_main；正常 app 启动返回 0。
/// 指针只在 launch 串行路径写一次、重入线程只读 —— 无锁安全。
int quartz_jvm_reentry_active(void) {
    return quartzJvmUsed();
}

/// apple_main 重入的二次 JLI_Launch 入口。argc/argv 为 MacOSXStartup 原样
/// 回传的 java 命令行（首遍参数可能被 CheckJvmType 剥离 -client/-server，
/// 我们不传此类参数 → 原样）。固定参数与首遍完全一致。
/// 成功路径本函数不返回（JVM 终结即进程 exit）；前置失败返回非零。
int quartz_jvm_reentry_main(int argc, char *argv[]) {
    if (!quartzJvmUsed()) {
        quartz_set_last_error(@"quartz_jvm_reentry_main：启动器指针未就绪");
        return -6;
    }
    NSLog(@"[QuartzIosBridge] apple_main re-entry: JLI_Launch argc=%d", argc);
    quartz_probe_event(@"JLI APP_MAIN_REENTRY");
    int rc=quartzJvmReenter(argc,(const char **)argv);
    if (rc != 0) {
        quartz_set_last_error([NSString stringWithFormat:@"JLI_Launch(re-entry) 返回 %d", rc]);
    }
    return (int)rc;
}

// 壳层锚点（apps/shell-tauri/src-tauri/src/ios_bridge.rs）：libapp.a 同链接
// 单元普通 C 符号直连。调用它不是空转冗余 —— rustc staticlib 不捆绑零引用
// rlib 成员（v0.2.52 首跑 CI 实锤 Undefined symbols），锚点内的函数地址
// 重定位是 pojav* / 输入注入全表落地 final binary 的唯一确定性引用链
//（MC patched natives 运行时 dlopen 绑定面同样依赖本锚点）。
#ifndef QUARTZ_NATIVE_JVM
extern void quartz_shell_ios_bridge_anchor(void);
#endif

int quartz_ios_launch_game(const char *plan_json, const char *jre_root) {
    @autoreleasepool {
        quartz_probe_event(@"LAUNCH REQUEST");
#ifndef QUARTZ_NATIVE_JVM
        quartz_shell_ios_bridge_anchor(); // 桥符号需求链收口（幂等空转，见上注）
#endif
        if (quartzJvmUsed()) {
            quartz_set_last_error(@"进程内 JVM 已创建过（同进程二次 JLI_Launch 必崩）——请重启 app");
            return -5;
        }
        if (!plan_json || strlen(plan_json) == 0) {
            quartz_set_last_error(@"plan_json 为空");
            return -100;
        }
        if (!jre_root || strlen(jre_root) == 0) {
            quartz_set_last_error(@"jre_root 为空（QUARTZ_JRE_ROOT 未配置或 JRE pack 未下载）");
            return -101;
        }
        NSData *data = [NSData dataWithBytes:plan_json length:strlen(plan_json)];
        NSError *err = nil;
        id obj = [NSJSONSerialization JSONObjectWithData:data options:0 error:&err];
        if (err || ![obj isKindOfClass:[NSDictionary class]]) {
            quartz_set_last_error([NSString stringWithFormat:@"plan_json 解析失败：%@", err.localizedDescription ?: @"非对象"]);
            return -100;
        }
        int rc = quartz_launch_with_jli([NSString stringWithUTF8String:jre_root], obj);
        quartz_probe_event([NSString stringWithFormat:@"LAUNCH RETURN rc=%d", rc]);
        return rc;
    }
}

// ===========================================================================
// M-i2 渲染链（v0.2.52+）：GameSurfaceView + EGL 垫片 + UIKit 输入链
//
// 架构（docs/IOS-ADAPTATION-PLAN.md §4 / §5 M-i2）：
//   本文件只做呈现层与输入采集；EGL/渲染器装载在 Rust 侧
//   （crates/quartz-bridge/src/ios_bridge.rs）：
//   - 渲染器 dylib（MobileGL-MoltenVK / zink / gl4es）由 Rust dlopen（候选表
//     + LOAD_DIAG 逐候选诊断，照抄 v0.2.50 game_bridge.rs 模式），ObjC 经
//     quartz_ios_renderer_load 转发触发，不自行 dlopen；
//   - CAMetalLayer 指针经 C ABI 注册给 Rust（AtomicPtr），EGLSurface 由
//     渲染器 EGL 实现挂该层（EGL on IOSurface，Prisma egl_bridge.m 同模式）；
//   - MC 26.2 GLFW 通路先行（计划口径）；26.3+ SDL3 通路保持显式门控不实现
//     （shell launch_game 的 iOS SDL 拦截分支维持原状，M-i2 只做 GLFW）。
//
// ObjC ↔ Rust 符号方向（契约二选一已定）：**ObjC 调 Rust 导出符号**。
//   Rust 侧 ios_bridge.rs #[no_mangle] 导出 C ABI；本 crate 与 quartz-bridge
//   rlib 同链入 libapp.a（shell Cargo.toml iOS target 依赖），普通 C 符号
//   静态解析 —— 无 dlopen/dlsym、无双份状态（Android 双副本分裂脑教训的
//   相反方向：iOS 上桥与壳层物理同体）。Rust 不回调 ObjC，呈现循环由本文件
//   CADisplayLink 驱动，Rust 只被 MC 渲染线程驱动。
// ===========================================================================

#import <QuartzCore/QuartzCore.h>
#import <Metal/Metal.h>

// ---------------------------------------------------------------------------
// Rust 侧导出符号（crates/quartz-bridge/src/ios_bridge.rs，#[no_mangle]）。
// 签名与 Android bridge.rs 控制面/输入注入完全一致（计划 §5 M-i2 第 3 条
// 硬要求）；set_surface 族为 iOS 专属（ANativeWindow_fromSurface 的对位物）。
// ---------------------------------------------------------------------------
#ifndef QUARTZ_NATIVE_JVM
extern int quartz_bridge_ios_set_surface(void *layer, void *iosurface, int width, int height);
extern void quartz_bridge_ios_clear_surface(void);
extern int quartz_bridge_ios_surface_ready(void);
extern int quartz_bridge_ios_load_renderer(const char *base_dir, const char *pack_id);
extern int quartz_bridge_ios_load_diag(char *out_buf, int out_len);
extern void quartz_bridge_send_cursor_pos(float x, float y);
extern void quartz_bridge_send_mouse_button(int button, int action, int mods);
extern void quartz_bridge_send_screen_size(int w, int h);

// GLFW 输入动作码（Rust ios_bridge.rs 真值，桥内测试钉死；UIKit 主指映射左键）
static const int kQuartzGlfwPress = 1;
static const int kQuartzGlfwRelease = 0;
static const int kQuartzGlfwMouseButtonLeft = 0;
#endif

// 主指 identity（UITouch 指针值，仅比较不持有；见 QuartzGameSurfaceView
// touches 注释）。先于类定义声明：touches* 在 @implementation 内引用。
static void *gQuartzPrimaryTouchId = NULL;
// 前向声明：static 变量先于 @interface 引用该类型（create/dispose 持引用）
@class QuartzGameSurfaceView;
// 当前 GameSurfaceView（create/dispose 串行路径访问；呈现循环主线程）
static QuartzGameSurfaceView *gQuartzSurfaceView = nil;
static BOOL q6TouchProbe;

static void quartzRecordPointer(UIView *view, UITouch *touch, BOOL transition) {
    CGSize bounds=view.bounds.size;
    if(bounds.width<=0 || bounds.height<=0) return;
    CGPoint point=[touch locationInView:view];
    quartzPointer(point.x,point.y,bounds.width,bounds.height,transition);
}

// ---------------------------------------------------------------------------
// GameSurfaceView：CALayer 承载 CAMetalLayer 的全屏视图
//（Prisma GameSurfaceView 同构：CALayer + IOSurface / CAMetalLayer，§2.3）
// ---------------------------------------------------------------------------

@interface QuartzGameSurfaceView : UIView
@property (nonatomic, strong) CADisplayLink *displayLink;
- (void)quartzStartDisplayLink;
- (void)quartzStopDisplayLink;
- (void)quartzOnFrameTick:(CADisplayLink *)link;
- (CGPoint)quartzPixelPointForTouch:(UITouch *)touch;
- (void)quartzAppWillResignActive:(NSNotification *)note;
- (void)quartzAppDidBecomeActive:(NSNotification *)note;
@end

@implementation QuartzGameSurfaceView
- (BOOL)canBecomeFirstResponder { return q6TouchProbe && self==gQuartzSurfaceView; }
- (void)quartzFocusChanged:(NSNotification *)note {
    if(self==gQuartzSurfaceView && q6TouchProbe)
        quartzFocus([note.name isEqual:UIApplicationDidBecomeActiveNotification]);
}
- (void)quartzScrollPan:(UIPanGestureRecognizer *)pan {
    if(pan.state!=UIGestureRecognizerStateChanged) return;
    CGPoint p=[pan translationInView:self];
    [pan setTranslation:CGPointZero inView:self];
    quartzScroll(p.x,p.y);
}
- (BOOL)quartzKeys:(NSSet<UIPress *> *)presses down:(BOOL)down {
    if(!q6TouchProbe || self!=gQuartzSurfaceView) return NO;
    BOOL handled=NO;
    if(@available(iOS 13.4,*)) {
        for(UIPress *press in presses) {
            UIKey *key=press.key;
            if(!key) continue;
            UIKeyModifierFlags m=key.modifierFlags;
            int mods=((m&UIKeyModifierShift)?1:0)|((m&UIKeyModifierControl)?2:0)|
                ((m&UIKeyModifierAlternate)?4:0)|((m&UIKeyModifierCommand)?8:0);
            uint32_t scalar=0;
            [key.characters getBytes:&scalar maxLength:sizeof scalar usedLength:NULL
                encoding:NSUTF32LittleEndianStringEncoding options:0
                range:NSMakeRange(0,key.characters.length) remainingRange:NULL];
            quartzKey((int)key.keyCode,down,mods,scalar);
            handled=YES;
        }
    }
    return handled;
}
- (void)pressesBegan:(NSSet<UIPress *> *)presses withEvent:(UIPressesEvent *)event {
    if(![self quartzKeys:presses down:YES]) [super pressesBegan:presses withEvent:event];
}
- (void)pressesEnded:(NSSet<UIPress *> *)presses withEvent:(UIPressesEvent *)event {
    if(![self quartzKeys:presses down:NO]) [super pressesEnded:presses withEvent:event];
}
- (void)pressesCancelled:(NSSet<UIPress *> *)presses withEvent:(UIPressesEvent *)event {
    if(![self quartzKeys:presses down:NO]) [super pressesCancelled:presses withEvent:event];
}


// 层类指定 CAMetalLayer（UIView layerClass 约定，替代手动换层）
+ (Class)layerClass {
    return [CAMetalLayer class];
}

- (instancetype)initWithFrame:(CGRect)frame {
    self = [super initWithFrame:frame];
    if (self) {
        self.opaque = YES;
        self.backgroundColor = [UIColor blackColor];
        self.multipleTouchEnabled = YES;
        self.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;

        CAMetalLayer *ml = (CAMetalLayer *)self.layer;
        // device 由 Metal 系统默认注入；模拟器/异常时为 nil —— 渲染器 dylib
        //（MoltenVK/zink）自建实例不受影响，仅默认层无 device。
        ml.device = MTLCreateSystemDefaultDevice();
        ml.pixelFormat = MTLPixelFormatBGRA8Unorm;
        ml.framebufferOnly = YES;
        // 注：CAOpenGLLayer 的 asynchronous 属性在 CAMetalLayer 上不存在
        //（首跑 CI 实锤 364:12 编译错）；CAMetalLayer 的 drawable 呈现本就
        // 由 Core Animation 合成器异步消费，无需开关（计划 §2.3 呈现层
        // 异步提交的语义由 framebufferOnly + drawableSize 显式设置达成）。
        // drawableSize 由 quartz_ios_surface_create/resize 按（像素）显式设置，
        // 此处随 frame 的点尺寸 × scale 先垫一个保守值。
        CGFloat scale = [UIScreen mainScreen].scale ?: 1.0;
        ml.drawableSize = CGSizeMake(frame.size.width * scale, frame.size.height * scale);

        // 前后台 pause/resume（呈现循环随 app 生命周期，§2.7 后台稳定口径）
        [[NSNotificationCenter defaultCenter] addObserver:self
                                                 selector:@selector(quartzAppWillResignActive:)
                                                     name:UIApplicationWillResignActiveNotification
                                                   object:nil];
        [[NSNotificationCenter defaultCenter] addObserver:self
                                                 selector:@selector(quartzAppDidBecomeActive:)
                                                     name:UIApplicationDidBecomeActiveNotification
                                                   object:nil];
        [self quartzStartDisplayLink];
    }
    return self;
}

- (void)quartzStartDisplayLink {
    if (self.displayLink) return;
    CADisplayLink *link = [CADisplayLink displayLinkWithTarget:self selector:@selector(quartzOnFrameTick:)];
    // 帧率维持设备默认（preferredFramesPerSecond 缺省 = maximumPreferred；
    // 帧率解锁三层为 M-i3 —— Java 选项 / eglSwapInterval(0) /
    // glfwSwapInterval 拦截，此处不干预）。
    [link addToRunLoop:[NSRunLoop mainRunLoop] forMode:NSRunLoopCommonModes];
    self.displayLink = link;
}

- (void)quartzStopDisplayLink {
    [self.displayLink invalidate];
    self.displayLink = nil;
}

// 呈现循环挂点：CADisplayLink 每帧 → quartz_ios_surface_present（.h 声明、
// 本文件尾部实现）。MC 渲染线程自驱 pojavSwapBuffers（Rust 侧
// eglSwapBuffers），present 本体不触发任何 GL/Metal 呈现调用 —— 预留
// FSR 1.0 Metal 拦截层与帧率解锁挂点（M-i3）；当前职责 = 维持 Metal
// 呈现层活性与前后台节拍（pause/resume 见下方通知回调）。
- (void)quartzOnFrameTick:(CADisplayLink *)link {
    if (link.paused) return;
    quartz_ios_surface_present();
}

- (void)quartzAppWillResignActive:(NSNotification *)note {
    (void)note;
    self.displayLink.paused = YES;
}

- (void)quartzAppDidBecomeActive:(NSNotification *)note {
    (void)note;
    self.displayLink.paused = NO;
}

- (void)dealloc {
    [[NSNotificationCenter defaultCenter] removeObserver:self];
    [_displayLink invalidate];
    _displayLink = nil;
}

// ---------------------------------------------------------------------------
// 触摸 → 桥 C ABI（像素语义一次到位）
//
// 坐标换算（计划 §2.3 Prisma 错位坑）：
//   locationInView 返回 **点**（UIKit 原点左上、y 向下）；桥 GLFW 语义消费
//   **像素**（Android 桥同口径：view 像素坐标直传）—— scale = window.screen.scale
//   乘算后直传。GLFW 光标坐标系同为左上原点，无需 y 翻转。
// 多点触控：首个按下的指为主指（identity = UITouch 指针值，仅作比较不持有
// 对象），主指驱动光标移动 + 左键按下/抬起；其余指忽略（虚拟控件/双指右键
// 由 GameControls 布局复用接入，本版不实现 —— 计划 M-i2 第 3 条输入范围）。
// ---------------------------------------------------------------------------

- (CGPoint)quartzPixelPointForTouch:(UITouch *)touch {
    CGPoint loc = [touch locationInView:self]; // 点坐标（左上原点）
    CGFloat scale = 1.0;
    if (self.window && self.window.screen) {
        scale = self.window.screen.scale ?: 1.0;
    } else {
        scale = [UIScreen mainScreen].scale ?: 1.0;
    }
    return CGPointMake(loc.x * scale, loc.y * scale); // 像素（左上原点，无需翻转）
}

- (void)touchesBegan:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    if (q6TouchProbe && self == gQuartzSurfaceView) {
        if (!gQuartzPrimaryTouchId && touches.count) {
            gQuartzPrimaryTouchId=(__bridge void *)touches.anyObject;
            quartzRecordPointer(self,touches.anyObject,YES);
        }
        return;
    }
#ifndef QUARTZ_NATIVE_JVM
    (void)event;
    for (UITouch *t in touches) {
        if (gQuartzPrimaryTouchId == NULL) {
            gQuartzPrimaryTouchId = (__bridge void *)t; // identity（不持有）
            CGPoint p = [self quartzPixelPointForTouch:t];
            quartz_bridge_send_cursor_pos((float)p.x, (float)p.y);
            quartz_bridge_send_mouse_button(kQuartzGlfwMouseButtonLeft, kQuartzGlfwPress, 0);
        }
    }
#endif
}

- (void)touchesMoved:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    if (q6TouchProbe && self == gQuartzSurfaceView) {
        for(UITouch *t in touches)
            if((__bridge void *)t==gQuartzPrimaryTouchId) quartzRecordPointer(self,t,NO);
        return;
    }
#ifndef QUARTZ_NATIVE_JVM
    (void)event;
    for (UITouch *t in touches) {
        if ((__bridge void *)t == gQuartzPrimaryTouchId) {
            CGPoint p = [self quartzPixelPointForTouch:t];
            quartz_bridge_send_cursor_pos((float)p.x, (float)p.y);
        }
    }
#endif
}

- (void)touchesEnded:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    if (q6TouchProbe && self == gQuartzSurfaceView) {
        for (UITouch *t in touches) {
            if ((__bridge void *)t==gQuartzPrimaryTouchId) {
                gQuartzPrimaryTouchId=NULL;
                quartzRecordPointer(self,t,YES);
            }
        }
        return;
    }
#ifndef QUARTZ_NATIVE_JVM
    (void)event;
    for (UITouch *t in touches) {
        if ((__bridge void *)t == gQuartzPrimaryTouchId) {
            quartz_bridge_send_mouse_button(kQuartzGlfwMouseButtonLeft, kQuartzGlfwRelease, 0);
            gQuartzPrimaryTouchId = NULL;
        }
    }
#endif
}

- (void)touchesCancelled:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    // 取消与结束同语义（来电/手势系统抢占）：抬起 + 清主指，防按下悬挂
    [self touchesEnded:touches withEvent:event];
}

@end


#define QWindowLog(...) quartz_probe_event([NSString stringWithFormat:__VA_ARGS__])
static BOOL usableWindow(UIWindow *w) {
    return w && !w.hidden && w.alpha>0 && w.rootViewController &&
        !CGRectIsEmpty(w.bounds) && (!w.windowScene ||
        w.windowScene.activationState==UISceneActivationStateForegroundActive);
}

static UIWindow *quartzGameWindow(void) {
    UIApplication *app=UIApplication.sharedApplication;
    UIWindow *fallback=nil;
    for(UIScene *scene in app.connectedScenes){
        if(![scene isKindOfClass:UIWindowScene.class]) continue;
        for(UIWindow *w in ((UIWindowScene *)scene).windows){
            if(!usableWindow(w)) continue;
            if(w.isKeyWindow){QWindowLog(@"WINDOW scene key");return w;}
            if(w.windowLevel==UIWindowLevelNormal) fallback=w;
        }
    }
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    if(usableWindow(app.keyWindow)){QWindowLog(@"WINDOW legacy key");return app.keyWindow;}
    id<UIApplicationDelegate> delegate=app.delegate;
    if([delegate respondsToSelector:@selector(window)] && usableWindow(delegate.window)){
        QWindowLog(@"WINDOW delegate");return delegate.window;
    }
    for(UIWindow *w in app.windows.reverseObjectEnumerator){
        if(usableWindow(w) && w.windowLevel==UIWindowLevelNormal){
            if(!fallback) fallback=w;
            break;
        }
    }
    QWindowLog(@"WINDOW scenes=%lu windows=%lu fallback=%d",(unsigned long)app.connectedScenes.count,
        (unsigned long)app.windows.count,fallback!=nil);
#pragma clang diagnostic pop
    return fallback;
}


static UIView *quartz_key_root_view(void) {
    return quartzGameWindow().rootViewController.view;
}

// The diagnostic may only acquire an idle game surface on the main thread.
int quartz_native_surface_ready(void) { return quartzSurfaceReady(); }
CAMetalLayer *quartz_probe_game_begin(void) {
    if (![NSThread isMainThread] || gQuartzSurfaceView || !quartzJvmUsed()) return nil;
    UIView *host = quartz_key_root_view();
    if (!host.window || CGRectIsEmpty(host.bounds)) return nil;
    CGFloat scale = MIN(host.window.screen.scale, 1280.0/MAX(host.bounds.size.width,host.bounds.size.height));
    int w = MAX(1,(int)(host.bounds.size.width*scale));
    int h = MAX(1,(int)(host.bounds.size.height*scale));
    q6TouchProbe=YES;
    if (!quartz_ios_surface_create(w,h)) { q6TouchProbe=NO; return nil; }
    gQuartzSurfaceView.userInteractionEnabled = YES;
    return (CAMetalLayer *)gQuartzSurfaceView.layer;
}

// Clipboard access is only requested by an explicit GLFW caller.
void quartzWindowTitle(const uint16_t *text,int length) {
    NSString *title=[[NSString alloc] initWithCharacters:text length:length];
    dispatch_async(dispatch_get_main_queue(),^{ gQuartzSurfaceView.accessibilityLabel=title; });
}
int quartzPaste(const char *input,char **output) {
    @autoreleasepool {
        __block int ok=0;
        void (^work)(void)=^{
            if(!gQuartzSurfaceView) return;
            if(input) {
                NSString *value=[NSString stringWithUTF8String:input];
                if(!value) return;
                UIPasteboard.generalPasteboard.string=value;
                ok=1;
            } else if(output) {
                const char *value=UIPasteboard.generalPasteboard.string.UTF8String;
                if(value) *output=strdup(value);
                ok=(*output!=NULL);
            }
        };
        if(NSThread.isMainThread) work();
        else dispatch_sync(dispatch_get_main_queue(),work);
        return ok;
    }
}

void quartz_probe_result(int result) {
    UIWindow *window=gQuartzSurfaceView.window ?: quartzGameWindow();
    if(window){
        UILabel *label=[[UILabel alloc] initWithFrame:CGRectMake(0,0,300,64)];
        label.center=CGPointMake(CGRectGetMidX(window.bounds),CGRectGetMidY(window.bounds));
        label.backgroundColor=[UIColor colorWithWhite:0 alpha:0.85];
        label.textColor=UIColor.whiteColor;
        label.textAlignment=NSTextAlignmentCenter;
        label.numberOfLines=2;
        NSString *phase=result==-25 ? @"游戏入口验证失败" : result==-21 ? @"Java 类加载失败" :
            result==-22 ? @"OpenGL 初始化失败" :
            result==-23 ? @"窗口或绘制循环失败" : @"绘制未完成";
        label.text=result==150 ? @"150 帧完成 · 游戏参数解析通过\n测试进程即将退出" :
            [NSString stringWithFormat:@"%@ (%d)\n请导出测试日志",phase,result];
        [window addSubview:label];
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW,3*NSEC_PER_SEC),dispatch_get_main_queue(),^{[label removeFromSuperview];});
    }
}

void quartz_probe_game_end(CAMetalLayer *layer) {
    if (layer && gQuartzSurfaceView.layer == layer) quartz_ios_surface_dispose();
}

int quartz_ios_surface_create(int width, int height) {
    @autoreleasepool {
#ifndef QUARTZ_NATIVE_JVM
        quartz_shell_ios_bridge_anchor(); // 桥符号需求链收口（幂等空转）
#endif
        if (![NSThread isMainThread]) {
            __block int rc = 0;
            dispatch_sync(dispatch_get_main_queue(), ^{
                rc = quartz_ios_surface_create(width, height);
            });
            return rc;
        }
        if (gQuartzSurfaceView) {
            quartz_ios_surface_dispose(); // 重入：先注销旧 surface
        }
        UIView *host = quartz_key_root_view();
        if (!host) {
            quartz_set_last_error(@"quartz_ios_surface_create：无可用 key window（app 未活跃？）");
            return 0;
        }
        // width/height = 像素（桥语义）；视图 frame 用点（UIKit 布局语义）
        CGFloat scale = host.window.screen.scale ?: [UIScreen mainScreen].scale ?: 1.0;
        CGRect frame = CGRectMake(0, 0, width / scale, height / scale);
        QuartzGameSurfaceView *v = [[QuartzGameSurfaceView alloc] initWithFrame:frame];
        v.frame = host.bounds; // 全屏铺开（autoresizing 已设，随宿主自适应）
        [host addSubview:v];
        [host bringSubviewToFront:v]; // 盖过 WebView（游戏运行期 UI 切游戏页）

        CAMetalLayer *ml = (CAMetalLayer *)v.layer;
        ml.drawableSize = CGSizeMake(width, height); // 像素 1:1（原生 retina 渲染）
        gQuartzSurfaceView = v;
#ifdef QUARTZ_NATIVE_JVM
        q6TouchProbe=YES;
        v.userInteractionEnabled=YES;
#endif
        quartzSurfaceActive(1);
        if(q6TouchProbe) {
            UIPanGestureRecognizer *pan=[[UIPanGestureRecognizer alloc] initWithTarget:v action:@selector(quartzScrollPan:)];
            pan.minimumNumberOfTouches=2;
            pan.maximumNumberOfTouches=2;
            pan.cancelsTouchesInView=NO;
            pan.delaysTouchesEnded=NO;
            [v addGestureRecognizer:pan];
            for(NSString *name in @[UIApplicationDidBecomeActiveNotification,UIApplicationWillResignActiveNotification])
                [NSNotificationCenter.defaultCenter addObserver:v selector:@selector(quartzFocusChanged:) name:name object:nil];
            [v becomeFirstResponder];
            quartz_probe_event([NSString stringWithFormat:@"Q7H native surface=%dx%d",width,height]);
            return 1;
        }

#ifndef QUARTZ_NATIVE_JVM
        // 层注册给 Rust 显示桥（IOSurface 常规 EGL-on-CAMetalLayer 路径为
        // NULL —— MobileGL 系 IOSurface 直连模式预留，见 ios_bridge.rs 注释）
        int rc = quartz_bridge_ios_set_surface((__bridge void *)ml, NULL, width, height);
        quartz_probe_event([NSString stringWithFormat:@"SURFACE register=%d layer=%@ drawable=%.0fx%.0f scale=%.2f",
            rc, NSStringFromClass(ml.class), ml.drawableSize.width, ml.drawableSize.height, ml.contentsScale]);
        if (rc != 1) {
            quartz_set_last_error(@"quartz_ios_surface_create：层注册失败（Rust 桥拒绝）");
            [v removeFromSuperview];
            [v quartzStopDisplayLink];
            gQuartzSurfaceView = nil;
            quartzSurfaceActive(0);
            return 0;
        }
        quartz_bridge_send_screen_size(width, height);
        NSLog(@"[QuartzIosBridge] surface created %@x%@ px (scale %.1f)",
              @(width), @(height), scale);
#endif
        return 1;
    }
}

void quartz_ios_surface_dispose(void) {
    @autoreleasepool {
        if (![NSThread isMainThread]) {
            dispatch_sync(dispatch_get_main_queue(), ^{
                quartz_ios_surface_dispose();
            });
            return;
        }
        if (!gQuartzSurfaceView) return;
        if(q6TouchProbe) quartz_probe_event([NSString stringWithFormat:@"Q7H input overflow=%d",quartzOverflow()]);
        quartzSurfaceActive(0);
#ifndef QUARTZ_NATIVE_JVM
        if(!q6TouchProbe) quartz_bridge_ios_clear_surface();
#endif
        q6TouchProbe=NO;
        [gQuartzSurfaceView removeFromSuperview];
        [gQuartzSurfaceView quartzStopDisplayLink];
        gQuartzSurfaceView = nil;
        gQuartzPrimaryTouchId = NULL;
        NSLog(@"[QuartzIosBridge] surface disposed");
    }
}

int quartz_ios_surface_resize(int width, int height) {
    @autoreleasepool {
        if (![NSThread isMainThread]) {
            __block int rc = 0;
            dispatch_sync(dispatch_get_main_queue(), ^{
                rc = quartz_ios_surface_resize(width, height);
            });
            return rc;
        }
        if (!gQuartzSurfaceView) {
            quartz_set_last_error(@"quartz_ios_surface_resize：surface 未创建");
            return 0;
        }
        CGFloat scale = gQuartzSurfaceView.window.screen.scale ?: [UIScreen mainScreen].scale ?: 1.0;
        gQuartzSurfaceView.frame = CGRectMake(0, 0, width / scale, height / scale);
        CAMetalLayer *ml = (CAMetalLayer *)gQuartzSurfaceView.layer;
        ml.drawableSize = CGSizeMake(width, height);
        if(q6TouchProbe) return 1;
#ifdef QUARTZ_NATIVE_JVM
        return quartzSurfaceReady();
#else
        // 同层尺寸更新（指针不变）重新注册：Rust 标 NEW_WINDOW，渲染线程下帧
        // 换绑 EGLSurface（安全换绑在渲染线程 EGL 锁内，同 Android surfaceChanged）
        int rc = quartz_bridge_ios_set_surface((__bridge void *)ml, NULL, width, height);
        quartz_bridge_send_screen_size(width, height);
        NSLog(@"[QuartzIosBridge] surface resized %@x%@ px (rc=%d)", @(width), @(height), rc);
        return rc;
#endif
    }
}

void quartz_ios_surface_present(void) {
    // 呈现循环挂点（CADisplayLink → 本函数）：MC 渲染线程自驱 swap，本函数
    // 不触发 GL/Metal 呈现调用（见 QuartzGameSurfaceView quartzOnFrameTick
    // 注释；FSR/帧率解锁拦截为 M-i3）。surface 缺席时静默返回。
}

int quartz_ios_surface_ready(void) {
#ifdef QUARTZ_NATIVE_JVM
    return quartzSurfaceReady();
#else
    return quartz_bridge_ios_surface_ready();
#endif
}

int quartz_ios_renderer_load(const char *base_dir, const char *pack_id) {
#ifdef QUARTZ_NATIVE_JVM
    quartz_set_last_error(@"External renderer packs are unavailable in the bundled ANGLE configuration");
    return -1;
#else
    @autoreleasepool {
        int rc = quartz_bridge_ios_load_renderer(base_dir, pack_id);
        NSLog(@"[QuartzIosBridge] renderer load %@ rc=%d",
              pack_id ? [NSString stringWithUTF8String:pack_id] : @"(nil)", rc);
        if (rc != 1) {
            // 失败诊断 = Rust LOAD_DIAG 逐候选串（缺失/拒载/符号缺失可区分，
            // v0.2.50 同款语义），写入 M-i1 last_error 通道回传 UI。
            char diag[2048] = {0};
            quartz_bridge_ios_load_diag(diag, (int)sizeof(diag));
            NSString *d = strlen(diag) > 0 ? [NSString stringWithUTF8String:diag] : @"";
            quartz_set_last_error([NSString stringWithFormat:@"渲染器 dylib 装载失败：%@", d]);
        }
        return rc;
    }
#endif
}

// Q5 diagnostic uses the same iOS plan entry as the game. UI stays on main.

static UIAlertController *q5Progress;
static UIViewController *q5Presenter(void) {
    UIViewController *vc=quartzGameWindow().rootViewController;
    while (vc.presentedViewController) vc=vc.presentedViewController;
    return vc;
}


static void q5Prompt(int attempt);
// Downloading is independent of JIT. Connect only after the installer releases its lock.
extern void quartz_install_vanilla(void (*notify)(int,int,const char *));
static UIAlertController *installDialog;
static void quartzInstallStatus(int status,int percent,const char *message) {
    @autoreleasepool {
        NSString *text=[NSString stringWithUTF8String:message] ?: @"";
        dispatch_async(dispatch_get_main_queue(),^{
            if(!installDialog) return;
            if(status==0) {
                installDialog.message=[NSString stringWithFormat:@"%@ · %d%%\n请保持应用在前台",text,percent];
                if(percent%10==0 || percent>=90 || [text hasPrefix:@"剩余"]) quartz_probe_event([NSString stringWithFormat:@"Q7H INSTALL %@ %d%%",text,percent]);
                return;
            }
            quartz_probe_event([NSString stringWithFormat:@"Q7H INSTALL result=%d",status]);
            if(status<0) {
                NSString *summary=[[text componentsSeparatedByString:@"https://"] firstObject];
                quartz_probe_event([NSString stringWithFormat:@"Q7H INSTALL failure=%.180s",summary.UTF8String]);
            }
            installDialog.title=status>0 ? @"1.20.1 下载完成" : @"下载未完成";
            installDialog.message=status>0 ? @"返回后可连接调试工具并验证游戏入口。" : text;
            [installDialog addAction:[UIAlertAction actionWithTitle:@"返回测试" style:UIAlertActionStyleDefault handler:^(UIAlertAction *action){
                installDialog=nil;
                dispatch_after(dispatch_time(DISPATCH_TIME_NOW,500*NSEC_PER_MSEC),dispatch_get_main_queue(),^{q5Prompt(0);});
            }]];
        });
    }
}
static void quartzInstallGame(void) {
    if(installDialog) return;
    installDialog=[UIAlertController alertControllerWithTitle:@"Quartz · 安装原版 1.20.1"
        message:@"正在获取版本清单…" preferredStyle:UIAlertControllerStyleAlert];
    [q5Presenter() presentViewController:installDialog animated:YES completion:^{
        quartz_install_vanilla(quartzInstallStatus);
    }];
}

extern NSString *quartzMissingLibrary(NSString *mc);
extern NSArray<NSString *> *quartzInspectGame(NSString *mc);
static void q5Run(NSString *root) {
    NSString *docs=NSSearchPathForDirectoriesInDomains(NSDocumentDirectory,NSUserDomainMask,YES).firstObject;
    NSString *jar=[NSBundle.mainBundle pathForResource:@"QuartzProbe" ofType:@"jar"];
    NSString *jni=[NSBundle.mainBundle.privateFrameworksPath stringByAppendingPathComponent:@"libQuartzProbe.dylib"];
    NSString *log=[docs stringByAppendingPathComponent:@"quartz-q7h-jvm.log"];
    if (!jar || !docs || !root.length) { quartz_probe_event(@"Q5 invalid paths"); return; }
    quartz_probe_event([NSString stringWithFormat:@"Q5 JNI file=%d",
        [NSFileManager.defaultManager isReadableFileAtPath:jni]]);
    NSString *mc=[docs stringByAppendingPathComponent:@"quartz-game/.minecraft"];
    NSMutableArray<NSString *> *portable=[quartzInspectGame(mc) mutableCopy];
    for(NSString *module in @[@"lwjgl-openal",@"lwjgl-stb",@"lwjgl-tinyfd"]) {
        NSString *path=[NSBundle.mainBundle pathForResource:module ofType:@"jar"];
        if(!path) {
            quartz_probe_event([NSString stringWithFormat:@"Q7H missing module %@",module]);
            return;
        }
        [portable addObject:path];
    }
    NSMutableArray *options=[@[@"-Xms32m",@"-Xmx256m",@"-Djava.awt.headless=true",
        @"-Xlog:os+thread=info,gc+init=info,init=info:stderr",
        [@"-XX:ErrorFile=" stringByAppendingString:[docs stringByAppendingPathComponent:@"q7h-hs-err-%p.log"]],
        [@"-Djava.io.tmpdir=" stringByAppendingString:NSTemporaryDirectory()]] mutableCopy];
    NSString *core=[NSBundle.mainBundle pathForResource:@"lwjgl" ofType:@"jar"];
    NSString *check=[NSBundle.mainBundle pathForResource:@"GLCheck" ofType:@"jar"];
    NSString *native=[NSBundle.mainBundle.privateFrameworksPath stringByAppendingPathComponent:@"liblwjgl.dylib"];
    NSString *glfw=[NSBundle.mainBundle pathForResource:@"lwjgl-glfw" ofType:@"jar"];
    NSString *opengl=[NSBundle.mainBundle pathForResource:@"lwjgl-opengl" ofType:@"jar"];
    NSString *gles=[NSBundle.mainBundle.privateFrameworksPath stringByAppendingPathComponent:@"libGLESv2.framework/libGLESv2"];
    if(!core || !check || !glfw || !opengl){quartz_probe_event(@"Q7H jars missing");return;}
    [options addObjectsFromArray:@[@"-Djava.system.class.loader=net.kdt.pojavlaunch.PojavClassLoader",
        @"-Dorg.lwjgl.opengl.explicitInit=true", [@"-Dquartz.gl.path=" stringByAppendingString:gles],
        @"-Dorg.lwjgl.system.allocator=system", [@"-Dorg.lwjgl.libname=" stringByAppendingString:native],
        [@"-Dorg.lwjgl.librarypath=" stringByAppendingString:NSBundle.mainBundle.privateFrameworksPath]]];
    if (quartzNeedsSession()) {
        if (quartzLaunchStatus()!=QReady) {
            quartz_probe_event(@"Q7H connection changed before plan");
            dispatch_async(dispatch_get_main_queue(),^{q5Prompt(0);});
            return;
        }
        [options addObjectsFromArray:@[@"-XX:+UnlockExperimentalVMOptions",@"-XX:+MirrorMappedCodeCache",@"-Xlog:class+init=info:stderr"]];
        setenv("XNU_HAS_TXM","1",0);
        quartz_probe_event(@"Q7H mode=mirror");
    } else quartz_probe_event(@"Q7H mode=default");
    NSDictionary *plan=@{@"main_class":@"quartz.ios.runtime.QuartzProbe",@"classpath":@[jar],
        @"working_dir":docs,@"log_file":log,@"jvm_args":options,
        @"game_args":[@[[docs stringByAppendingPathComponent:@"quartz-probe.log"],jar,jni,@"ios",core,check,glfw,opengl,mc] arrayByAddingObjectsFromArray:portable]};
    NSData *json=[NSJSONSerialization dataWithJSONObject:plan options:0 error:nil];
    NSString *str=[[NSString alloc] initWithData:json encoding:NSUTF8StringEncoding];
    if(!str.length) { quartz_probe_event(@"Q5 JSON error"); return; }

    int rc=quartz_ios_launch_game(str.UTF8String,root.fileSystemRepresentation);
    quartz_probe_event([NSString stringWithFormat:@"Q5 launch returned=%d",rc]);
    char detail[2048]={0};
    if(rc) quartz_ios_last_error(detail,sizeof detail);
    NSString *note = rc==-1 ? @"调试连接已断开，请重新连接后再试。" : strstr(detail,"code signature invalid") ?
        @"iOS 拒绝了 libjli.dylib 的签名，JVM 未启动。请保留两份日志。" :
        [NSString stringWithFormat:@"JLI 返回 %d。请检查 quartz-probe.log 中的 JAVA_DONE。",rc];
    dispatch_async(dispatch_get_main_queue(),^{
        UIAlertController *result=[UIAlertController alertControllerWithTitle:rc?@"Java 测试失败":@"Java 调用已返回"
            message:note preferredStyle:UIAlertControllerStyleAlert];
        [result addAction:[UIAlertAction actionWithTitle:@"知道了" style:UIAlertActionStyleDefault handler:nil]];
        [q5Presenter() presentViewController:result animated:YES completion:nil];
    });
}

static void q5Begin(void);
// Contact StikDebug only on an explicit button tap. Its URL acknowledgment
// means that iOS opened the handler, not that the JVM debugger is attached.
static void quartzResumeAfterDebug(int remaining, BOOL leftApp) {
    BOOL foreground=UIApplication.sharedApplication.applicationState==UIApplicationStateActive;
    if((foreground && (leftApp || remaining<=54)) || !remaining) {
        quartz_probe_event([NSString stringWithFormat:@"Q7H resume pid=%d foreground=%d switched=%d",
            getpid(),foreground,leftApp]);
        if(foreground) q5Begin();
        else q5Prompt(0);
        return;
    }
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,500*NSEC_PER_MSEC),dispatch_get_main_queue(),^{
        quartzResumeAfterDebug(remaining-1,leftApp || !foreground);
    });
}

static void quartzRequestDebug(BOOL bundled) {
    NSString *bid=NSBundle.mainBundle.bundleIdentifier;
    NSData *script=nil;
    if(bundled) {
        NSString *path=[NSBundle.mainBundle pathForResource:@"Quartz-JRE17-Q7H" ofType:@"js"];
        if(path) script=[NSData dataWithContentsOfFile:path];
    }
    if(!bid.length || (bundled && !script.length)) {
        quartz_probe_event(@"Q7H request failed missing bundle id or script");
        q5Prompt(0);
        return;
    }
    NSURLComponents *link=[NSURLComponents componentsWithString:@"stikjit://enable-jit"];
    NSMutableArray *items=[@[
        [NSURLQueryItem queryItemWithName:@"bundle-id" value:bid],
        [NSURLQueryItem queryItemWithName:@"pid" value:[NSString stringWithFormat:@"%d",getpid()]]
    ] mutableCopy];
    if(bundled) [items addObject:[NSURLQueryItem queryItemWithName:@"script-data"
        value:[script base64EncodedStringWithOptions:0]]];
    link.queryItems=items;
    link.percentEncodedQuery=[link.percentEncodedQuery stringByReplacingOccurrencesOfString:@"+" withString:@"%2B"];
    NSURL *url=link.URL;
    quartz_probe_event([NSString stringWithFormat:@"Q7H request pid=%d script_bytes=%lu url_length=%lu",
        getpid(),(unsigned long)script.length,(unsigned long)url.absoluteString.length]);
    if(!url) { q5Prompt(0); return; }
    [UIApplication.sharedApplication openURL:url options:@{} completionHandler:^(BOOL ok){
        dispatch_async(dispatch_get_main_queue(),^{
            quartz_probe_event([NSString stringWithFormat:@"Q7H StikDebug opened=%d",ok]);
            if(ok) quartzResumeAfterDebug(60,NO);
            else q5Begin();
        });
    }];
}

static void quartzAddDebugAction(UIAlertController *alert, BOOL bundled) {
    NSString *title=bundled ? @"连接 StikDebug（内置脚本）" : @"连接 StikDebug（已分配脚本）";
    [alert addAction:[UIAlertAction actionWithTitle:title style:UIAlertActionStyleDefault handler:^(UIAlertAction *action){
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW,500*NSEC_PER_MSEC),dispatch_get_main_queue(),^{
            quartzRequestDebug(bundled);
        });
    }]];
}

static void quartz_q5_prepare_java(int retries) {
    NSString *root=[NSBundle.mainBundle.resourcePath stringByAppendingPathComponent:@"jres/jre17"];
    dispatch_async(dispatch_get_main_queue(),^{
        for (NSString *file in @[@"lib/libjli.dylib",@"lib/server/libjvm.dylib",@"lib/modules"]) {
            if (![NSFileManager.defaultManager isReadableFileAtPath:[root stringByAppendingPathComponent:file]]) {
                quartz_probe_event([@"Q5b missing " stringByAppendingString:file]);
                q5Progress.title=@"包内 Java 17 不完整";
                q5Progress.message=file;
                [q5Progress addAction:[UIAlertAction actionWithTitle:@"关闭" style:UIAlertActionStyleCancel handler:nil]];
                return;
            }
        }
        quartz_probe_event(@"Q5b runtime source=bundle jres/jre17");
        if (quartzNeedsSession() && UIApplication.sharedApplication.applicationState!=UIApplicationStateActive) {
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW,NSEC_PER_SEC),dispatch_get_main_queue(),^{
                quartz_q5_prepare_java(retries);
            });
            return;
        }
        QuartzGate state=quartzLaunchStatus();
        if(state!=QReady && retries>0 && quartzNeedsSession()) {
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW,NSEC_PER_SEC),dispatch_get_main_queue(),^{
                quartz_q5_prepare_java(retries-1);
            });
            return;
        }
        if(state!=QReady) {
            q5Progress.title=@"Java 尚未启动";
            q5Progress.message=state==QUnknown ? @"无法确认当前调试连接。请保留探针日志。" :
                state==QDisconnected ? @"已检测到 JIT，未检测到持续调试连接。先用内置脚本连接。若工具不接受内置脚本，请手动分配随附脚本后使用已分配脚本连接。" :
                @"请开启 JIT 后重新检测。";
            if(quartzNeedsSession()) {
                quartzAddDebugAction(q5Progress,YES);
                quartzAddDebugAction(q5Progress,NO);
            }
            [q5Progress addAction:[UIAlertAction actionWithTitle:@"重新检测" style:UIAlertActionStyleDefault handler:^(UIAlertAction *action){
                dispatch_after(dispatch_time(DISPATCH_TIME_NOW,500*NSEC_PER_MSEC),dispatch_get_main_queue(),^{q5Begin();});
            }]];
            [q5Progress addAction:[UIAlertAction actionWithTitle:@"关闭" style:UIAlertActionStyleCancel handler:nil]];
            return;
        }
        [q5Progress dismissViewControllerAnimated:NO completion:^{
            q5Progress=nil;
            dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0),^{
                @autoreleasepool { q5Run(root); }
            });
        }];
    });
}

static void q5Begin(void) {
    NSString *docs=NSSearchPathForDirectoriesInDomains(NSDocumentDirectory,NSUserDomainMask,YES).firstObject;
    [@"--- Q7H prepare ---\n" writeToFile:[docs stringByAppendingPathComponent:@"quartz-q7h-jvm.log"]
        atomically:YES encoding:NSUTF8StringEncoding error:nil];
    q5Progress=[UIAlertController alertControllerWithTitle:@"Quartz Q7H" message:@"正在检查 Java 17 和调试连接…"
        preferredStyle:UIAlertControllerStyleAlert];
    [q5Presenter() presentViewController:q5Progress animated:NO completion:^{quartz_q5_prepare_java(5);}];
}

static void q5Prompt(int attempt) {
    UIViewController *vc=q5Presenter();
    if(!vc.view.window || [vc isKindOfClass:UIAlertController.class]){
        if(attempt<20) dispatch_after(dispatch_time(DISPATCH_TIME_NOW,NSEC_PER_SEC),dispatch_get_main_queue(),^{q5Prompt(attempt+1);});
        else quartz_probe_event(@"Q5b UI unavailable");
        return;
    }
    NSString *instructions=quartzNeedsSession()
        ? @"请开启本地 VPN，选择连接 StikDebug。返回后自动检测并启动测试。若已有持续连接，可直接开始测试。"
        : @"请开启 JIT。快速点按两次，再按住拖动并松开。测试结束后应用将退出。";
    instructions=[instructions stringByAppendingString:@"\n绘制后验证游戏入口及参数，无需登录，完成后自动退出。"];
    NSString *docs=NSSearchPathForDirectoriesInDomains(NSDocumentDirectory,NSUserDomainMask,YES).firstObject;
    NSString *missing=quartzMissingLibrary([docs stringByAppendingPathComponent:@"quartz-game/.minecraft"]);
    if(missing) instructions=[NSString stringWithFormat:@"需要补全 %@。请先下载 / 校验 1.20.1，将使用网络并更新标准游戏目录。\n%@",missing,instructions];
    UIAlertController *ask=[UIAlertController alertControllerWithTitle:@"Quartz Q7H · Minecraft 1.20.1"
        message:instructions
        preferredStyle:UIAlertControllerStyleAlert];
    [ask addAction:[UIAlertAction actionWithTitle:@"跳过" style:UIAlertActionStyleCancel handler:nil]];
    [ask addAction:[UIAlertAction actionWithTitle:@"下载 / 校验 1.20.1" style:UIAlertActionStyleDefault handler:^(UIAlertAction *action){
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW,500*NSEC_PER_MSEC),dispatch_get_main_queue(),^{quartzInstallGame();});
    }]];
    if(quartzNeedsSession()) quartzAddDebugAction(ask,YES);
    [ask addAction:[UIAlertAction actionWithTitle:@"开始测试" style:UIAlertActionStyleDefault handler:^(UIAlertAction *action){
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW,500*NSEC_PER_MSEC),dispatch_get_main_queue(),^{q5Begin();});
    }]];
    [vc presentViewController:ask animated:YES completion:nil];
    quartz_probe_event(@"Q5 prompt");
}
void quartz_q5_start(void) {
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW,2*NSEC_PER_SEC),dispatch_get_main_queue(),^{q5Prompt(0);});
}
