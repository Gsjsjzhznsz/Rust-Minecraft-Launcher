#include <errno.h>
#import "QuartzLog.h"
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
#include "QuartzTarget.h"
#include "QuartzDisplay.h"
#include "QuartzRuntimeInventory.h"
#include "QuartzSettings.h"
#include "QuartzPacing.h"
#include "QuartzEvents.h"
#include "QuartzMemory.h"
#include <time.h>
#include <unistd.h>

#import <UIKit/UIKit.h>

#include "QuartzJVM.h"
#include "QuartzDyldBypass.h"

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
#include <malloc/malloc.h>
#include <stdatomic.h>
static atomic_int quartzPressurePending;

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

// The Java runtime uses the debugger mapping protocol in mirrored mode.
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
    quartz_probe_event([NSString stringWithFormat:@"Q15A gate pid=%d session_required=%d jit=%d attached=%d state=%d query_errno=%d breakpoint_handler=%d os=%@",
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
/// -Xmx 压到实际可预留档位（512MB 步进，QuartzMemory.h 消费）。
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

#include <stdatomic.h>
static atomic_int javaSignatureRejected;
static atomic_int javaBypassFailed;
void quartz_ios_java_download(unsigned major,unsigned phase) {
    const char *states[]={"start","busy","installed","failed"};
    if(phase>3) return;
    char message[96];
    snprintf(message,sizeof message,"Q15A JAVA_DOWNLOAD major=%u state=%s",major,states[phase]);
    quartzRenderLog(message);
}
static NSString *const runtimeKey=@"QuartzJavaDirectory";
static NSString *quartzSelectedJava(unsigned required,unsigned *major);
int quartz_ios_probe_environment(char *out_buf, int out_len, unsigned required) {
    @autoreleasepool {
        unsigned selectedMajor=0;
        NSString *jreRootStr=quartzSelectedJava(required,&selectedMajor);
        BOOL jre_ready=jreRootStr.length>0;
        NSDictionary *info = @{
            @"jit_state": @(quartz_detect_jit_state()),
            @"jre_ready": @(jre_ready),
            @"java_major": @(selectedMajor),
            @"jre_root": jreRootStr ?: @"",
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
    setenv("LD_LIBRARY_PATH", [NSString stringWithFormat:@"%@:%@:%@:%@",
        jreLib, jreLibJli, jreLibServer, jreBin].UTF8String, 1);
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

    // External Java runtimes live in Documents/java_runtimes and are signed
    // for a different identity.  Install Amethyst's dyld validation hooks
    // before dlopen(libjli) / JLI_Launch, while the JIT gate is still live.
    BOOL externalRuntime = jreRoot.length > 0 &&
        ![jreRoot hasPrefix:NSBundle.mainBundle.bundlePath];
    if (externalRuntime) {
        if (!quartz_jit_enabled()) {
            atomic_store(&javaBypassFailed, 1);
            quartz_set_last_error(@"外部 Java 需要 JIT/调试会话才能绕过 dyld 的库签名校验；请先开启 JIT");
            quartz_stage_mark(lfd, "FAIL: JIT required for dyld validation bypass");
            return -102;
        }
        int bypass = quartzDyldBypassInstall();
        quartz_probe_event([NSString stringWithFormat:@"Q11F dyld validation bypass=%d", bypass]);
        if (!bypass) {
            atomic_store(&javaBypassFailed, 1);
            quartz_set_last_error(@"无法启用 dyld 库签名绕过（需要 JIT 调试会话；系统不支持该绕过方式）");
            quartz_stage_mark(lfd, "FAIL: dyld validation bypass unavailable");
            return -102;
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
        setenv("INTERNAL_JLI_PATH",jliPath.fileSystemRepresentation,1);
        quartz_probe_event(@"JLI LOAD_BEGIN");
        gQuartzJliHandle = dlopen(jliPath.fileSystemRepresentation, RTLD_GLOBAL | RTLD_NOW);
        if (!gQuartzJliHandle) {
            const char *dl = dlerror();
            NSString *reason = dl ? [NSString stringWithUTF8String:dl] : @"(no dlerror)";
            BOOL invalid = [reason containsString:@"code signature"] || [reason containsString:@"Team ID"];
            atomic_store(&javaSignatureRejected,invalid);
            quartz_probe_event(invalid ? @"JLI LOAD_FAIL signature_invalid" : @"JLI LOAD_FAIL");
            quartz_stage_mark(lfd, [[NSString stringWithFormat:@"FAIL: dlopen libjli: %@",reason] UTF8String]);
            quartzProbeVmLibrary([jreLibServer stringByAppendingPathComponent:@"libjvm.dylib"].fileSystemRepresentation,quartzRenderLog);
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
        quartz_probe_event(@"Q15A stopped before JLI");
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

int quartz_ios_launch_game(const char *plan_json, const char *jre_root) {
    @autoreleasepool {
        quartz_probe_event(@"LAUNCH REQUEST");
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
#import <QuartzCore/QuartzCore.h>
#import <Metal/Metal.h>
#include "QuartzMetalCompiler.h"

// 主指 identity（UITouch 指针值，仅比较不持有；见 QuartzGameSurfaceView
// touches 注释）。先于类定义声明：touches* 在 @implementation 内引用。
static void *gQuartzPrimaryTouchId = NULL;
// 前向声明：static 变量先于 @interface 引用该类型（create/dispose 持引用）
@class QuartzGameSurfaceView;
// 当前 GameSurfaceView（create/dispose 串行路径访问；呈现循环主线程）
static QuartzGameSurfaceView *gQuartzSurfaceView = nil;

#include "QuartzContact.h"
#include "QuartzSDL.h"

// ---------------------------------------------------------------------------
// GameSurfaceView：CALayer 承载 CAMetalLayer 的全屏视图
//（Prisma GameSurfaceView 同构：CALayer + IOSurface / CAMetalLayer，§2.3）
// ---------------------------------------------------------------------------

#import "Amethyst/QuartzAdapter.h"
#import "Amethyst/CustomControlsViewController.h"
#import "Amethyst/customcontrols/CustomControlsUtils.h"
#import "Amethyst/customcontrols/ControlDrawer.h"
#import "Amethyst/customcontrols/ControlJoystick.h"

static int quartzPresentControls(QuartzGameSurfaceView *surface);

@interface QuartzGameSurfaceView : UIView <UITextFieldDelegate> {
    QCTap _tap;
    BOOL _trackpadContact;
    QuartzContact _contact;
}
@property(nonatomic,strong) CADisplayLink *gameLink;
@property(nonatomic,strong) dispatch_source_t frameWatch;
@property(nonatomic) CFTimeInterval sampleStart;
@property(nonatomic) unsigned ticks;
@property(nonatomic,strong) ControlLayout *ctrlView;
@property(nonatomic,strong) UITextField *typing;
@property(nonatomic) BOOL keyboardShown;
- (void)toggleMappedKeyboard;
@property(nonatomic,strong) UIPanGestureRecognizer *scrollGesture;
@property(nonatomic,strong) UIImageView *mousePointerView;
@property(nonatomic) BOOL captured,hideControls,virtualMouse,editingControls;
@property(nonatomic,weak) ControlButton *swiping;
- (void)showWorldKeys:(BOOL)show;
- (void)releaseControls;
- (void)loadCustomControls;
@end

void quartzCapture(int captured) {
    dispatch_async(dispatch_get_main_queue(), ^{
        [gQuartzSurfaceView showWorldKeys:captured!=0];
    });
}

@implementation QuartzGameSurfaceView
// Measure actual display callbacks independently of the JVM render thread.
- (void)sampleDisplay:(CADisplayLink *)link {
    if (!_sampleStart) { _sampleStart=link.timestamp; return; }
    _ticks++;
    double dt=link.timestamp-_sampleStart;
    if (dt<5) return;
    quartz_probe_event([NSString stringWithFormat:@"Q15A DISPLAY callbacks_hz=%.1f",_ticks/dt]);
    _sampleStart=link.timestamp;
    _ticks=0;
}
- (void)layoutSubviews {
    [super layoutSubviews];
    CGRect area=getSafeArea(self.bounds);
    if(!CGRectEqualToRect(area,self.ctrlView.frame)) self.ctrlView.frame=area;
    if(self.mousePointerView) {
        CGRect frame=self.mousePointerView.frame;
        frame.origin.x=qcPointerAxis(frame.origin.x,0,self.bounds.size.width);
        frame.origin.y=qcPointerAxis(frame.origin.y,0,self.bounds.size.height);
        if(!CGRectEqualToRect(frame,self.mousePointerView.frame)) self.mousePointerView.frame=frame;
    }
}
- (void)refreshControls {
    self.mousePointerView.hidden=self.editingControls || self.captured || !self.virtualMouse;
    for(ControlButton *key in self.ctrlView.subviews) {
        BOOL visible=self.captured?key.displayInGame:key.displayInMenu;
        if([key isKindOfClass:ControlSubButton.class])
            visible &= ((ControlSubButton *)key).parentDrawer.areButtonsVisible;
        key.hidden=!visible || (self.hideControls && key.canBeHidden);
    }
}
- (void)sendControl:(ControlButton *)button down:(BOOL)down {
    if(!button || button.selected==down) return;
    button.selected=down;
    if(button.savedBackgroundColor)
        button.backgroundColor=down?[self.tintColor colorWithAlphaComponent:.55]:button.savedBackgroundColor;
    for(NSNumber *entry in button.properties[@"keycodes"]) {
        int code=entry.intValue;
        if(code>0) {
            int scan=qcScan(code);
            if(scan) quartzKey(scan,down,0,0);
        } else if(code==SPECIALBTN_MOUSEPRI) quartzMouse(0,down);
        else if(code==SPECIALBTN_MOUSESEC) quartzMouse(1,down);
        else if(code==SPECIALBTN_MOUSEMID) quartzMouse(2,down);
    }
}
- (void)cancelSurfaceContact {
    _tap.eligible=0;
    gQuartzPrimaryTouchId=NULL;
    qcFinishContact(&_contact,self.bounds.size.width,self.bounds.size.height);
}
- (void)releaseControls {
    [self cancelSurfaceContact];
    for(ControlButton *key in self.ctrlView.subviews) {
        if([key isKindOfClass:ControlJoystick.class]) [(ControlJoystick *)key resetStick];
        else [self sendControl:key down:NO];
    }
    self.swiping=nil;
}
- (void)controlDown:(ControlButton *)key {
    _tap.eligible=0;
    if([key.properties[@"keycodes"] containsObject:@(SPECIALBTN_KEYBOARD)])
        [self toggleMappedKeyboard];
    if(!key.savedBackgroundColor) [self sendControl:key down:YES];
    if([key.properties[@"isSwipeable"] boolValue]) self.swiping=key;
}
- (void)controlCancel:(ControlButton *)key {
    if(!key.savedBackgroundColor) [self sendControl:key down:NO];
    if(self.swiping==key) self.swiping=nil;
}
- (void)controlSwipe:(UIPanGestureRecognizer *)pan {
    if(pan.state==UIGestureRecognizerStateEnded || pan.state==UIGestureRecognizerStateCancelled) {
        [self controlCancel:self.swiping];
        return;
    }
    CGPoint p=[pan locationInView:self.ctrlView];
    for(ControlButton *key in self.ctrlView.subviews) {
        if(key.hidden || ![key.properties[@"isSwipeable"] boolValue] || !CGRectContainsPoint(key.frame,p)) continue;
        if(key!=self.swiping) {
            [self controlCancel:self.swiping];
            [self controlDown:key];
        }
        break;
    }
}
- (void)controlUp:(ControlButton *)key {
    if(key.savedBackgroundColor) [self sendControl:key down:!key.selected];
    else [self controlCancel:key];
    for(NSNumber *entry in key.properties[@"keycodes"]) switch(entry.intValue) {
        case SPECIALBTN_TOGGLECTRL:
            [self releaseControls]; self.hideControls=!self.hideControls; [self refreshControls]; break;
        case SPECIALBTN_VIRTUALMOUSE:
            if(!self.captured) {
                _tap.eligible=0;
                self.virtualMouse=!self.virtualMouse;
                [self refreshControls];
                if(self.virtualMouse) {
                    CGPoint p=self.mousePointerView.frame.origin;
                    quartzCursor(p.x,p.y,self.bounds.size.width,self.bounds.size.height,0);
                }
            }
            break;
        case SPECIALBTN_SCROLLUP: quartzScroll(0,-40); break;
        case SPECIALBTN_SCROLLDOWN: quartzScroll(0,40); break;
    }
}
- (void)loadCustomControls {
    [self releaseControls];
    self.hideControls=NO;
    [self.ctrlView loadControlFile:qcActiveLayout()];
    for(ControlButton *key in self.ctrlView.subviews) {
        key.canBeHidden=![key.properties[@"keycodes"] containsObject:@(SPECIALBTN_TOGGLECTRL)];
        if([key isKindOfClass:ControlJoystick.class] || [key isKindOfClass:ControlDrawer.class]) continue;
        [key addTarget:self action:@selector(controlDown:) forControlEvents:UIControlEventTouchDown];
        [key addTarget:self action:@selector(controlUp:) forControlEvents:UIControlEventTouchUpInside];
        [key addTarget:self action:@selector(controlCancel:) forControlEvents:UIControlEventTouchUpOutside|UIControlEventTouchCancel];
        if([key.properties[@"isSwipeable"] boolValue]) {
            UIPanGestureRecognizer *pan=[[UIPanGestureRecognizer alloc] initWithTarget:self action:@selector(controlSwipe:)];
            pan.cancelsTouchesInView=NO;
            [key addGestureRecognizer:pan];
        }
    }
    [self refreshControls];
    quartz_probe_event([NSString stringWithFormat:@"CONTROLS loaded=%lu version=%@",(unsigned long)self.ctrlView.subviews.count,self.ctrlView.layoutDictionary[@"version"]]);
}
- (void)recordTouch:(UITouch *)touch transition:(BOOL)edge {
    if(touch.phase==UITouchPhaseBegan) {
        _trackpadContact=self.virtualMouse && !self.captured;
        CGPoint origin=[touch locationInView:self];
        _tap=(QCTap){origin.x,origin.y,touch.timestamp,_trackpadContact};
    }
    if(!_trackpadContact) {
        CGPoint pos=[touch locationInView:self];
        qcDirectContact(&_contact,pos.x,pos.y,self.bounds.size.width,self.bounds.size.height,
                        touch.timestamp,touch.phase==UITouchPhaseBegan,
                        edge && touch.phase==UITouchPhaseEnded,touch.phase==UITouchPhaseCancelled,self.captured);
        return;
    }
    if(self.captured || !self.virtualMouse || self.editingControls) { _tap.eligible=0; return; }
    CGRect cursor=self.mousePointerView.frame;
    CGPoint p=cursor.origin,t=[touch locationInView:self],last=[touch previousLocationInView:self];
    CGSize size=self.bounds.size;
    if(touch.phase!=UITouchPhaseBegan) {
        p.x=qcPointerAxis(p.x,t.x-last.x,size.width);
        p.y=qcPointerAxis(p.y,t.y-last.y,size.height);
        cursor.origin=p;
        self.mousePointerView.frame=cursor;
    }
    int tap=qcTapUpdate(&_tap,t.x,t.y,touch.timestamp,touch.phase!=UITouchPhaseCancelled);
    quartzCursor(p.x,p.y,size.width,size.height,tap && touch.phase==UITouchPhaseEnded);
}
// Keyboard is a mapping action. Neither the label nor an Escape key is involved.
- (void)toggleMappedKeyboard {
    if(self.keyboardShown || self.typing.isFirstResponder) {
        self.keyboardShown=NO;
        [self endEditing:YES];
        return;
    }
    self.typing.text=@" ";
    self.keyboardShown=[self.typing becomeFirstResponder];
}
- (void)edited:(UITextField *)field {
    if(!self.keyboardShown || field.markedTextRange) return;
    NSString *text=field.text;
    if(!text.length) { quartzKey(42,1,0,0); quartzKey(42,0,0,0); }
    NSUInteger start=[text hasPrefix:@" "]?1:0;
    unichar chunk[128];
    while(start<text.length) {
        NSUInteger n=MIN(text.length-start,128);
        [text getCharacters:chunk range:NSMakeRange(start,n)];
        if(start+n<text.length && CFStringIsSurrogateHighCharacter(chunk[n-1])) --n;
        quartzCommitText(chunk,(unsigned)n);
        start+=n;
    }
    field.text=@" ";
}
- (BOOL)textFieldShouldReturn:(UITextField *)field {
    if(field.markedTextRange) return NO;
    [field resignFirstResponder];
    quartzKey(40,1,0,0); quartzKey(40,0,0,0);
    return NO;
}
- (void)textFieldDidEndEditing:(UITextField *)field {
    self.keyboardShown=NO;
    field.text=@" ";
    if(self==gQuartzSurfaceView && !self.editingControls) [self becomeFirstResponder];
}
- (void)showWorldKeys:(BOOL)show {
    if(self.ctrlView && self.captured==show) return;
    [self releaseControls];
    self.captured=isGrabbing=show;
    self.scrollGesture.enabled=!show;
    [self.typing resignFirstResponder];
    if(!self.ctrlView) {
        generateClassicControl();
        self.ctrlView=[[ControlLayout alloc] initWithFrame:getSafeArea(self.bounds)];
        [self addSubview:self.ctrlView];
        BOOL masked=[self.ctrlView hideViewFromCapture:YES];
        quartz_probe_event(masked ? @"CONTROLS capture mask applied" : @"CONTROLS capture mask unavailable");
        self.mousePointerView=[[UIImageView alloc] initWithImage:[UIImage imageNamed:@"MousePointer"]];
        self.mousePointerView.frame=CGRectMake(CGRectGetMidX(self.bounds),CGRectGetMidY(self.bounds),18,27);
        self.mousePointerView.userInteractionEnabled=NO;
        self.mousePointerView.autoresizingMask=UIViewAutoresizingFlexibleLeftMargin|UIViewAutoresizingFlexibleRightMargin|UIViewAutoresizingFlexibleTopMargin|UIViewAutoresizingFlexibleBottomMargin;
        [self addSubview:self.mousePointerView];
        UITapGestureRecognizer *editTap=[[UITapGestureRecognizer alloc] initWithTarget:self action:@selector(editLayout:)];
        editTap.numberOfTouchesRequired=3;
        editTap.numberOfTapsRequired=1;
        editTap.delaysTouchesEnded=NO;
        [self addGestureRecognizer:editTap];
        [self loadCustomControls];
        self.typing=[[UITextField alloc] initWithFrame:CGRectMake(0,0,1,1)];
        self.typing.alpha=.02;
        self.typing.text=@" ";
        self.typing.autocorrectionType=UITextAutocorrectionTypeNo;
        self.typing.autocapitalizationType=UITextAutocapitalizationTypeNone;
        self.typing.delegate=self;
        [self.typing addTarget:self action:@selector(edited:) forControlEvents:UIControlEventEditingChanged];
        [self addSubview:self.typing];
        [self setNeedsLayout];
    }
    [self refreshControls];
}
- (void)editLayout:(UITapGestureRecognizer *)tap {
    if(tap.state==UIGestureRecognizerStateRecognized && self==gQuartzSurfaceView)
        quartzPresentControls(self);
}
- (BOOL)canBecomeFirstResponder { return self==gQuartzSurfaceView && !self.editingControls; }
- (void)quartzMemoryPressure:(NSNotification *)note {
    atomic_store(&quartzPressurePending,1);
    quartz_probe_event([NSString stringWithFormat:@"Q15A MEMORY_WARNING available_MiB=%llu",
        (unsigned long long)(os_proc_available_memory()>>20)]);
}
- (void)quartzFocusChanged:(NSNotification *)note {
    if(self!=gQuartzSurfaceView) return;
    // Foreground entry can precede an active, drawable scene. Queue the
    // visibility/focus events before waking the render thread.
    BOOL resume=[note.name isEqual:UIApplicationDidBecomeActiveNotification];
    if(!resume) quartzSetInactive(1);
    quartz_probe_event([NSString stringWithFormat:@"Q15A APP %@",note.name]);
    BOOL hidden=[note.name isEqual:UIApplicationDidEnterBackgroundNotification];
    if(hidden || [note.name isEqual:UIApplicationWillEnterForegroundNotification]) {
        if(self==gQuartzSurfaceView) quartzIconify(hidden);
        return;
    }
    if([note.name isEqual:UIApplicationWillResignActiveNotification]) { [self releaseControls]; [self refreshControls]; }
    if(self==gQuartzSurfaceView && !self.editingControls)
        quartzFocus(resume);
    if(resume) {
        [self layoutIfNeeded];
        quartzSetInactive(0);
    }
}
- (void)quartzScrollPan:(UIPanGestureRecognizer *)pan {
    if(self.captured || self.editingControls || self!=gQuartzSurfaceView) return;
    if(pan.state==UIGestureRecognizerStateBegan) [self cancelSurfaceContact];
    if(pan.state!=UIGestureRecognizerStateChanged && pan.state!=UIGestureRecognizerStateBegan &&
       pan.state!=UIGestureRecognizerStateEnded) return;
    CGPoint p=[pan translationInView:self];
    [pan setTranslation:CGPointZero inView:self];
    qcListPan(p.x,p.y);
}
- (BOOL)quartzKeys:(NSSet<UIPress *> *)presses down:(BOOL)down {
    if(self!=gQuartzSurfaceView) return NO;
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
        if(quartzLaunchRenderer()==QuartzANGLE) qInstallMetalFetch(ml.device);
        ml.pixelFormat = MTLPixelFormatBGRA8Unorm;
        ml.framebufferOnly = quartzLaunchRenderer()!=QuartzZink;
        // 注：CAOpenGLLayer 的 asynchronous 属性在 CAMetalLayer 上不存在
        //（首跑 CI 实锤 364:12 编译错）；CAMetalLayer 的 drawable 呈现本就
        // 由 Core Animation 合成器异步消费，无需开关（计划 §2.3 呈现层
        // 异步提交的语义由 framebufferOnly + drawableSize 显式设置达成）。
        // drawableSize 由 quartz_ios_surface_create/resize 按（像素）显式设置，
        // 此处随 frame 的点尺寸 × scale 先垫一个保守值。
        CGFloat scale = [UIScreen mainScreen].scale ?: 1.0;
        ml.drawableSize = CGSizeMake(frame.size.width * scale, frame.size.height * scale);

    }
    return self;
}

- (void)dealloc {
    [NSNotificationCenter.defaultCenter removeObserver:self];
}

- (void)touchesBegan:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    if (self == gQuartzSurfaceView) {
        if(!self.captured && event.allTouches.count>1) {
            [self cancelSurfaceContact];
            return;
        }
        if(gQuartzPrimaryTouchId) _tap.eligible=0;
        if (!self.editingControls && !gQuartzPrimaryTouchId && touches.count && touches.count<3) {
            gQuartzPrimaryTouchId=(__bridge void *)touches.anyObject;
            [self recordTouch:touches.anyObject transition:YES];
            if(event.allTouches.count>1) _tap.eligible=0;
        }
        return;
    }
}

- (void)touchesMoved:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    if (self == gQuartzSurfaceView) {
        if(!self.captured && event.allTouches.count>1) {
            [self cancelSurfaceContact];
            return;
        }
        for(UITouch *t in touches)
            if((__bridge void *)t==gQuartzPrimaryTouchId) [self recordTouch:t transition:NO];
        return;
    }
}

- (void)touchesEnded:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    if (self == gQuartzSurfaceView) {
        if(!self.captured && event.allTouches.count>1) {
            [self cancelSurfaceContact];
            return;
        }
        for (UITouch *t in touches) {
            if ((__bridge void *)t==gQuartzPrimaryTouchId) {
                if(event.allTouches.count>1) _tap.eligible=0;
                gQuartzPrimaryTouchId=NULL;
                [self recordTouch:t transition:YES];
            }
        }
        return;
    }
}

- (void)touchesCancelled:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    if(self!=gQuartzSurfaceView) return;
    for(UITouch *t in touches)
        if((__bridge void *)t==gQuartzPrimaryTouchId) [self cancelSurfaceContact];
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


// Only the game owns a landscape presentation. If UIKit keeps a portrait
// scene (e.g. multitasking), rotate the drawable and its input views together.
@interface QuartzLandscapeController : UIViewController
@property(nonatomic,strong) QuartzGameSurfaceView *game;
@end
static QuartzLandscapeController *gameController;
@implementation QuartzLandscapeController
- (UIInterfaceOrientationMask)supportedInterfaceOrientations { return UIInterfaceOrientationMaskLandscape; }
- (UIInterfaceOrientation)preferredInterfaceOrientationForPresentation {
    UIInterfaceOrientation current=quartzGameWindow().windowScene.interfaceOrientation;
    return UIInterfaceOrientationIsLandscape(current) ? current : UIInterfaceOrientationLandscapeRight;
}
- (void)viewDidLayoutSubviews {
    [super viewDidLayoutSubviews];
    CGRect area=self.view.bounds;
    BOOL rotate=area.size.height>area.size.width;
    CGFloat width=MAX(area.size.width,area.size.height),height=MIN(area.size.width,area.size.height);
    self.game.bounds=CGRectMake(0,0,width,height);
    self.game.center=CGPointMake(CGRectGetMidX(area),CGRectGetMidY(area));
    self.game.transform=rotate ? CGAffineTransformMakeRotation(M_PI_2) : CGAffineTransformIdentity;
}
@end

int quartz_ios_edit_controls(void) {
    if (!NSThread.isMainThread) {
        __block int result = -1;
        dispatch_sync(dispatch_get_main_queue(), ^{ result = quartz_ios_edit_controls(); });
        return result;
    }
    return quartzPresentControls(nil);
}

static int quartzPresentControls(QuartzGameSurfaceView *surface) {
    UIViewController *host = surface ? gameController : quartzGameWindow().rootViewController;
    if (!host.view.window || host.presentedViewController || surface!=gQuartzSurfaceView ||
        isControlModifiable || surface.editingControls) return -1;
    generateClassicControl();
    CustomControlsViewController *editor = [CustomControlsViewController new];
    editor.modalPresentationStyle = UIModalPresentationOverFullScreen;
    editor.modalTransitionStyle = UIModalTransitionStyleCrossDissolve;
    if(surface) {
        [surface releaseControls];
        surface.editingControls=YES;
        surface.scrollGesture.enabled=NO;
        [surface.typing resignFirstResponder];
        [surface resignFirstResponder];
        surface.ctrlView.hidden=YES;
        surface.mousePointerView.hidden=YES;
        quartzFocus(0);
        __weak QuartzGameSurfaceView *weakSurface=surface;
        editor.onClose=^{
            QuartzGameSurfaceView *game=weakSurface;
            if(!game || game!=gQuartzSurfaceView) return;
            isControlModifiable=NO;
            game.editingControls=NO;
            game.scrollGesture.enabled=!game.captured;
            game.ctrlView.frame=getSafeArea(game.bounds);
            [game loadCustomControls];
            game.ctrlView.hidden=NO;
            [game becomeFirstResponder];
            quartzFocus(UIApplication.sharedApplication.applicationState==UIApplicationStateActive);
            quartz_probe_event(@"CONTROLS editor closed");
        };
        quartz_probe_event(@"CONTROLS editor opened in game");
    }
    [host presentViewController:editor animated:YES completion:nil];
    return 0;
}

static UIView *quartz_key_root_view(void) {
    return quartzGameWindow().rootViewController.view;
}

// The game may only acquire an idle game surface on the main thread.
CAMetalLayer *quartz_probe_game_begin(void) {
    if (![NSThread isMainThread] || gQuartzSurfaceView || !quartzJvmUsed()) return nil;
    UIView *host = quartz_key_root_view();
    if (!host.window || CGRectIsEmpty(host.bounds)) return nil;
    int w,h;
    if(!quartzDrawableSize(host.bounds.size.width,host.bounds.size.height,
                           host.window.screen.scale,&w,&h)) return nil;
    if (!quartz_ios_surface_create(w,h)) return nil;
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
        NSString *phase=result==-26 ? @"游戏未提交画面" : result==-25 ? @"游戏初始化失败" : result==-21 ? @"Java 类加载失败" :
            result==-22 ? @"OpenGL 初始化失败" :
            result==-23 ? @"窗口或绘制循环失败" : @"绘制未完成";
        label.text=result==1 ? @"游戏已退出\n请重新打开 Quartz" :
            [NSString stringWithFormat:@"%@ (%d)\n请查看游戏日志",phase,result];
        [window addSubview:label];
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW,3*NSEC_PER_SEC),dispatch_get_main_queue(),^{[label removeFromSuperview];});
    }
}

void quartz_probe_game_end(CAMetalLayer *layer) {
    if (layer && gQuartzSurfaceView.layer == layer) quartz_ios_surface_dispose();
}

int quartz_ios_surface_create(int width, int height) {
    @autoreleasepool {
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
        UIViewController *root=host.window.rootViewController;
        if(!root || root.presentedViewController) return 0;
        QuartzLandscapeController *controller=[QuartzLandscapeController new];
        controller.modalPresentationStyle=UIModalPresentationFullScreen;
        controller.view.backgroundColor=UIColor.blackColor;
        QuartzGameSurfaceView *v=[[QuartzGameSurfaceView alloc] initWithFrame:host.bounds];
        v.autoresizingMask=UIViewAutoresizingNone;
        controller.game=v;
        [controller.view addSubview:v];
        [root presentViewController:controller animated:NO completion:nil];
        if(!controller.presentingViewController) return 0;
        gameController=controller;
        [controller.view setNeedsLayout];
        [controller.view layoutIfNeeded];
        if(height>width) { int tmp=width; width=height; height=tmp; }
        quartz_probe_event([NSString stringWithFormat:@"LANDSCAPE host=%@ game=%@",NSStringFromCGSize(host.bounds.size),NSStringFromCGSize(v.bounds.size)]);
        CAMetalLayer *ml = (CAMetalLayer *)v.layer;
        ml.drawableSize = CGSizeMake(width, height); // 像素 1:1（原生 retina 渲染）
        gQuartzSurfaceView = v;
        quartzSetInactive(UIApplication.sharedApplication.applicationState==UIApplicationStateBackground);
        dispatch_source_t watch=dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER,0,0,
            dispatch_queue_create("quartz.frame.watch",DISPATCH_QUEUE_SERIAL));
        v.frameWatch=watch;
        dispatch_source_set_timer(watch,dispatch_time(DISPATCH_TIME_NOW,2*NSEC_PER_SEC),2*NSEC_PER_SEC,NSEC_PER_SEC/5);
        id<MTLDevice> monitorDevice=ml.device;
        __block double previousTick=0,previousCPU=-1;
        __block uint64_t lastTrim=0;
        dispatch_source_set_event_handler(watch,^{
            static atomic_int pending;
            int busy=atomic_exchange(&pending,1);
            if(!busy) dispatch_async(dispatch_get_main_queue(),^{ atomic_store(&pending,0); });
            quartzWatchFrame(!busy);
            double tick=CACurrentMediaTime(),cpu=quartzProcessSeconds();
            uint64_t now=(uint64_t)tick;
            int warning=atomic_exchange(&quartzPressurePending,0);
            size_t available=os_proc_available_memory();
            if(previousTick && tick-previousTick>5)
                quartz_probe_event([NSString stringWithFormat:@"Q15A WATCH_GAP seconds=%.3f process_cpu_s=%.3f main_pending=%d warning=%d remaining_MiB=%.1f",
                    tick-previousTick,previousCPU>=0 && cpu>=previousCPU ? cpu-previousCPU : -1.0,
                    busy,warning,available/1048576.0]);
            previousTick=tick;
            previousCPU=cpu;
            if(quartzLaunchRenderer()==QuartzZink && quartzShouldTrim(now,lastTrim,available>>20,warning)) {
                lastTrim=now;
                double trimStart=CACurrentMediaTime();
                size_t released=malloc_zone_pressure_relief(NULL,128u*1024*1024);
                quartz_probe_event([NSString stringWithFormat:@"Q15A MEMORY_TRIM warning=%d duration_ms=%.2f released_MiB=%.1f before_MiB=%.1f after_MiB=%.1f",
                    warning,(CACurrentMediaTime()-trimStart)*1000,released/1048576.0,available/1048576.0,os_proc_available_memory()/1048576.0]);
            }
            @autoreleasepool {
                task_vm_info_data_t vm={0};
                mach_msg_type_number_t count=TASK_VM_INFO_COUNT;
                if(task_info(mach_task_self(),TASK_VM_INFO,(task_info_t)&vm,&count)==KERN_SUCCESS &&
                   count>=TASK_VM_INFO_REV1_COUNT) {
                    malloc_statistics_t alloc={0},zones={0};
                    malloc_zone_statistics(malloc_default_zone(),&alloc);
                    // Darwin sums registered allocation zones when zone is NULL.
                    malloc_zone_statistics(NULL,&zones);
                    quartz_probe_event([NSString stringWithFormat:@"Q15A MEMORY footprint_MiB=%.1f remaining_MiB=%.1f metal_MiB=%.1f compressed_MiB=%.1f malloc_used_MiB=%.1f malloc_reserved_MiB=%.1f zones_used_MiB=%.1f zones_reserved_MiB=%.1f",
                        vm.phys_footprint/1048576.0,os_proc_available_memory()/1048576.0,
                        monitorDevice.currentAllocatedSize/1048576.0,vm.compressed/1048576.0,alloc.size_in_use/1048576.0,alloc.size_allocated/1048576.0,
                        zones.size_in_use/1048576.0,zones.size_allocated/1048576.0]);
                }
            }
        });
        dispatch_resume(watch);
        NSInteger hz=MIN(120, UIScreen.mainScreen.maximumFramesPerSecond);
        if(hz>60) {
            CADisplayLink *link=[CADisplayLink displayLinkWithTarget:v selector:@selector(sampleDisplay:)];
            if (@available(iOS 15.0,*)) link.preferredFrameRateRange=CAFrameRateRangeMake(30,hz,hz);
            else link.preferredFramesPerSecond=hz;
            v.gameLink=link;
            [link addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
        }
        quartz_probe_event([NSString stringWithFormat:@"Q15A DISPLAY target=%ld",(long)hz]);
        v.userInteractionEnabled=YES;
        quartzSDLCheck([[NSBundle.mainBundle.privateFrameworksPath stringByAppendingPathComponent:@"libSDL3.dylib"] fileSystemRepresentation]);
        quartzSurfaceActive(1);
        UIPanGestureRecognizer *pan=[[UIPanGestureRecognizer alloc] initWithTarget:v action:@selector(quartzScrollPan:)];
        pan.minimumNumberOfTouches=2;
        pan.maximumNumberOfTouches=2;
        pan.allowedTouchTypes=@[@(UITouchTypeDirect)];
        pan.cancelsTouchesInView=YES;
        pan.delaysTouchesEnded=NO;
        [v addGestureRecognizer:pan];
        v.scrollGesture=pan;
        [v showWorldKeys:NO];
        for(NSString *name in @[UIApplicationDidBecomeActiveNotification,UIApplicationWillResignActiveNotification,UIApplicationDidEnterBackgroundNotification,UIApplicationWillEnterForegroundNotification])
            [NSNotificationCenter.defaultCenter addObserver:v selector:@selector(quartzFocusChanged:) name:name object:nil];
        [NSNotificationCenter.defaultCenter addObserver:v selector:@selector(quartzMemoryPressure:)
            name:UIApplicationDidReceiveMemoryWarningNotification object:nil];
        [v becomeFirstResponder];
        quartz_probe_event([NSString stringWithFormat:@"Q15A native surface=%dx%d",width,height]);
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
        quartz_probe_event([NSString stringWithFormat:@"Q15A input overflow=%d",quartzOverflow()]);
        quartzSetInactive(0);
        if(gQuartzSurfaceView.frameWatch) dispatch_source_cancel(gQuartzSurfaceView.frameWatch);
        [gQuartzSurfaceView.gameLink invalidate];
        gQuartzSurfaceView.gameLink=nil;
        [gQuartzSurfaceView releaseControls];
        quartzSurfaceActive(0);
        [gQuartzSurfaceView removeFromSuperview];
        [gameController.presentingViewController dismissViewControllerAnimated:NO completion:nil];
        gameController=nil;
        isControlModifiable=NO;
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
        if(height>width) { int tmp=width; width=height; height=tmp; }
        [gameController.view setNeedsLayout];
        CAMetalLayer *ml = (CAMetalLayer *)gQuartzSurfaceView.layer;
        ml.drawableSize = CGSizeMake(width, height);
        return quartzSurfaceReady();
    }
}

// UIKit startup controls for the JVM.

static atomic_int launchPending;

static void runtimeRow(void *context,const char *folder,unsigned major,QuartzRuntimeStatus status) {
    NSString *name=[NSString stringWithUTF8String:folder];
    if(!name.length) return;
    NSMutableDictionary *rows=(__bridge NSMutableDictionary *)context;
    rows[name]=@[@(major),@(status)];
}
static NSDictionary *runtimeRows(NSString *docs) {
    NSMutableDictionary *rows=[NSMutableDictionary dictionary];
    if(quartzListRuntimes(docs.fileSystemRepresentation,quartzRenderLog,runtimeRow,(__bridge void *)rows)<0)
        quartzRenderLog("RUNTIME scan failed");
    return rows;
}
static NSString *quartzSelectedJava(unsigned required,unsigned *major) {
    NSString *docs=NSSearchPathForDirectoriesInDomains(NSDocumentDirectory,NSUserDomainMask,YES).firstObject;
    if(!docs.length) return nil;
    NSString *name=[NSUserDefaults.standardUserDefaults stringForKey:runtimeKey];
    unsigned version=name.length?quartzJavaVersion(docs.fileSystemRepresentation,name.fileSystemRepresentation):0;
    if(version!=required) {
        name=[NSString stringWithFormat:@"jre%u",required];
        version=quartzJavaVersion(docs.fileSystemRepresentation,name.fileSystemRepresentation);
        if(version!=required) return nil;
    }
    if(!version) return nil;
    if(major) *major=version;
    return [[docs stringByAppendingPathComponent:@"java_runtimes"] stringByAppendingPathComponent:name];
}
int quartz_ios_runtime_picker(void) {
    @autoreleasepool {
        if(atomic_load(&launchPending) || quartzJvmUsed()) return -1;
        NSString *docs=NSSearchPathForDirectoriesInDomains(NSDocumentDirectory,NSUserDomainMask,YES).firstObject;
        if(!docs.length) return -1;
        NSDictionary *rows=runtimeRows(docs);
        __block int result=-1;
        void (^present)(void)=^{
            UIViewController *host=quartzGameWindow().rootViewController;
            if(!host.view.window || host.presentedViewController || atomic_load(&launchPending) || quartzJvmUsed()) return;
            NSUserDefaults *defaults=NSUserDefaults.standardUserDefaults;
            NSString *selected=[defaults stringForKey:runtimeKey];
            UIAlertController *menu=[UIAlertController alertControllerWithTitle:@"游戏使用的 Java"
                message:rows.count?@"优先使用所选目录。主版本不符时自动匹配 jre17、jre21 或 jre25。":@"请先下载所需 Java，或将解压目录放入 java_runtimes。"
                preferredStyle:UIAlertControllerStyleAlert];
            if(selected.length)
                [menu addAction:[UIAlertAction actionWithTitle:@"按游戏版本自动选择" style:UIAlertActionStyleDefault handler:^(UIAlertAction *action){
                    [defaults removeObjectForKey:runtimeKey];
                }]];
            NSArray *issues=@[@"",@" · 文件不全",@" · 检查 release 或版本",@" · 需要 iOS arm64",@" · 缺少签名"];
            for(NSString *name in [rows.allKeys sortedArrayUsingSelector:@selector(localizedStandardCompare:)]) {
                NSArray *row=rows[name];
                NSUInteger status=[row[1] unsignedIntegerValue];
                NSString *title=[NSString stringWithFormat:@"%@%@ · Java %@%@",[selected isEqualToString:name]?@"✓ ":@"",name,row[0],issues[status]];
                UIAlertAction *choice=[UIAlertAction actionWithTitle:title style:UIAlertActionStyleDefault handler:^(UIAlertAction *action){
                    [defaults setObject:name forKey:runtimeKey];
                }];
                choice.enabled=status==QRReady;
                [menu addAction:choice];
            }
            [menu addAction:[UIAlertAction actionWithTitle:@"取消" style:UIAlertActionStyleCancel handler:nil]];
            [host presentViewController:menu animated:YES completion:nil];
            result=0;
        };
        if(NSThread.isMainThread) present(); else dispatch_sync(dispatch_get_main_queue(),present);
        return result;
    }
}

// Called by Tauri's blocking worker. UIKit remains free while StikDebug is active.
static BOOL quartzPrepareJit(void) {
    if(quartzLaunchStatus()==QReady) return YES;
    if(!quartzNeedsSession()) return NO;
    NSString *bid=NSBundle.mainBundle.bundleIdentifier;
    NSString *path=[NSBundle.mainBundle pathForResource:@"Quartz-JRE17-Q10F-r2" ofType:@"js"];
    NSData *script=path?[NSData dataWithContentsOfFile:path]:nil;
    if(!bid.length || !script.length) return NO;
    NSURLComponents *link=[NSURLComponents componentsWithString:@"stikjit://enable-jit"];
    link.queryItems=@[
        [NSURLQueryItem queryItemWithName:@"bundle-id" value:bid],
        [NSURLQueryItem queryItemWithName:@"pid" value:[NSString stringWithFormat:@"%d",getpid()]],
        [NSURLQueryItem queryItemWithName:@"script-data" value:[script base64EncodedStringWithOptions:0]]
    ];
    link.percentEncodedQuery=[link.percentEncodedQuery stringByReplacingOccurrencesOfString:@"+" withString:@"%2B"];
    NSURL *url=link.URL;
    if(!url) return NO;
    dispatch_semaphore_t done=dispatch_semaphore_create(0);
    __block BOOL opened=NO;
    dispatch_async(dispatch_get_main_queue(),^{
        [UIApplication.sharedApplication openURL:url options:@{} completionHandler:^(BOOL ok){
            opened=ok;
            dispatch_semaphore_signal(done);
        }];
    });
    if(dispatch_semaphore_wait(done,dispatch_time(DISPATCH_TIME_NOW,30*NSEC_PER_SEC)) || !opened) return NO;
    for(int i=0;i<60;i++){
        [NSThread sleepForTimeInterval:0.5];
        __block BOOL foreground=NO;
        dispatch_sync(dispatch_get_main_queue(),^{
            foreground=UIApplication.sharedApplication.applicationState==UIApplicationStateActive;
        });
        if(foreground && quartzLaunchStatus()==QReady) return YES;
    }
    return NO;
}

extern NSArray<NSString *> *quartzInspectGame(NSString *mc,NSString *gameVersion,unsigned required,NSString **missing,NSString **assetID,NSString **digest);
static int quartzStartSelected(const char *name,const char *uuid,const char *token,int offline,const char *directory,uint32_t memory,unsigned required,const char *version) {
    NSString *docs=NSSearchPathForDirectoriesInDomains(NSDocumentDirectory,NSUserDomainMask,YES).firstObject;
    unsigned major=0;
    if(!version) return 4;
    QuartzTarget target=quartzTarget(version,required);
    if(!target.java) return 4;
    NSString *gameVersion=[NSString stringWithUTF8String:version];
    if(!docs) return 3;
    NSString *mc=[docs stringByAppendingPathComponent:@"quartz-game/.minecraft"];
    NSString *missing=nil;
    NSString *assetID=nil, *digest=nil;
    NSMutableArray<NSString *> *portable=[quartzInspectGame(mc,gameVersion,required,&missing,&assetID,&digest) mutableCopy];
    if(missing || !portable.count) return 4;
    NSString *root=quartzSelectedJava(required,&major);
    if(!root.length) {
        quartzRenderLog("RUNTIME selection unavailable");
        return 6;
    }
    NSString *jar=[NSBundle.mainBundle pathForResource:@"QuartzProbe" ofType:@"jar"];
    NSString *jni=[NSBundle.mainBundle.privateFrameworksPath stringByAppendingPathComponent:@"libQuartzProbe.dylib"];
    NSString *log=[docs stringByAppendingPathComponent:@"quartz-q15a-jvm.log"];
    if (!jar || !docs || !root.length) { quartz_probe_event(@"Q5 invalid paths"); return 3; }
    quartz_probe_event([NSString stringWithFormat:@"Q5 JNI file=%d",
        [NSFileManager.defaultManager isReadableFileAtPath:jni]]);
    if(!quartzPrepareJit()) return 2;
    [@"--- Q15A launch ---\n" writeToFile:log atomically:YES encoding:NSUTF8StringEncoding error:nil];
    NSArray *modules=@[@"lwjgl-openal",@"lwjgl-stb",@"lwjgl-tinyfd"];
    if(required>=21) modules=[modules arrayByAddingObject:@"lwjgl-freetype"];
    quartzPerfOpen(docs.fileSystemRepresentation,version,required);
    int backend=quartzSelectForLaunch();
    int useZink=backend==QuartzZink;
    if(backend==QuartzMG) {
        NSString *mgDir=[docs stringByAppendingPathComponent:@"MG"];
        if(![NSFileManager.defaultManager createDirectoryAtPath:mgDir withIntermediateDirectories:YES attributes:nil error:NULL] ||
           setenv("MG_DIR_PATH",mgDir.fileSystemRepresentation,1)) {
            quartz_probe_event(@"Q15A MG config directory unavailable"); return 3;
        }
        quartzPerfOption("Q15A backend=MobileGlues transport=GLES3/ANGLE");
    }
    if(useZink) quartzConfigureZink(version);
    else quartzConfigureUploads(version);
    BOOL use341=target.lwjgl341;
    if(use341) modules=[modules arrayByAddingObjectsFromArray:@[@"lwjgl-vulkan",@"lwjgl-vma",@"lwjgl-shaderc",@"lwjgl-spvc",@"lwjgl-jemalloc"]];
    if(target.sdl) modules=[modules arrayByAddingObject:@"lwjgl-sdl"];
    NSString *suffix=use341?@"-341":@"";
    for(NSString *module in modules) {
        NSString *path=[NSBundle.mainBundle pathForResource:[module stringByAppendingString:suffix] ofType:@"jar"];
        if(!path) {
            quartz_probe_event([NSString stringWithFormat:@"Q15A missing module %@",module]);
            return 3;
        }
        [portable addObject:path];
    }
    NSString *gameDir=[NSString stringWithUTF8String:directory];
    if(![NSFileManager.defaultManager createDirectoryAtPath:gameDir withIntermediateDirectories:YES attributes:nil error:nil]) {
        quartz_probe_event(@"Q15A gameDir directory unavailable");
        return 3;
    }
    uint32_t heap=quartz_ios_resolve_heap(memory ?: 1536);
    if(useZink) {
        unsigned room=(unsigned)(os_proc_available_memory()>>20);
        uint32_t effective=quartzZinkHeap(heap,room);
        quartz_probe_event([NSString stringWithFormat:@"Q15A ZINK_MEMORY resolved=%u available=%u effective=%u MiB",heap,room,effective]);
        heap=effective;
    }
    quartz_probe_event([NSString stringWithFormat:@"Q15A host renderer=%@ source=settings JRE=%u heap=%uMiB",useZink?@"Zink":backend==QuartzMG?@"MobileGlues":@"ANGLE",major,heap]);
    quartzGameLogPaths(docs.fileSystemRepresentation,gameDir.fileSystemRepresentation);
    NSString *prefs=[gameDir stringByAppendingPathComponent:@"options.txt"];
    NSData *old=[NSData dataWithContentsOfFile:prefs];
    if(old.length && old.length<16*1024*1024) {
        NSMutableData *next=[NSMutableData dataWithLength:old.length];
        size_t restored=quartzRestoreSync(next.mutableBytes,old.bytes,old.length);
        if(restored) {
            next.length=restored;
            if(![next writeToFile:prefs atomically:YES]) quartz_probe_event(@"Q15A OPTIONS sync restore failed");
        }
    }
    quartzReportGraphics(prefs.fileSystemRepresentation,quartzPerfOption);
    BOOL jna613=[portable containsObject:[NSBundle.mainBundle.bundlePath stringByAppendingPathComponent:@"jna-5.13.0.jar"]];
    NSString *jnaDir=NSBundle.mainBundle.privateFrameworksPath;
    if(jna613) {
        jnaDir=[jnaDir stringByAppendingPathComponent:@"jna613"];
        if(![NSFileManager.defaultManager fileExistsAtPath:[jnaDir stringByAppendingPathComponent:@"libjnidispatch.dylib"]]) {
            quartz_probe_event(@"Q15A JNA missing dispatch library");
            return 3;
        }
    }
    NSMutableArray *options=[@[@"-Xms128m",[NSString stringWithFormat:@"-Xmx%um",heap],@"-Djava.awt.headless=true",
        // The desktop JNA jar contains a macOS Mach-O, never an iOS native.
        @"-Djna.noclasspath=true",@"-Djna.nosys=true",
        [@"-Djna.boot.library.path=" stringByAppendingString:jnaDir],
        @"-Xlog:gc=info,gc+init=info,init=info:stderr",
        [@"-XX:ErrorFile=" stringByAppendingString:[docs stringByAppendingPathComponent:@"q15a-hs-err-%p.log"]],
        [@"-Djava.io.tmpdir=" stringByAppendingString:NSTemporaryDirectory()]] mutableCopy];
    if(backend==QuartzMG) {
        // MG emulates named FBOs over GLES. Use the game's bound-FBO path
        // for presentation, without rewriting MG/config.json or GL versions.
        [options addObject:@"-Dorg.lwjgl.opengl.extensionFilter=GL_ARB_direct_state_access"];
        quartzPerfOption("MG_POLICY lwjgl_filter=GL_ARB_direct_state_access");
    } else if(useZink) {
        // RenderSystem still selects indirect terrain if single draws remain.
        // Allow the game to select DrawSeparate; preserve DSA and ordered maps.
        if(use341) [options addObject:@"-Dorg.lwjgl.opengl.extensionFilter=GL_ARB_buffer_storage,GL_ARB_draw_indirect,GL_ARB_multi_draw_indirect"];
        if(major==17) {
            [options addObject:@"-Xlog:safepoint=info:stderr"];
            // Legacy GPU timer queries repeatedly poll a retired query on Mesa.
            [options addObject:@"-Dorg.lwjgl.opengl.extensionFilter=GL_ARB_timer_query"];
            BOOL instrument=[NSFileManager.defaultManager isReadableFileAtPath:
                [root stringByAppendingPathComponent:@"lib/libinstrument.dylib"]];
            if(instrument) {
                [options addObjectsFromArray:@[@"--add-exports=java.base/jdk.internal.org.objectweb.asm=ALL-UNNAMED",
                    @"--add-exports=java.base/jdk.internal.org.objectweb.asm.tree=ALL-UNNAMED",
                    [@"-javaagent:" stringByAppendingString:jar]]];
            }
            quartz_probe_event([NSString stringWithFormat:@"Q15A LEGACY_GL timer_query=off lazy_agent=%d",instrument]);
        }
        [options addObjectsFromArray:@[@"-XX:MinHeapFreeRatio=10",@"-XX:MaxHeapFreeRatio=20",
            @"-XX:InitiatingHeapOccupancyPercent=25", (heap<2304?@"-XX:MaxNewSize=256m":@"-XX:MaxNewSize=384m"),
            @"-XX:ActiveProcessorCount=4"]];
    }
    if(jna613) [options addObject:@"-Dquartz.jna613=true"];
    if(required==25) {
        // Keep the runtime's code cache ceiling. Commit in larger increments
        // during warmup; leave CPU time for chunk builders and the game.
        [options addObjectsFromArray:@[@"-XX:InitialCodeCacheSize=48m",
            @"-XX:CodeCacheExpansionSize=8m",@"-XX:CICompilerCount=2",
            @"-XX:MaxGCPauseMillis=50",@"-Xlog:safepoint=info,codecache=info:stderr"]];
        quartz_probe_event(@"Q15A JVM25 code_init=48MiB expand=8MiB compiler_threads=2 pause_target=50ms");
    }
    [options addObject:[@"-Dquartz.assetIndex=" stringByAppendingString:assetID]];
    [options addObject:[@"-Dquartz.clientSHA1=" stringByAppendingString:digest]];
    [options addObject:target.sdl ? @"-Dquartz.window=sdl" : @"-Dquartz.window=glfw"];
    quartz_probe_event([NSString stringWithFormat:@"Q15A ROUTE version=%@ assets=%@ window=%@",gameVersion,assetID,target.sdl?@"SDL3":@"GLFW"]);
    [options addObject:[@"-Dquartz.minecraft=" stringByAppendingString:gameVersion]];
    [options addObject:[@"-Dorg.lwjgl.sdl.libname=" stringByAppendingString:
        [NSBundle.mainBundle.privateFrameworksPath stringByAppendingPathComponent:@"libSDL3.dylib"]]];
    if(required>=21) [options addObject:[@"-Dorg.lwjgl.freetype.libname=" stringByAppendingString:
        [NSBundle.mainBundle.privateFrameworksPath stringByAppendingPathComponent:@"libfreetype.dylib"]]];
    [options addObject:[NSString stringWithFormat:@"-Dquartz.expectedJava=%u",major]];
    NSString *core=[NSBundle.mainBundle pathForResource:[@"lwjgl" stringByAppendingString:suffix] ofType:@"jar"];
    NSString *check=[NSBundle.mainBundle pathForResource:[@"GLCheck" stringByAppendingString:suffix] ofType:@"jar"];
    NSString *frameworks=NSBundle.mainBundle.privateFrameworksPath;
    // Both window providers expose OpenGL only. Keep Mesa's private MoltenVK
    // out of LWJGL discovery whenever the Vulkan binding is on the classpath.
    if(use341) {
        NSString *loader=[frameworks stringByAppendingPathComponent:@"libvulkan.1.dylib"];
        [options addObject:[@"-Dorg.lwjgl.vulkan.libname=" stringByAppendingString:loader]];
    }
    if(target.sdl) {
        // Quartz has no upstream subprocess entry point. Use the in-process compiler.
        setenv("AME_SHADERC_SANDBOX_OFF","1",1);
        NSString *compiler=[frameworks stringByAppendingPathComponent:@"libshaderc.dylib"];
        NSString *cross=[frameworks stringByAppendingPathComponent:@"libspirv-cross-c-shared.0.dylib"];
        [options addObject:[@"-Dorg.lwjgl.shaderc.libname=" stringByAppendingString:compiler]];
        [options addObject:[@"-Dorg.lwjgl.shaderc.spirv_tools.libname=" stringByAppendingString:compiler]];
        [options addObject:[@"-Dorg.lwjgl.spvc.libname=" stringByAppendingString:cross]];
    }
    NSString *jniDir=use341?[frameworks stringByAppendingPathComponent:@"lwjgl341"]:frameworks;
    NSString *libraryPath=use341?[NSString stringWithFormat:@"%@:%@",jniDir,frameworks]:frameworks;
    NSString *native=[jniDir stringByAppendingPathComponent:@"liblwjgl.dylib"];
    if(use341) [options addObject:@"--enable-native-access=ALL-UNNAMED"];
    quartz_probe_event([NSString stringWithFormat:@"Q15A GRAPHICS lwjgl=%@ backend=OpenGL",use341?@"3.4.1":@"legacy"]);
    NSString *glfw=[NSBundle.mainBundle pathForResource:[@"lwjgl-glfw" stringByAppendingString:suffix] ofType:@"jar"];
    NSString *opengl=[NSBundle.mainBundle pathForResource:[@"lwjgl-opengl" stringByAppendingString:suffix] ofType:@"jar"];
    NSString *gles=[NSBundle.mainBundle.privateFrameworksPath stringByAppendingPathComponent:[NSString stringWithUTF8String:quartzGLLibrary(backend)]];
    if(!core || !check || !glfw || !opengl){quartz_probe_event(@"Q15A jars missing");return 3;}
    [options addObjectsFromArray:@[@"-Djava.system.class.loader=net.kdt.pojavlaunch.PojavClassLoader",
        [@"-Djava.library.path=" stringByAppendingString:libraryPath],
        [@"-Dquartz.gameDir=" stringByAppendingString:gameDir],
        [@"-Dquartz.documents=" stringByAppendingString:docs],
        @"-Dlog4j.configurationFile=classpath:quartz-log4j2.xml",
        [@"-Duser.home=" stringByAppendingString:gameDir],
        [@"-Dorg.lwjgl.openal.libname=" stringByAppendingString:[NSBundle.mainBundle.privateFrameworksPath stringByAppendingPathComponent:@"libopenal.dylib"]],
        @"-Dorg.lwjgl.opengl.explicitInit=true", [@"-Dquartz.gl.path=" stringByAppendingString:gles],
        @"-Dorg.lwjgl.system.allocator=system", [@"-Dorg.lwjgl.libname=" stringByAppendingString:native],
        [@"-Dorg.lwjgl.librarypath=" stringByAppendingString:libraryPath]]];
    if (quartzNeedsSession()) {
        if (quartzLaunchStatus()!=QReady) {
            quartz_probe_event(@"Q15A connection changed before plan");
            return 2;
        }
        [options addObjectsFromArray:@[@"-XX:+UnlockExperimentalVMOptions",@"-XX:+MirrorMappedCodeCache"]];
        setenv("XNU_HAS_TXM","1",0);
        quartz_probe_event(@"Q15A mode=mirror");
    } else quartz_probe_event(@"Q15A mode=default");
    NSDictionary *plan=@{@"main_class":@"quartz.ios.runtime.QuartzProbe",@"classpath":@[jar],
        @"working_dir":gameDir,@"log_file":log,@"jvm_args":options,
        @"game_args":[@[[docs stringByAppendingPathComponent:@"quartz-probe.log"],jar,jni,@"ios",core,check,glfw,opengl,mc] arrayByAddingObjectsFromArray:portable]};
    NSData *json=[NSJSONSerialization dataWithJSONObject:plan options:0 error:nil];
    NSString *str=[[NSString alloc] initWithData:json encoding:NSUTF8StringEncoding];
    if(!str.length) { quartz_probe_event(@"Q5 JSON error"); return 3; }

    void *bridge=dlopen(jni.fileSystemRepresentation,RTLD_NOW|RTLD_LOCAL);
    int (*install)(const char *,const char *,const char *,int)=bridge?dlsym(bridge,"quartzInstallProfile"):NULL;
    if(!install || !install(name,uuid,token,offline)) {
        quartz_probe_event(@"Q15A PROFILE handoff failed");
        if(bridge) dlclose(bridge);
        return install?5:3;
    }
    atomic_store(&javaSignatureRejected,0);
    atomic_store(&javaBypassFailed,0);
    quartz_probe_event([NSString stringWithFormat:@"RUNTIME launch=external java=%u",major]);
    // The macOS JLI port parks its calling thread. Keep it off Tauri's worker.
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED,0),^{
        @autoreleasepool {
            int rc=quartz_ios_launch_game(str.UTF8String,root.fileSystemRepresentation);
            install(NULL,NULL,NULL,0);
            dlclose(bridge);
            quartz_probe_event([NSString stringWithFormat:@"Q15A JLI returned=%d",rc]);
            if(rc) dispatch_async(dispatch_get_main_queue(),^{
                UIAlertController *alert=[UIAlertController alertControllerWithTitle:@"游戏启动失败"
                    message:atomic_load(&javaBypassFailed)
                        ? [NSString stringWithFormat:@"已找到 Java %u，但当前会话无法启用外部 Java 所需的库签名绕过（%d）。请确认 JIT/调试连接有效后重试。",major,rc]
                        : atomic_load(&javaSignatureRejected)
                        ? [NSString stringWithFormat:@"已找到 Java %u，但 iOS 拒绝了 libjli.dylib 的签名（%d）。JVM 未启动。重复下载同一包无法改变签名。",major,rc]
                        : [NSString stringWithFormat:@"Java %u 启动失败（%d）。请检查 JVM 日志。",major,rc]
                    preferredStyle:UIAlertControllerStyleAlert];
                [alert addAction:[UIAlertAction actionWithTitle:@"关闭" style:UIAlertActionStyleCancel handler:nil]];
                [quartzGameWindow().rootViewController presentViewController:alert animated:YES completion:nil];
            });
            atomic_store(&launchPending,0);
        }
    });
    return 0;
}

int quartz_ios_start_vanilla(const char *name,const char *uuid,const char *token,int offline,const char *directory,uint32_t memory,unsigned required,const char *version) {
    @autoreleasepool {
        if(NSThread.isMainThread || quartzJvmUsed() || atomic_exchange(&launchPending,1)) return 1;
        int rc=quartzStartSelected(name,uuid,token,offline,directory,memory,required,version);
        if(rc) atomic_store(&launchPending,0);
        quartz_probe_event([NSString stringWithFormat:@"Q15A PLAY offline=%d status=%d",offline,rc]);
        return rc;
    }
}

void quartz_probe_install(void) {
    @autoreleasepool {
        NSString *dir=NSSearchPathForDirectoriesInDomains(NSDocumentDirectory,NSUserDomainMask,YES).firstObject;
        quartzLogStart(dir.fileSystemRepresentation);
        dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY,0),^{
            if(dir.length && quartzScanRuntimes(dir.fileSystemRepresentation,quartzRenderLog)<0)
                quartzRenderLog("RUNTIME java_runtimes unavailable");
        });
        quartz_probe_event([NSString stringWithFormat:@"SESSION Q15A os=%@ bundled_jres=%d",
            NSProcessInfo.processInfo.operatingSystemVersionString,
            [NSBundle.mainBundle pathForResource:@"jres" ofType:nil]!=nil]);
    }
}

int quartz_ios_open_url(const char *url) {
    if (!url || url[0] == '\0') return 0;
    NSString *s = [NSString stringWithUTF8String:url];
    NSURL *nsUrl = s.length > 0 ? [NSURL URLWithString:s] : nil;
    if (!nsUrl) return 0;
    void (^block)(void) = ^{
        [[UIApplication sharedApplication] openURL:nsUrl options:@{} completionHandler:nil];
    };
    if ([NSThread isMainThread]) {
        block();
    } else {
        dispatch_async(dispatch_get_main_queue(), block);
    }
    return 1;
}
