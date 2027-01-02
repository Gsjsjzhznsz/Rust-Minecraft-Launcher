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
#import "QuartzLifecycle.h"
#import "QuartzMetalFX.h"
#import "QuartzDyldLVBypass.h"
#define QLOG(fmt, ...) quartz_ios_log_line([NSString stringWithFormat:(fmt), ##__VA_ARGS__])
#import "QuartzControlsOverlay.h"
#import "QuartzGameController.h"
#include <dlfcn.h>
#include <execinfo.h>
#include <fcntl.h>
#include <mach/mach.h>
#include <mach-o/dyld.h>
#include <mach-o/loader.h>
#include <mach-o/nlist.h>
#include <math.h>
#include <objc/runtime.h>
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/sysctl.h>
#include <time.h>
#include <unistd.h>

#import <UIKit/UIKit.h>

// jni.h 在 iOS SDK 不存在（随 JRE pack 发行）；JLI_Launch 只需这两个基础类型，
// 本文件自备最小定义（与 JNI 规范一致：jboolean=unsigned char，JNI_FALSE=0）。
typedef unsigned char quartz_jboolean;
typedef int32_t quartz_jint;
#define QUARTZ_JNI_FALSE ((quartz_jboolean)0)

// JLI_Launch 函数指针类型（对齐头注释签名）。
typedef quartz_jint (*JLI_Launch_t)(int argc, const char **argv,
                             int jargc, const char **jargv,
                             int appclassc, const char **appclassv,
                             const char *fullversion, const char *dotversion,
                             const char *pname, const char *lname,
                             quartz_jboolean javaargs, quartz_jboolean cpwildcard,
                             quartz_jboolean javaw, quartz_jint ergo);

// ---------------------------------------------------------------------------
// 进程级状态
// ---------------------------------------------------------------------------

static volatile BOOL gQuartzJvmUsed = NO;
static void quartz_install_sdl3_dlsym_hooks(void);          // 进程内 JVM 只能创建一次
static void quartz_install_sdl_metalfx_layer_hook(void);
static char gQuartzLastError[2048] = {0};          // 诊断原文（dlerror 族）
static void *gQuartzJliHandle = NULL;              // libjli.dylib dlopen 句柄
// v0.2.63：JLI_Launch 函数指针提升为文件级 —— libjli（macOS/iOS 移植版
// java_md_macosx.m）的 apple_main 线程需要经 quartz_jvm_reentry_main 二次调用
// 同一指针（重入契约详见下方函数头注释与 main.mm 顶端分支）。
static JLI_Launch_t gQuartzJliFn = NULL;
// v0.2.64：_main trampoline hook dylib（jlihook/QuartzJliHook.c）句柄 ——
// apple_main 的 dlsym(RTLD_DEFAULT, "main") 在主二进制导出 trie 缺 _main
// （ld-prime 默认不导出可执行符号）时的确定性命中点，详见 dylib 源文件头注。
static void *gQuartzJliHookHandle = NULL;

static void quartz_set_last_error(NSString *msg) {
    if (!msg) return;
    // 调用方均在 launch_game 串行路径上，无并发写风险；直接拷贝。
    strlcpy(gQuartzLastError, msg.UTF8String, sizeof(gQuartzLastError));
    QLOG(@"[QuartzIosBridge] error: %@", msg);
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
    QLOG(@"[QuartzJIT] wait begin: csdbg=%d troll=%d",
          (cs0 & QUARTZ_CS_DEBUGGED) != 0, quartz_is_trollstore_real());
    for (;;) {
        if (quartz_jit_enabled()) {
            QLOG(@"[QuartzJIT] condition satisfied after %.1fs", -[start timeIntervalSinceNow]);
            return YES;
        }
        NSTimeInterval gap = -[lastIter timeIntervalSinceNow];
        if (gap > 2.0) {
            QLOG(@"[QuartzJIT] suspension gap of %.0fs excluded from timeout budget", gap);
            start = [start dateByAddingTimeInterval:gap];
        }
        lastIter = [NSDate date];
        double waited = -[start timeIntervalSinceNow];
        if (waited >= timeout_seconds) {
            QLOG(@"[QuartzJIT] wait TIMED OUT after %.0fs", waited);
            return NO;
        }
        if (fmod(waited, 10.0) < 0.2) {
            QLOG(@"[QuartzJIT] still waiting after %.0fs", waited);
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
// 同步 UniversalJIT26.js 到 Documents（供 StikDebug 手动指派）并返回其 Base64 内容
//（供 stikdebug://enable-jit?...&script-data=<base64> 官方参数直接传递，无需手动导入）。
static NSString *quartz_sync_and_read_universal_jit26_b64(void) {
    NSString *baseScript = [NSBundle.mainBundle pathForResource:@"UniversalJIT26" ofType:@"js"];
    if (baseScript.length == 0) {
        QLOG(@"[QuartzJIT] UniversalJIT26.js not found in mainBundle");
        return nil;
    }
    NSData *srcData = [NSData dataWithContentsOfFile:baseScript];
    if (srcData.length == 0) {
        QLOG(@"[QuartzJIT] UniversalJIT26.js unreadable at %@", baseScript);
        return nil;
    }
    NSString *docsExport = [NSSearchPathForDirectoriesInDomains(NSDocumentDirectory, NSUserDomainMask, YES)
        firstObject];
    if (docsExport.length > 0) {
        NSString *dest = [docsExport stringByAppendingPathComponent:@"UniversalJIT26.js"];
        NSData *dstData = [NSData dataWithContentsOfFile:dest];
        if (![srcData isEqualToData:dstData]) {
            if ([srcData writeToFile:dest atomically:YES]) {
                QLOG(@"[QuartzJIT] UniversalJIT26.js synced to Documents before StikDebug launch");
            }
        }
    }
    return [srcData base64EncodedStringWithOptions:0];
}

// 解析真实 SpringBoard 宿主 Bundle ID（LiveContainer 下读宿主 .app/Info.plist）。
static NSString *quartz_resolve_host_bundle_id(void) {
    NSString *bid = nil;
    uint32_t sz = 0;
    _NSGetExecutablePath(NULL, &sz);
    if (sz > 0) {
        char *buf = (char *)malloc(sz + 1);
        if (buf) {
            if (_NSGetExecutablePath(buf, &sz) == 0) {
                NSString *exePath = [NSString stringWithUTF8String:buf];
                NSString *appDir = [exePath stringByDeletingLastPathComponent];
                NSString *plistPath = [appDir stringByAppendingPathComponent:@"Info.plist"];
                NSDictionary *info = [NSDictionary dictionaryWithContentsOfFile:plistPath];
                NSString *hostBid = info[@"CFBundleIdentifier"];
                if ([hostBid isKindOfClass:[NSString class]] && hostBid.length > 0) {
                    bid = hostBid;
                }
            }
            free(buf);
        }
    }
    if (bid.length == 0) {
        bid = NSBundle.mainBundle.bundleIdentifier ?: @"com.quartz.launcher";
    }
    return bid;
}

// 构造符合 StikDebug/StikJIT INTEGRATION.md 规范的深链：
//   stikdebug://enable-jit?bundle-id=<id>&pid=<pid>&script-data=<base64>
// （旧版使用 script=UniversalJIT26.js 为无效参数名，StikDebug 会忽略且不加载脚本）。
static NSURL *quartz_build_stikdebug_url(NSString *bid, BOOL isIos26, BOOL stripJit26) {
    NSURLComponents *comp = [[NSURLComponents alloc] init];
    comp.scheme = @"stikdebug";
    comp.host = @"enable-jit";
    NSMutableArray<NSURLQueryItem *> *items = [NSMutableArray arrayWithObjects:
        [NSURLQueryItem queryItemWithName:@"bundle-id" value:bid],
        [NSURLQueryItem queryItemWithName:@"pid" value:[NSString stringWithFormat:@"%d", getpid()]],
        nil];
    if (isIos26 && !stripJit26) {
        NSString *b64 = quartz_sync_and_read_universal_jit26_b64();
        if (b64.length > 0) {
            [items addObject:[NSURLQueryItem queryItemWithName:@"script-data" value:b64]];
            QLOG(@"[QuartzJIT] StikDebug URL attached script-data (%lu b64 chars)", (unsigned long)b64.length);
        } else {
            [items addObject:[NSURLQueryItem queryItemWithName:@"script-name" value:@"universal.js"]];
            QLOG(@"[QuartzJIT] StikDebug URL fallback to script-name=universal.js");
        }
    }
    comp.queryItems = items;
    return comp.URL;
}

// 当用户提前在 StikDebug 打开了 JIT（CS_DEBUGGED 已置位）但未挂载 UniversalJIT26.js 时，
// 主动拉起一次 StikDebug 并携带 script-data=<base64>，等待应用切回前台后重试握手。
static BOOL quartz_request_jit26_script_reattach(int timeout_seconds) {
    const char *enablerEnv = getenv("QUARTZ_IOS_JIT_ENABLER");
    NSString *pref = enablerEnv ? [[NSString stringWithUTF8String:enablerEnv] lowercaseString] : @"auto";
    if ([pref isEqualToString:@"manual"] || [pref isEqualToString:@"trollstore"] ||
        [pref isEqualToString:@"apple-magnifier"]) {
        return NO;
    }
    const char *stripEnv = getenv("QUARTZ_IOS_STRIP_JIT26_SCRIPT");
    BOOL stripJit26 = (stripEnv && strcmp(stripEnv, "1") == 0);
    BOOL isIos26 = (NSProcessInfo.processInfo.operatingSystemVersion.majorVersion >= 26);
    if (!isIos26 || stripJit26) {
        return NO;
    }
    NSString *bid = quartz_resolve_host_bundle_id();
    NSURL *url = quartz_build_stikdebug_url(bid, YES, NO);
    if (!url) return NO;

    __block BOOL sawInactive = NO;
    __block BOOL returnedActive = NO;
    dispatch_semaphore_t sem = dispatch_semaphore_create(0);
    NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
    id obsResign = [nc addObserverForName:UIApplicationWillResignActiveNotification
                                   object:nil
                                    queue:nil
                               usingBlock:^(NSNotification *note) {
        (void)note;
        sawInactive = YES;
    }];
    id obsActive = [nc addObserverForName:UIApplicationDidBecomeActiveNotification
                                   object:nil
                                    queue:nil
                               usingBlock:^(NSNotification *note) {
        (void)note;
        if (sawInactive) {
            returnedActive = YES;
            dispatch_semaphore_signal(sem);
        }
    }];

    quartz_jit_bg_task_begin();
    BOOL ok = quartz_open_url_wait(url);
    QLOG(@"[QuartzJIT] auto-reattach StikDebug with script-data -> openURL=%d", ok);
    if (ok) {
        dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, (int64_t)timeout_seconds * NSEC_PER_SEC));
        // 回到前台后给调试器极短窗口完成 attach 稳定
        if (returnedActive) {
            usleep(1000 * 300);
        }
    }
    quartz_jit_bg_task_end();
    [nc removeObserver:obsResign];
    [nc removeObserver:obsActive];
    return ok && returnedActive;
}

int quartz_ios_ensure_jit_ready(int timeout_seconds, char *out_buf, int out_len) {
    @autoreleasepool {
        NSDate *t0 = [NSDate date];
        if (quartz_jit_enabled()) {
            quartz_write_json_out(@{ @"ready": @YES, @"waited_ms": @0,
                                     @"enabler": @"", @"deep_link_ok": @YES },
                                  out_buf, out_len);
            return 1;
        }
        // 解析真实 SpringBoard 宿主 Bundle ID：
        // 在 LiveContainer 内，NSBundle.mainBundle 被 hook 成客体 com.quartz.launcher，
        // 但 SpringBoard 实际安装的是 LiveContainer 本身；若传客体 ID 给 StikDebug/StikJIT，
        // 外部工具挂载完 JIT 后切回 SpringBoard 会失败（停留在 StikDebug 不返回应用）。
        // _NSGetExecutablePath() 始终指向真实宿主 .app 目录，读其 Info.plist 即可拿到
        // 真实的 SpringBoard CFBundleIdentifier（普通侧载/巨魔下与 mainBundle 一致）。
        NSString *bid = nil;
        {
            uint32_t sz = 0;
            _NSGetExecutablePath(NULL, &sz);
            if (sz > 0) {
                char *buf = (char *)malloc(sz + 1);
                if (buf) {
                    if (_NSGetExecutablePath(buf, &sz) == 0) {
                        NSString *exePath = [NSString stringWithUTF8String:buf];
                        NSString *appDir = [exePath stringByDeletingLastPathComponent];
                        NSString *plistPath = [appDir stringByAppendingPathComponent:@"Info.plist"];
                        NSDictionary *info = [NSDictionary dictionaryWithContentsOfFile:plistPath];
                        NSString *hostBid = info[@"CFBundleIdentifier"];
                        if ([hostBid isKindOfClass:[NSString class]] && hostBid.length > 0) {
                            bid = hostBid;
                        }
                    }
                    free(buf);
                }
            }
        }
        if (bid.length == 0) {
            bid = NSBundle.mainBundle.bundleIdentifier ?: @"com.quartz.launcher";
        }
        QLOG(@"[QuartzJIT] target bundle-id=%@ (mainBundle=%@)",
              bid, NSBundle.mainBundle.bundleIdentifier);
        const char *enablerEnv = getenv("QUARTZ_IOS_JIT_ENABLER");
        NSString *pref = enablerEnv ? [[NSString stringWithUTF8String:enablerEnv] lowercaseString] : @"auto";
        const char *stripEnv = getenv("QUARTZ_IOS_STRIP_JIT26_SCRIPT");
        BOOL stripJit26 = (stripEnv && strcmp(stripEnv, "1") == 0);
        BOOL isIos26 = (NSProcessInfo.processInfo.operatingSystemVersion.majorVersion >= 26);

        NSURL *url = nil;
        NSString *enabler = pref;
        if ([pref isEqualToString:@"auto"] || pref.length == 0) {
            if (quartz_is_trollstore_real()) {
                enabler = @"trollstore";
            } else if (@available(iOS 18.0, *)) {
                enabler = @"stikdebug";
            } else if (@available(iOS 17.4, *)) {
                enabler = @"stikjit";
            } else {
                enabler = @"sidestore";
            }
        }

        if ([enabler isEqualToString:@"trollstore"] || [enabler isEqualToString:@"apple-magnifier"]) {
            url = [NSURL URLWithString:[NSString stringWithFormat:
                @"apple-magnifier://enable-jit?bundle-id=%@", bid]];
        } else if ([enabler isEqualToString:@"stikdebug"]) {
            url = quartz_build_stikdebug_url(bid, isIos26, stripJit26);
        } else if ([enabler isEqualToString:@"stikjit"]) {
            url = [NSURL URLWithString:[NSString stringWithFormat:
                @"stikjit://enable-jit?bundle-id=%@&pid=%d", bid, getpid()]];
        } else if ([enabler isEqualToString:@"stosdebug"]) {
            url = [NSURL URLWithString:[NSString stringWithFormat:
                @"stosdebug://enable-jit?bundle-id=%@&pid=%d", bid, getpid()]];
        } else if ([enabler isEqualToString:@"jitstreamer"]) {
            url = [NSURL URLWithString:[NSString stringWithFormat:
                @"jitstreamer://enable?bundle-id=%@&pid=%d", bid, getpid()]];
        } else if ([enabler isEqualToString:@"sidestore"]) {
            url = [NSURL URLWithString:[NSString stringWithFormat:
                @"sidestore://sidejit-enable?pid=%d", getpid()]];
        } else if ([enabler isEqualToString:@"manual"]) {
            url = nil; // 手动附加调试器，不发深链直接进入有界等待
        }
        BOOL linkOk = url ? quartz_open_url_wait(url) : NO;
        QLOG(@"[QuartzJIT] enabler=%@ deep link -> %d", enabler, linkOk);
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
            QLOG(@"[QuartzMem] safe heap ceiling: jetsam limit=%dMB (avail=%dMB + footprint=%lldMB) -> %dMB",
                  limitMB, availMB, footMB, ceiling);
        } else {
            ceiling = availMB - 1200;
            QLOG(@"[QuartzMem] safe heap ceiling: available=%dMB -> %dMB (task_info unavailable)",
                  availMB, ceiling);
        }
    }
    if (ceiling <= 0) {
        ceiling = (int)(quartz_ios_physical_memory_mb() * 0.6);
        if (ceiling < 1024) ceiling = 1024;
        QLOG(@"[QuartzMem] safe heap ceiling fallback: 60%% of physical = %dMB", ceiling);
    }
    cached = ceiling;
    return ceiling;
}

/// Jetsam 任务限额自抬（memorystatus_control，MB 口径）。返回 0 = 成功；
/// 非 0 = 内核拒绝（无 com.apple.private.memorystatus 权限）。
int quartz_ios_raise_jetsam_limit(int limit_mb) {
    int rc = memorystatus_control(MEMORYSTATUS_CMD_SET_JETSAM_HIGH_WATER_MARK,
                                  getpid(), (uint32_t)limit_mb, NULL, 0);
    QLOG(@"[QuartzMem] jetsam limit -> %dMB rc=%d (memorystatus entitlement required)",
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
            @"jvm_used": @(gQuartzJvmUsed),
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
        QLOG(@"[QuartzIosBridge] crash log: %@", path);
    }
}

// 信号路径：async-signal-safe —— 只 snprintf + open/write/close（snprintf
// 为崩溃处理惯例；回溯交给系统 .ips 与 UEH 路径）。NSString/NSDateFormatter/
// 堆分配在信号上下文可能死锁或二次崩溃，一律不走。
static void quartz_crash_signal_handler(int sig) {
    const char *name = sig == SIGSEGV ? "SIGSEGV" : sig == SIGABRT ? "SIGABRT"
        : sig == SIGBUS ? "SIGBUS" : sig == SIGILL ? "SIGILL"
        : sig == SIGFPE ? "SIGFPE" : "SIGTRAP";
    if (g_quartz_crash_dir[0]) {
        char path[384];
        char line[512];
        int n = snprintf(line, sizeof(line),
            "Quartz iOS crash: %s (signal %d)\nstage: %s\n"
            "(backtrace: see system crash report .ips / UEH path)\n",
            name, sig, g_quartz_crash_stage);
        if (n > 0) {
            snprintf(path, sizeof(path), "%s/signal-crash.log", g_quartz_crash_dir);
            int fd = open(path, O_WRONLY | O_CREAT | O_APPEND, 0644);
            if (fd >= 0) {
                (void)write(fd, line, (size_t)n);
                void *frames[64];
                int nframes = backtrace(frames, 64);
                if (nframes > 0) {
                    backtrace_symbols_fd(frames, nframes, fd);
                }
                close(fd);
            }
        }
    }
    // 恢复默认处置并重抛，保留系统崩溃报告（.ips）与进程语义。
    signal(sig, SIG_DFL);
    raise(sig);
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
        NSString *dir = [docs stringByAppendingPathComponent:@"quartz-game/logs"];
        [[NSFileManager defaultManager] createDirectoryAtPath:dir
                                  withIntermediateDirectories:YES
                                                   attributes:nil
                                                        error:nil];
        strlcpy(g_quartz_crash_dir, dir.fileSystemRepresentation, sizeof(g_quartz_crash_dir));
        g_quartz_prev_ueh = NSGetUncaughtExceptionHandler();
        NSSetUncaughtExceptionHandler(quartz_crash_uncaught_handler);
        static unsigned char s_altstack_buf[65536];
        stack_t ss;
        ss.ss_sp = s_altstack_buf;
        ss.ss_size = sizeof(s_altstack_buf);
        ss.ss_flags = 0;
        (void)sigaltstack(&ss, NULL);
        struct sigaction sa;
        memset(&sa, 0, sizeof(sa));
        sa.sa_handler = quartz_crash_signal_handler;
        sigemptyset(&sa.sa_mask);
        sa.sa_flags = SA_ONSTACK | SA_RESETHAND;
        const int sigs[] = { SIGSEGV, SIGABRT, SIGBUS, SIGILL, SIGFPE, SIGTRAP };
        for (size_t i = 0; i < sizeof(sigs) / sizeof(sigs[0]); i++) {
            sigaction(sigs[i], &sa, NULL);
        }
        QLOG(@"[QuartzIosBridge] crash hooks installed (dir: %@)", dir);
    });
}

static void quartz_sunrise_atexit_handler(void) {
    if (strncmp(g_quartz_crash_stage, "sunrise", 7) == 0 && g_quartz_crash_dir[0]) {
        char path[384];
        char line[256];
        int n = snprintf(line, sizeof(line),
            "Quartz iOS atexit during stage: %s\n", g_quartz_crash_stage);
        if (n > 0) {
            snprintf(path, sizeof(path), "%s/signal-crash.log", g_quartz_crash_dir);
            int fd = open(path, O_WRONLY | O_CREAT | O_APPEND, 0644);
            if (fd >= 0) {
                (void)write(fd, line, (size_t)n);
                void *frames[32];
                int nframes = backtrace(frames, 32);
                if (nframes > 0) backtrace_symbols_fd(frames, nframes, fd);
                close(fd);
            }
        }
    }
}

void quartz_ios_install_crash_hooks(const char *stage) {
    quartz_crash_hooks_install();
    if (stage && stage[0]) {
        snprintf(g_quartz_crash_stage, sizeof(g_quartz_crash_stage), "%s", stage);
    }
    static dispatch_once_t atexitOnce;
    dispatch_once(&atexitOnce, ^{
        atexit(quartz_sunrise_atexit_handler);
    });
}

void quartz_ios_redirect_stderr(const char *path) {
    if (!path || !path[0]) return;
    int fd = open(path, O_WRONLY | O_CREAT | O_APPEND, 0644);
    if (fd >= 0) {
        dup2(fd, STDERR_FILENO);
        close(fd);
    }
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
        if (n > 0) write(lfd, line, (size_t)n);
    }
    QLOG(@"[QuartzIosBridge] stage: %s", stage);
}

// ---------------------------------------------------------------------------
// JLI_Launch 装载
// ---------------------------------------------------------------------------

extern int quartz_ios_host_launch(const char *plan_json, const char *jre_root,
                                  const char *bundle_path, const char *executable_name,
                                  char *out, int out_len);
extern int quartz_ios_host_reentry_active(void);
extern int quartz_ios_host_reentry_main(int argc, const char **argv);

// argv 构建：java + jvm_args + (-cp classpath) + main_class + game_args
static int quartz_launch_with_jli(NSString *jreRoot, NSDictionary *plan) {
    NSArray *jvmArgs = plan[@"jvm_args"] ?: @[];
    NSArray *classpath = plan[@"classpath"] ?: @[];
    NSString *mainClass = plan[@"main_class"] ?: @"";
    NSArray *gameArgs = plan[@"game_args"] ?: @[];
    NSString *workingDir = plan[@"working_dir"] ?: NSHomeDirectory();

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
    NSString *nativesDir = plan[@"natives_dir"] ?: @"";
    setenv("LD_LIBRARY_PATH", [NSString stringWithFormat:@"%@:%@:%@:%@:%@:%@",
        nativesDir, jreLib, jreLibJli, jreLibServer, jreBin, jreLib].UTF8String, 1);
    // LWJGL/Prisma dylib 的 @rpath/依赖解析；iOS 上 dyld 对 app 内路径允许。
    setenv("DYLD_LIBRARY_PATH", [NSString stringWithFormat:@"%@:%@:%@:%@:%@:%@",
        nativesDir, jreLib, jreLibJli, jreLibServer, jreBin, jreLib].UTF8String, 1);
    setenv("PATH", [NSString stringWithFormat:@"%@:/usr/bin:/bin:%@", jreBin, NSHomeDirectory()].UTF8String, 1);
    setenv("HACK_IGNORE_START_ON_FIRST_THREAD", "1", 1);
    // Prisma GLFW overlay 的 <clinit> 读 BUNDLE_PATH + "/AngelAuraAmethyst"
    // 并 System.load 主二进制；app 已按同名校验，这里补 env。
    setenv("BUNDLE_PATH", NSBundle.mainBundle.bundlePath.UTF8String, 1);
    // JVM 不吃 CWD 参数（jvmops 已把 -XX:ErrorFile 等写成绝对路径）；
    // chdir 到游戏目录供相对路径资源访问。
    chdir(workingDir.fileSystemRepresentation);
    setenv("QUARTZ_GAME_CWD", workingDir.UTF8String, 1);
    NSDictionary *extraEnv = plan[@"env"];
    if ([extraEnv isKindOfClass:[NSDictionary class]]) {
        for (id rawKey in extraEnv) {
            if (![rawKey isKindOfClass:[NSString class]]) continue;
            id rawVal = extraEnv[rawKey];
            if (![rawVal isKindOfClass:[NSString class]]) continue;
            setenv([(NSString *)rawKey UTF8String], [(NSString *)rawVal UTF8String], 1);
        }
    }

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
            QLOG(@"[QuartzIosBridge] stdout/stderr -> %@", logFile);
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
        gQuartzJliHandle = dlopen(jliPath.fileSystemRepresentation, RTLD_GLOBAL | RTLD_NOW);
        if (!gQuartzJliHandle) {
            const char *dl = dlerror();
            quartz_stage_mark(lfd, [[NSString stringWithFormat:@"FAIL: dlopen libjli: %@", dl ? [NSString stringWithUTF8String:dl] : @"(no dlerror)"] UTF8String]);
            quartz_set_last_error([NSString stringWithFormat:@"dlopen libjli 失败：%@",
                dl ? [NSString stringWithUTF8String:dl] : @"(no dlerror)"]);
            return -4;
        }
    }
    quartz_stage_mark(lfd, "dlsym: JLI_Launch");
    JLI_Launch_t jli = (JLI_Launch_t)dlsym(gQuartzJliHandle, "JLI_Launch");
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
                QLOG(@"[QuartzIosBridge] jlihook loaded: %@ (set=%d)", hookPath, hookSet != NULL);
            } else {
                const char *dl = dlerror();
                QLOG(@"[QuartzIosBridge] jlihook dlopen 失败（继续主二进制导出兜底）: %@",
                      dl ? [NSString stringWithUTF8String:dl] : @"(no dlerror)");
            }
        } else {
            QLOG(@"[QuartzIosBridge] jlihook dylib 不在包内（旧包/重签丢失？继续主二进制导出兜底）");
        }
    }

    // 安装 SDL3 dlsym 兼容钩子（Prisma Task 65/50/114：修复 MC 26.x 键盘事件丢弃、焦点位与相对鼠标同步）
    quartz_install_sdl3_dlsym_hooks();

    // --- argv 装配 ---
    NSMutableArray<NSString *> *argvList = [NSMutableArray array];
    [argvList addObject:@"java"];
    for (NSString *a in jvmArgs) { if (a.length) [argvList addObject:a]; }
    // classpath 唯一性由 quartz-core jvmops 保证（jvm_args 已含 -cp 时不重复）
    BOOL hasCp = NO;
    for (NSString *a in jvmArgs) { if ([a isEqualToString:@"-cp"] || [a hasPrefix:@"-cp="]) { hasCp = YES; break; } }
    if (!hasCp && classpath.count > 0) {
        [argvList addObject:@"-cp"];
        [argvList addObject:[classpath componentsJoinedByString:@":"]];
    }
    [argvList addObject:mainClass];
    for (NSString *a in gameArgs) { if (a.length) [argvList addObject:a]; }

    int argc = (int)argvList.count;
    const char **argv = (const char **)malloc(sizeof(char *) * argc);
    for (int i = 0; i < argc; i++) {
        argv[i] = argvList[i].UTF8String;
    }

    QLOG(@"[QuartzIosBridge] JLI_Launch argc=%d main=%@", argc, mainClass);
    gQuartzJvmUsed = YES;
    // v0.2.63：指针先于首次调用就位（apple_main 在 jli() 内部 spawn，
    // 重入 main 时 quartz_jvm_reentry_active() 必须已可读真）。
    gQuartzJliFn = jli;
    // JLI_Launch 在当前线程返回后 JVM 于独立线程继续（START_ON_FIRST_THREAD 已禁）；
    // 返回值 0=启动成功。JVM 终结语义由 exit 抑制（M-i1）管理。
    // v0.2.63 实测语义修正：出厂 libjli 的 MacOSXStartup 在 spawn apple_main 后
    // ParkEventLoop（CFRunLoop* 导入已验）—— 成功路径本调用永不返回（驻留至
    // 进程终结），仅前置失败（jvm.cfg/libjvm 缺失等）以非零返回。
    quartz_jint rc = jli(argc, argv,
                  0, NULL, 0, NULL,
                  "", "", "java", "java",
                  QUARTZ_JNI_FALSE, QUARTZ_JNI_FALSE, QUARTZ_JNI_FALSE, 0);
    free(argv);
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

/// main.mm 最顶端调用：JLI_Launch 已发起（gQuartzJliFn 就位）→ 本次 main 是
/// apple_main 重入，返回 1 并转交 quartz_jvm_reentry_main；正常 app 启动返回 0。
/// 指针只在 launch 串行路径写一次、重入线程只读 —— 无锁安全。
int quartz_jvm_reentry_active(void) {
    return quartz_ios_host_reentry_active();
}

/// apple_main 重入的二次 JLI_Launch 入口。argc/argv 为 MacOSXStartup 原样
/// 回传的 java 命令行（首遍参数可能被 CheckJvmType 剥离 -client/-server，
/// 我们不传此类参数 → 原样）。固定参数与首遍完全一致。
/// 成功路径本函数不返回（JVM 终结即进程 exit）；前置失败返回非零。
int quartz_jvm_reentry_main(int argc, char *argv[]) {
    return quartz_ios_host_reentry_main(argc, (const char **)argv);
}

// 壳层锚点（apps/shell-tauri/src-tauri/src/ios_bridge.rs）：libapp.a 同链接
// 单元普通 C 符号直连。调用它不是空转冗余 —— rustc staticlib 不捆绑零引用
// rlib 成员（v0.2.52 首跑 CI 实锤 Undefined symbols），锚点内的函数地址
// 重定位是 pojav* / 输入注入全表落地 final binary 的唯一确定性引用链
//（MC patched natives 运行时 dlopen 绑定面同样依赖本锚点）。
extern void quartz_shell_ios_bridge_anchor(void);
extern void quartz_bridge_ios_jni_keepalive(void);
extern void quartz_ios_host_appkit_install(void);

int quartz_ios_surface_create(int width, int height);
static void quartz_ios_surface_render_size(int *out_w, int *out_h);

static UIWindow *quartz_active_key_window(void);

int quartz_ios_ensure_dyldlv(char *err_buf, int err_cap) {
    @autoreleasepool {
        // 在触发 brk #0x69 握手前，若 iOS 26+/TXM 设备尚未附加调试器（CS_DEBUGGED=0），
        // 先经 quartz_ios_ensure_jit_ready 拉起 StikDebug 并携带 script-data=<UniversalJIT26.js>
        // 等待附加完成；否则 RustMC/Sunrise 等未走 Java JIT 门禁的路径会直接触发 brk 闪退。
        if (!quartz_jit_enabled() && !quartz_is_trollstore_real()) {
            BOOL isIos26 = (NSProcessInfo.processInfo.operatingSystemVersion.majorVersion >= 26);
            if (isIos26 || quartz_ios_needs_mirrored_codecache()) {
                QLOG(@"[QuartzIosBridge] ensure_dyldlv: CS_DEBUGGED=0 on iOS 26+/TXM -- requesting StikDebug + UniversalJIT26.js first");
                char jitOut[512] = {0};
                int jitOk = quartz_ios_ensure_jit_ready(120, jitOut, (int)sizeof(jitOut));
                QLOG(@"[QuartzIosBridge] ensure_dyldlv: ensure_jit_ready -> %d (%s)", jitOk, jitOut);
                if (!jitOk) {
                    NSString *full = @"DyldLVBypass 未就绪：未完成 StikDebug 附加与 UniversalJIT26.js 脚本加载（请在弹出的 StikDebug 中完成附加后返回重试）";
                    quartz_set_last_error(full);
                    if (err_buf && err_cap > 0) {
                        snprintf(err_buf, (size_t)err_cap, "%s", full.UTF8String);
                    }
                    return 2;
                }
            }
        }
        int qdlv = quartz_dyldlv_prepare();
        if (qdlv == 1 || qdlv == 2) {
            QLOG(@"[QuartzIosBridge] quartz_dyldlv_prepare returned %d -- attempting one StikDebug script-data reattach", qdlv);
            if (quartz_request_jit26_script_reattach(30)) {
                qdlv = quartz_dyldlv_prepare();
            }
        }
        if (qdlv != 0) {
            NSString *qdlvMsg = nil;
            switch (qdlv) {
                case 1:
                    qdlvMsg = @"检测到 legacy JIT 脚本：已自动写入 Universal 脚本（LiveContainer 需重启 LC / StikDebug 需重新指派 UniversalJIT26.js，已导出到 Documents）后重试";
                    break;
                case 2:
                    qdlvMsg = @"JIT26 调试器未应答 brk（未附加/已死）：请勿手动开无脚本 JIT，直接点启动让 StikDebug 自动加载 UniversalJIT26.js，或在 StikDebug 指派 Documents/UniversalJIT26.js 后重试";
                    break;
                case 3:
                    qdlvMsg = @"包内缺 UniversalJIT26(.Extension).js 资源（构建问题，请更新 IPA）";
                    break;
                default:
                    qdlvMsg = @"dyld 补丁未完成（详见启动日志 [DyldLVBypass]），请重启 app 重试";
                    break;
            }
            NSString *full = [NSString stringWithFormat:@"DyldLVBypass 未就绪(%d)：%@", qdlv, qdlvMsg];
            quartz_set_last_error(full);
            if (err_buf && err_cap > 0) {
                snprintf(err_buf, (size_t)err_cap, "%s", full.UTF8String ?: "DyldLVBypass failed");
            }
            return qdlv;
        }
        return 0;
    }
}

int quartz_ios_launch_game(const char *plan_json, const char *jre_root) {
    quartz_bridge_ios_jni_keepalive();
    quartz_ios_host_appkit_install();
    @autoreleasepool {
        quartz_shell_ios_bridge_anchor(); // 桥符号需求链收口（幂等空转，见上注）
        if (gQuartzJvmUsed) {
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
        NSDictionary *planDict = (NSDictionary *)obj;
        NSString *logPathStr = [planDict[@"log_file"] isKindOfClass:[NSString class]] ? planDict[@"log_file"] : nil;
        if (logPathStr.length > 0) {
            quartz_ios_set_log_file(logPathStr.fileSystemRepresentation);
            QLOG(@"[QuartzIosBridge] log_file bound: %@", logPathStr);
        }
        quartz_crash_hooks_install();
        // v0.2.84+：先完成 TXM/UniversalJIT26 握手 + DyldLVBypass，再建全屏黑底 Metal Surface
        //（此前先盖黑屏再握手，若提前开 JIT 未带脚本，握手阻塞期间界面停在旧画面/黑屏）。
        // 若首次握手报 1/2（常见于用户提前在 StikDebug 开了普通 JIT 未带 UniversalJIT26.js），
        // 自动携带 script-data=<base64> 拉起 StikDebug 重新挂载一次并重试握手。
        if (quartz_ios_ensure_dyldlv(NULL, 0) != 0) {
            return -1;
        }
        // 在预加载 libSDL3/libshaderc/libspirv-cross 及启动 JVM 之前安装 dlsym 钩子：
        // 1) 拦截 SDL3 输入/焦点/文本输入符号，防止渲染线程直接调 UIKit 死锁或崩溃；
        // 2) 拦截 UITextField.becomeFirstResponder，阻止 SDL 内部隐藏文本框抢占 iPadOS 27 异步键盘会话；
        // 3) 拦截 shaderc / spvc 编译与解析入口，切到 32MB 栈线程防止 JVM 1MB 栈溢出。
        quartz_install_sdl3_dlsym_hooks();
        // 预加载 *_impl.dylib（libopenal / spvc / shaderc 包装库通过 @rpath 重导出它们）
        NSString *nativesDirStr = [planDict[@"natives_dir"] isKindOfClass:[NSString class]] ? planDict[@"natives_dir"] : nil;
        if (nativesDirStr.length > 0) {
            NSArray<NSString *> *implLibs = @[
                @"libopenal_impl.dylib",
                @"libspirv-cross-c-shared.0.impl.dylib",
                @"libspirv-cross-c-shared.0.dylib",
                @"libshaderc_impl.dylib",
                @"libMoltenVK.dylib",
                @"libSDL3.dylib",
            ];
            for (NSString *libName in implLibs) {
                NSString *libPath = [nativesDirStr stringByAppendingPathComponent:libName];
                if ([[NSFileManager defaultManager] fileExistsAtPath:libPath]) {
                    void *h = dlopen(libPath.fileSystemRepresentation, RTLD_NOW | RTLD_GLOBAL);
                    QLOG(@"[QuartzIosBridge] preload %@ -> %s", libName, h ? "OK" : (dlerror() ?: "FAIL"));
                }
            }
            quartz_install_sdl_metalfx_layer_hook();
        }
        // DyldLVBypass 就绪后按屏幕像素建 CAMetalLayer 并注册给 Rust 桥，再进入 JLI。
        @autoreleasepool {
            __block CGFloat scale = 1.0;
            __block CGSize points = CGSizeZero;
            void (^readWin)(void) = ^{
                UIWindow *win = quartz_active_key_window();
                if (win && win.bounds.size.width >= 1.0 && win.bounds.size.height >= 1.0) {
                    scale = win.screen.scale ?: [UIScreen mainScreen].scale ?: 1.0;
                    points = win.bounds.size;
                } else {
                    scale = [UIScreen mainScreen].scale ?: 1.0;
                    points = [UIScreen mainScreen].bounds.size;
                }
            };
            if ([NSThread isMainThread]) readWin();
            else dispatch_sync(dispatch_get_main_queue(), readWin);
            int pw = (int)lround(points.width * scale);
            int ph = (int)lround(points.height * scale);
            if (pw < 1 || ph < 1) { pw = 1280; ph = 720; }
            int src = quartz_ios_surface_create(pw, ph);
            int rw = pw, rh = ph;
            quartz_ios_surface_render_size(&rw, &rh);
            QLOG(@"[QuartzIosBridge] pre-JLI surface create native=%dx%d render=%dx%d px (scale=%.2f) -> %d", pw, ph, rw, rh, scale, src);
            // 把 plan_json 中的 -Dglfw.windowSize=1280x720 覆写为实际渲染目标像素尺寸（启用 MetalFX 时为缩放后尺寸，
            // 与 CAMetalLayer.drawableSize 1:1 对齐），彻底避免 GL4ES/ANGLE 画面放大裁切与 MoltenVK swapchain 尺寸错配。
            NSMutableDictionary *mutPlan = [planDict mutableCopy];
            if ([mutPlan[@"jvm_args"] isKindOfClass:[NSArray class]]) {
                NSMutableArray *args = [mutPlan[@"jvm_args"] mutableCopy];
                NSString *wsArg = [NSString stringWithFormat:@"-Dglfw.windowSize=%dx%d", rw, rh];
                BOOL replaced = NO;
                for (NSUInteger i = 0; i < args.count; i++) {
                    if ([args[i] isKindOfClass:[NSString class]] &&
                        [(NSString *)args[i] hasPrefix:@"-Dglfw.windowSize="]) {
                        args[i] = wsArg;
                        replaced = YES;
                    }
                }
                if (!replaced) {
                    [args addObject:wsArg];
                }
                mutPlan[@"jvm_args"] = args;
                planDict = mutPlan;
            }
        }
        NSData *effectivePlanData = [NSJSONSerialization dataWithJSONObject:planDict options:0 error:nil];
        NSString *effectivePlanStr = effectivePlanData
            ? [[NSString alloc] initWithData:effectivePlanData encoding:NSUTF8StringEncoding]
            : nil;
        const char *effectivePlanJson = (effectivePlanStr.length > 0) ? effectivePlanStr.UTF8String : plan_json;
        BOOL hasTxm = DeviceHasTXM();
        setenv("XNU_HAS_TXM", hasTxm ? "1" : "0", 1);
        QLOG(@"[QuartzIosBridge] pre-JLI DeviceHasTXM=%d XNU_HAS_TXM=%s", hasTxm, getenv("XNU_HAS_TXM") ?: "(null)");
        gQuartzJvmUsed = YES;
        char host_err[512] = {0};
        int rc = quartz_ios_host_launch(
            effectivePlanJson,
            jre_root,
            NSBundle.mainBundle.bundlePath.UTF8String,
            NSBundle.mainBundle.executablePath.lastPathComponent.UTF8String,
            host_err, (int)sizeof(host_err));
        if (rc != 0) {
            // 启动失败时必须立即销毁全屏游戏 Metal 遮罩层，回到 WebView 显示错误日志，
            // 否则黑屏视图会永久盖在启动器上方造成黑屏卡死。
            quartz_ios_surface_dispose();
            // 若尚未进入 JLI 重入（例如 libjli dlopen 因签名/JIT 失败），允许修正后直接重试。
            if (!quartz_ios_host_reentry_active()) {
                gQuartzJvmUsed = NO;
            }
            quartz_set_last_error([NSString stringWithFormat:@"Rust host launch 失败(%d)：%s", rc, host_err]);
        }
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
extern int quartz_bridge_ios_set_surface(void *layer, void *iosurface, int width, int height);
extern void quartz_bridge_ios_clear_surface(void);
extern int quartz_bridge_ios_surface_ready(void);
extern int quartz_bridge_ios_load_renderer(const char *base_dir, const char *pack_id);
extern int quartz_bridge_ios_load_diag(char *out_buf, int out_len);
extern void quartz_bridge_send_cursor_pos(float x, float y);
extern void quartz_bridge_send_mouse_button(int button, int action, int mods);
extern void quartz_bridge_send_screen_size(int w, int h);
extern int quartz_bridge_is_grabbed(void);

// GLFW 输入动作码（Rust ios_bridge.rs 真值，桥内测试钉死；UIKit 主指映射左键）
static const int kQuartzGlfwPress = 1;
static const int kQuartzGlfwRelease = 0;
static const int kQuartzGlfwMouseButtonLeft = 0;
static const int kQuartzGlfwMouseButtonRight = 1;

// 主指/副指 identity（UITouch 指针值，仅比较不持有）
static void *gQuartzPrimaryTouchId = NULL;
static void *gQuartzSecondaryTouchId = NULL;
// 虚拟鼠标模式（默认 YES：相对拖动移动光标 + 轻点点击 + 双击拖拽；NO：直接触碰）
static BOOL gQuartzVirtualMouseEnabled = YES;
static BOOL gQuartzHwPointerActive = NO;
static BOOL gQuartzGrabbed = NO;
static CGPoint gQuartzCursorPt = {0, 0};
static BOOL gQuartzCursorInit = NO;
static CGPoint gQuartzVirtualXY = {0, 0};
static float gQuartzLookSensitivity = 1.0f;
static float gQuartzCursorSensitivity = 1.0f;
static CGPoint gQuartzDownPt = {0, 0};
static CGPoint gQuartzLastPt = {0, 0};
static BOOL gQuartzMoved = NO;
static BOOL gQuartzDoubleTapDragging = NO;
static NSTimeInterval gQuartzLastTapUpAt = 0;
// 前向声明：static 变量先于 @interface 引用该类型（create/dispose 持引用）
@class QuartzGameSurfaceView;
// 当前 GameSurfaceView（create/dispose 串行路径访问；呈现循环主线程）
static QuartzGameSurfaceView *gQuartzSurfaceView = nil;

static void quartz_load_touch_settings(void) {
    NSArray<NSString *> *paths = NSSearchPathForDirectoriesInDomains(NSDocumentDirectory, NSUserDomainMask, YES);
    NSString *docs = paths.firstObject ?: NSTemporaryDirectory();
    NSString *cfgPath = [[[[docs stringByAppendingPathComponent:@"quartz-game"]
                           stringByAppendingPathComponent:@"minecraft"]
                          stringByAppendingPathComponent:@"config"]
                         stringByAppendingPathComponent:@"quartz-settings.json"];
    NSData *data = [NSData dataWithContentsOfFile:cfgPath];
    if (!data) return;
    id obj = [NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
    if (![obj isKindOfClass:[NSDictionary class]]) return;
    NSDictionary *dict = (NSDictionary *)obj;
    if ([dict[@"virtualMouseEnabled"] isKindOfClass:[NSNumber class]]) {
        gQuartzVirtualMouseEnabled = [dict[@"virtualMouseEnabled"] boolValue];
    }
    if ([dict[@"lookSensitivity"] isKindOfClass:[NSNumber class]]) {
        float v = [dict[@"lookSensitivity"] floatValue];
        gQuartzLookSensitivity = fminf(4.0f, fmaxf(0.2f, v));
    }
    if ([dict[@"cursorSensitivity"] isKindOfClass:[NSNumber class]]) {
        float v = [dict[@"cursorSensitivity"] floatValue];
        gQuartzCursorSensitivity = fminf(4.0f, fmaxf(0.2f, v));
    }
}

// ---------------------------------------------------------------------------
// GameSurfaceView：CALayer 承载 CAMetalLayer 的全屏视图
//（Prisma GameSurfaceView 同构：CALayer + IOSurface / CAMetalLayer，§2.3）
// ---------------------------------------------------------------------------

@interface QuartzGameSurfaceView : UIView <QuartzControlsSurfaceDelegate>
@property (nonatomic, strong) CADisplayLink *displayLink;
@property (nonatomic, strong) QuartzControlsOverlay *controlsOverlay;
- (void)quartzEnsureControlsOverlayAttached;
- (void)quartzUpdateCursorVisual;
- (void)quartzWindowDidChange:(NSNotification *)note;
- (void)quartzStartDisplayLink;
- (void)quartzStopDisplayLink;
- (void)quartzOnFrameTick:(CADisplayLink *)link;
- (CGPoint)quartzPixelPointForTouch:(UITouch *)touch;
- (void)quartzAppWillResignActive:(NSNotification *)note;
- (void)quartzAppDidBecomeActive:(NSNotification *)note;
@end

static BOOL quartz_is_sdl_window(UIWindow * _Nullable w) {
    if (!w || w.hidden) return NO;
    if ([NSStringFromClass([w class]) hasPrefix:@"SDL_"]) return YES;
    UIViewController *vc = w.rootViewController;
    if (vc) {
        if ([NSStringFromClass([vc class]) hasPrefix:@"SDL_"]) return YES;
        if (vc.isViewLoaded && [NSStringFromClass([vc.view class]) hasPrefix:@"SDL_"]) return YES;
    }
    return NO;
}

static UIWindow * _Nullable quartz_find_sdl_window(void) {
    for (UIScene *scene in [UIApplication sharedApplication].connectedScenes) {
        if (![scene isKindOfClass:[UIWindowScene class]]) continue;
        UIWindowScene *ws = (UIWindowScene *)scene;
        for (UIWindow *w in ws.windows.reverseObjectEnumerator) {
            if (quartz_is_sdl_window(w)) {
                return w;
            }
        }
    }
    return nil;
}

static __weak UIWindow *gQuartzMinimizedSdlWindow = nil;

// ============================================================================
// SDL3 iOS 输入桥（参考 Prisma input_bridge_v3.m Task 53/66/82）：
//   1. 通过 _dyld_image_count + dlopen(RTLD_NOLOAD) 定位 libSDL3.dylib，避免
//      LWJGL 以 RTLD_LOCAL 加载或过早探测导致 dlsym(RTLD_DEFAULT) 永久返回 NULL。
//   2. 键盘事件同步写入 SDL_GetKeyboardState() 内部数组 + SDL_SetModState()
//      修饰键态（Prisma Task 66），并按纯函数表补齐 SDL_Keycode（Task 53）。
//   3. 鼠标移动/点击/滚轮统一按 SDL_GetWindowSize() 换算到 SDL 窗口坐标系，
//      同时维护按钮掩码，支持虚拟鼠标与第一人称相对视角。
//   4. 文本输入走静态环形缓冲区 + SDL_EVENT_TEXT_INPUT(0x303)（Task 82）。
// ============================================================================

typedef struct {
    uint32_t type;
    uint32_t reserved;
    uint64_t timestamp;
    uint32_t windowID;
    uint32_t which;
    uint32_t scancode;
    uint32_t key;
    uint16_t mod;
    uint16_t raw;
    bool down;
    bool repeat;
} QzSdlKeyboardEvent;

typedef struct {
    uint32_t type;
    uint32_t reserved;
    uint64_t timestamp;
    uint32_t windowID;
    uint32_t which;
    uint32_t state;
    float x;
    float y;
    float xrel;
    float yrel;
} QzSdlMouseMotionEvent;

typedef struct {
    uint32_t type;
    uint32_t reserved;
    uint64_t timestamp;
    uint32_t windowID;
    uint32_t which;
    uint8_t button;
    bool down;
    uint8_t clicks;
    uint8_t padding;
    float x;
    float y;
} QzSdlMouseButtonEvent;

typedef struct {
    uint32_t type;
    uint32_t reserved;
    uint64_t timestamp;
    uint32_t windowID;
    uint32_t which;
    float x;
    float y;
    uint32_t direction;
    float mouse_x;
    float mouse_y;
    int32_t integer_x;
    int32_t integer_y;
} QzSdlMouseWheelEvent;

typedef struct {
    uint32_t type;
    uint32_t reserved;
    uint64_t timestamp;
    uint32_t windowID;
    const char *text;
} QzSdlTextInputEvent;

typedef struct {
    uint32_t type;
    uint32_t reserved;
    uint64_t timestamp;
    uint32_t windowID;
    int32_t data1;
    int32_t data2;
} QzSdlWindowEvent;

typedef union {
    uint32_t type;
    QzSdlWindowEvent window;
    QzSdlKeyboardEvent key;
    QzSdlMouseMotionEvent motion;
    QzSdlMouseButtonEvent button;
    QzSdlMouseWheelEvent wheel;
    QzSdlTextInputEvent text;
    uint8_t padding[128];
} QzSdlEvent;

typedef bool (*qz_fn_SDL_PushEvent)(QzSdlEvent *);
typedef uint64_t (*qz_fn_SDL_GetTicksNS)(void);
typedef void *(*qz_fn_SDL_GetFocus)(void);
typedef void **(*qz_fn_SDL_GetWindows)(int *);
typedef uint32_t (*qz_fn_SDL_GetWindowID)(void *);
typedef bool (*qz_fn_SDL_GetWindowSize)(void *, int *, int *);
typedef bool (*qz_fn_SDL_GetWindowRelativeMouseMode)(void *);
typedef const bool *(*qz_fn_SDL_GetKeyboardState)(int *);
typedef uint16_t (*qz_fn_SDL_GetModState)(void);
typedef void (*qz_fn_SDL_SetModState)(uint16_t);
typedef void (*qz_fn_SDL_free)(void *);

static void *gQzSdlHandle = NULL;
static qz_fn_SDL_PushEvent gQzSdlPushEvent = NULL;
static qz_fn_SDL_GetTicksNS gQzSdlGetTicksNS = NULL;
static qz_fn_SDL_GetFocus gQzSdlGetKbFocus = NULL;
static qz_fn_SDL_GetFocus gQzSdlGetMsFocus = NULL;
static qz_fn_SDL_GetWindows gQzSdlGetWindows = NULL;
static qz_fn_SDL_GetWindowID gQzSdlGetWindowID = NULL;
static qz_fn_SDL_GetWindowSize gQzSdlGetWindowSize = NULL;
static qz_fn_SDL_GetWindowRelativeMouseMode gQzSdlGetRelMode = NULL;
static qz_fn_SDL_GetKeyboardState gQzSdlGetKbState = NULL;
static qz_fn_SDL_GetModState gQzSdlGetModState = NULL;
static qz_fn_SDL_SetModState gQzSdlSetModState = NULL;
static qz_fn_SDL_free gQzSdlFree = NULL;

static bool *gQzSdlKbState = NULL;
static int gQzSdlKbNumKeys = 0;
static uint16_t gQzSdlVirtualMods = 0;
static uint32_t gQzSdlMouseButtonMask = 0;

static void *(*gQzOrigDlsym)(void *, const char *) = dlsym;

static void *quartz_sdl3_dlsym(void *handle, const char *name) {
    void *sym = handle ? gQzOrigDlsym(handle, name) : NULL;
    if (!sym) sym = gQzOrigDlsym(RTLD_DEFAULT, name);
    return sym;
}

static BOOL quartz_sdl3_ensure_symbols(void) {
    if (gQzSdlPushEvent != NULL) return YES;

    void *handle = gQzSdlHandle;
    if (!handle) {
        uint32_t count = _dyld_image_count();
        for (uint32_t i = 0; i < count; i++) {
            const char *img = _dyld_get_image_name(i);
            if (!img) continue;
            if (strstr(img, "libSDL3") != NULL) {
                handle = dlopen(img, RTLD_NOLOAD | RTLD_LAZY);
                if (handle) {
                    gQzSdlHandle = handle;
                    break;
                }
            }
        }
    }

    qz_fn_SDL_PushEvent push = (qz_fn_SDL_PushEvent)quartz_sdl3_dlsym(handle, "SDL_PushEvent");
    if (!push) return NO;

    gQzSdlPushEvent = push;
    gQzSdlGetTicksNS = (qz_fn_SDL_GetTicksNS)quartz_sdl3_dlsym(handle, "SDL_GetTicksNS");
    gQzSdlGetKbFocus = (qz_fn_SDL_GetFocus)quartz_sdl3_dlsym(handle, "SDL_GetKeyboardFocus");
    gQzSdlGetMsFocus = (qz_fn_SDL_GetFocus)quartz_sdl3_dlsym(handle, "SDL_GetMouseFocus");
    gQzSdlGetWindows = (qz_fn_SDL_GetWindows)quartz_sdl3_dlsym(handle, "SDL_GetWindows");
    gQzSdlGetWindowID = (qz_fn_SDL_GetWindowID)quartz_sdl3_dlsym(handle, "SDL_GetWindowID");
    gQzSdlGetWindowSize = (qz_fn_SDL_GetWindowSize)quartz_sdl3_dlsym(handle, "SDL_GetWindowSize");
    gQzSdlGetRelMode = (qz_fn_SDL_GetWindowRelativeMouseMode)quartz_sdl3_dlsym(handle, "SDL_GetWindowRelativeMouseMode");
    gQzSdlGetKbState = (qz_fn_SDL_GetKeyboardState)quartz_sdl3_dlsym(handle, "SDL_GetKeyboardState");
    gQzSdlGetModState = (qz_fn_SDL_GetModState)quartz_sdl3_dlsym(handle, "SDL_GetModState");
    gQzSdlSetModState = (qz_fn_SDL_SetModState)quartz_sdl3_dlsym(handle, "SDL_SetModState");
    gQzSdlFree = (qz_fn_SDL_free)quartz_sdl3_dlsym(handle, "SDL_free");

    QLOG(@"[QuartzIosBridge] SDL3 input symbols resolved (handle=%p push=%p rel=%p kb=%p winSize=%p)",
         handle, (void *)gQzSdlPushEvent, (void *)gQzSdlGetRelMode,
         (void *)gQzSdlGetKbState, (void *)gQzSdlGetWindowSize);
    return YES;
}

// ---------------------------------------------------------------------------
// SDL3 dlsym 兼容钩子（移植自 Prisma sdl3_hook.m Task 65/50/110/114）
//
// 解决 MC 26.3 / 26.4 在 iOS SDL3 下“所有按键和虚拟鼠标完全无响应”的根因：
//   1. Task 65：MC SDLEventHandler.handleKeyEvent 在 minecraft.execute(lambda)
//      内延迟调用 SDL_GetWindowFromEvent(event)，此时 pollEvents 已复用缓冲区
//      → 返回 NULL → KeyboardHandler.keyPress 首行 handle==0L 直接丢弃全部按键。
//      钩住 SDL_GetWindowFromEvent，真实返回 NULL 时回落已捕获主窗口句柄。
//   2. Task 50/110：SDL_GetWindowFlags 在前台强制置 SDL_WINDOW_INPUT_FOCUS(0x200)
//      并剥离 MINIMIZED(0x40)/HIDDEN(0x4)，防止 MC 判定失焦忽略输入。
//   3. 钩住 SDL_CreateWindow / SDL_CreateWindowWithProperties 精确捕获主窗口指针，
//      并主动补发 WINDOW_FOCUS_GAINED(0x20E) + WINDOW_MOUSE_ENTER(0x20C)。
//   4. 钩住 SDL_SetWindowRelativeMouseMode 实时同步 gQzSdlRelativeMouseMode。
//   5. Task 114：SDL_StartTextInput* / SDL_StopTextInput 主线程化；SDL_InitSubSystem
//      前置禁 SDL_TOUCH_MOUSE_EVENTS=0 / SDL_MOUSE_TOUCH_EVENTS=0 防原生触摸抢占。
// ---------------------------------------------------------------------------

typedef void *(*qz_fn_SDL_CreateWindow)(const char *, int, int, uint64_t);
typedef void *(*qz_fn_SDL_CreateWindowWithProperties)(uint32_t);
typedef void (*qz_fn_SDL_DestroyWindow)(void *);
typedef void *(*qz_fn_SDL_GetWindowFromEvent)(const void *);
typedef uint64_t (*qz_fn_SDL_GetWindowFlags)(void *);
typedef bool (*qz_fn_SDL_SetWindowRelativeMouseMode)(void *, bool);
typedef bool (*qz_fn_SDL_GetWindowRelativeMouseMode)(void *);
typedef bool (*qz_fn_SDL_SetWindowMouseGrab)(void *, bool);
typedef bool (*qz_fn_SDL_GetWindowMouseGrab)(void *);
typedef bool (*qz_fn_SDL_SetWindowKeyboardGrab)(void *, bool);
typedef bool (*qz_fn_SDL_GetWindowKeyboardGrab)(void *);
typedef bool (*qz_fn_SDL_HideCursor)(void);
typedef bool (*qz_fn_SDL_ShowCursor)(void);
typedef bool (*qz_fn_SDL_CursorVisible)(void);
typedef uint32_t (*qz_fn_SDL_GetMouseState)(float *, float *);
typedef void (*qz_fn_SDL_WarpMouseInWindow)(void *, float, float);
typedef bool (*qz_fn_SDL_StartTextInput)(void *);

extern BOOL quartz_ios_has_hardware_mouse(void);
extern BOOL quartz_ios_is_pointer_capture_enabled(void);
extern BOOL quartz_ios_is_sdl_direct_input_enabled(void);
typedef bool (*qz_fn_SDL_StartTextInputWithProperties)(void *, uint32_t);
typedef bool (*qz_fn_SDL_StopTextInput)(void *);
typedef bool (*qz_fn_SDL_SetTextInputArea)(void *, const void *, int);
typedef bool (*qz_fn_SDL_ClearComposition)(void *);
typedef bool (*qz_fn_SDL_TextInputActive)(void *);
typedef bool (*qz_fn_SDL_InitSubSystem)(uint32_t);
typedef bool (*qz_fn_SDL_SetHint)(const char *, const char *);
typedef void *(*qz_fn_SDL_LoadFunction)(void *, const char *);
typedef bool (*qz_fn_SDL_GetWindowSizeInPixels)(void *, int *, int *);
typedef float (*qz_fn_SDL_GetWindowPixelDensity)(void *);
typedef bool (*qz_fn_SDL_PollEvent)(QzSdlEvent *);
typedef bool (*qz_fn_SDL_WaitEvent)(QzSdlEvent *);

static void *gQzSdlCapturedWindow = NULL;
static BOOL gQzSdlSubSystemInited = NO;
static volatile BOOL gQzSdlRelativeMouseMode = NO;
static volatile BOOL gQzSdlMouseGrab = NO;
static volatile BOOL gQzSdlKeyboardGrab = NO;
static volatile BOOL gQzSdlCursorVisible = YES;
static volatile BOOL gQzAppBackgrounded = NO;
static volatile BOOL gQzSdlTextInputActive = NO;
static void *gQzSdlSyncedWindow = NULL;
static int gQzSdlSyncedWinW = 0;
static int gQzSdlSyncedWinH = 0;
static BOOL gQzSdlSyncedAfterTouch = NO;

static qz_fn_SDL_CreateWindow gQzRealSdlCreateWindow = NULL;
static qz_fn_SDL_CreateWindowWithProperties gQzRealSdlCreateWindowWithProps = NULL;
static qz_fn_SDL_DestroyWindow gQzRealSdlDestroyWindow = NULL;
static qz_fn_SDL_GetWindowFromEvent gQzRealSdlGetWindowFromEvent = NULL;
static qz_fn_SDL_GetWindowFlags gQzRealSdlGetWindowFlags = NULL;
static qz_fn_SDL_SetWindowRelativeMouseMode gQzRealSdlSetRelMode = NULL;
static qz_fn_SDL_GetWindowRelativeMouseMode gQzRealSdlGetRelMode = NULL;
static qz_fn_SDL_SetWindowMouseGrab gQzRealSdlSetMouseGrab = NULL;
static qz_fn_SDL_GetWindowMouseGrab gQzRealSdlGetMouseGrab = NULL;
static qz_fn_SDL_SetWindowKeyboardGrab gQzRealSdlSetKbGrab = NULL;
static qz_fn_SDL_GetWindowKeyboardGrab gQzRealSdlGetKbGrab = NULL;
static qz_fn_SDL_HideCursor gQzRealSdlHideCursor = NULL;
static qz_fn_SDL_ShowCursor gQzRealSdlShowCursor = NULL;
static qz_fn_SDL_CursorVisible gQzRealSdlCursorVisible = NULL;
static qz_fn_SDL_GetMouseState gQzRealSdlGetMouseState = NULL;
static qz_fn_SDL_WarpMouseInWindow gQzRealSdlWarpMouseInWindow = NULL;
static qz_fn_SDL_StartTextInput gQzRealSdlStartTextInput = NULL;
static qz_fn_SDL_StartTextInputWithProperties gQzRealSdlStartTextInputWithProps = NULL;
static qz_fn_SDL_StopTextInput gQzRealSdlStopTextInput = NULL;
static qz_fn_SDL_InitSubSystem gQzRealSdlInitSubSystem = NULL;
static qz_fn_SDL_LoadFunction gQzRealSdlLoadFunction = NULL;
static qz_fn_SDL_GetWindowSizeInPixels gQzRealSdlGetWindowSizeInPixels = NULL;
static qz_fn_SDL_GetWindowSize gQzRealSdlGetWindowSize = NULL;
static qz_fn_SDL_GetWindowPixelDensity gQzRealSdlGetWindowPixelDensity = NULL;
static qz_fn_SDL_GetWindowPixelDensity gQzRealSdlGetWindowDisplayScale = NULL;
static qz_fn_SDL_PollEvent gQzRealSdlPollEvent = NULL;
static qz_fn_SDL_WaitEvent gQzRealSdlWaitEvent = NULL;
static BOOL gQzSdlLoggedPixelSize = NO;

static void *quartz_sdl3_primary_window(void) {
    if (gQzSdlCapturedWindow != NULL) return gQzSdlCapturedWindow;
    if (!quartz_sdl3_ensure_symbols()) return NULL;
    void *win = gQzSdlGetKbFocus ? gQzSdlGetKbFocus() : NULL;
    if (!win && gQzSdlGetMsFocus) win = gQzSdlGetMsFocus();
    if (!win && gQzSdlGetWindows) {
        int count = 0;
        void **wins = gQzSdlGetWindows(&count);
        if (wins && count > 0) win = wins[0];
        if (wins && gQzSdlFree) gQzSdlFree(wins);
    }
    return win;
}

static const uint32_t kQzSdlSynthMouseID = 0x515A0001u; // "QZ01" — distinguishes Quartz proxy events from SDL3 native UIKit/GCMouse events

static double quartz_sdl3_upscale_scale(void) {
    static double sCachedScale = -1.0;
    static uint32_t sRefreshTick = 0;
    if (sCachedScale > 0.0 && ((++sRefreshTick) & 0xFFu) != 0) {
        return sCachedScale;
    }
    const char *backend = getenv("QUARTZ_UPSCALE_BACKEND");
    BOOL active = (backend != NULL && (strcmp(backend, "metalfx") == 0 || strcmp(backend, "auto") == 0));
    if (!active) {
        sCachedScale = 1.0;
        return 1.0;
    }
    const char *scaleStr = getenv("QUARTZ_UPSCALE_SCALE");
    double scale = (scaleStr && scaleStr[0]) ? strtod(scaleStr, NULL) : 0.67;
    if (scale < 0.50) scale = 0.50;
    if (scale > 1.00) scale = 1.00;
    sCachedScale = scale;
    return scale;
}

static void quartz_sdl3_scale_dim(int *w, int *h, BOOL evenAlign) {
    double scale = quartz_sdl3_upscale_scale();
    if (scale >= 0.999) return;
    if (w && *w >= 64) {
        int sw = (int)llround((double)(*w) * scale);
        if (evenAlign) sw &= ~1;
        *w = sw >= 64 ? sw : 64;
    }
    if (h && *h >= 64) {
        int sh = (int)llround((double)(*h) * scale);
        if (evenAlign) sh &= ~1;
        *h = sh >= 64 ? sh : 64;
    }
}

// 同步 SDL3 逻辑窗口尺寸到 MC 的 Window.width / Window.height。
// MC 26.x Window.<init> 把 width/height 初始化为默认 854x480 后仅调用 SDL_GetWindowSizeInPixels
// 更新 framebufferWidth/Height，从不主动调用 SDL_GetWindowSize；除非收到 SDL_EVENT_WINDOW_RESIZED(0x206)，
// 否则 MouseHandler.getScaledXPos 会用 854x480 缩放实际按 SDL_GetWindowSize(如 1180x820) 发送的坐标，导致严重偏移。
static void quartz_sdl3_sync_window_size(BOOL force) {
    if (!quartz_sdl3_ensure_symbols() || !gQzSdlPushEvent || !gQzSdlGetWindowSize) return;
    void *win = quartz_sdl3_primary_window();
    if (!win) return;
    uint32_t wid = gQzSdlGetWindowID ? gQzSdlGetWindowID(win) : 0;
    if (wid == 0) return;
    int ww = 0, wh = 0;
    if (!gQzSdlGetWindowSize(win, &ww, &wh) || ww <= 0 || wh <= 0) return;
    quartz_sdl3_scale_dim(&ww, &wh, NO);
    if (!force && win == gQzSdlSyncedWindow && ww == gQzSdlSyncedWinW && wh == gQzSdlSyncedWinH) {
        return;
    }
    int rawW = 0, rawH = 0;
    gQzSdlGetWindowSize(win, &rawW, &rawH);
    CGFloat screenScale = [UIScreen mainScreen].scale;
    if (screenScale < 1.0) screenScale = 2.0;
    int pxW = (int)llround((double)rawW * (double)screenScale);
    int pxH = (int)llround((double)rawH * (double)screenScale);
    quartz_sdl3_scale_dim(&pxW, &pxH, YES);

    QzSdlEvent ev;
    memset(&ev, 0, sizeof(ev));
    ev.type = 0x206u; // SDL_EVENT_WINDOW_RESIZED
    ev.window.timestamp = gQzSdlGetTicksNS ? gQzSdlGetTicksNS() : 0;
    ev.window.windowID = wid;
    ev.window.data1 = (int32_t)ww;
    ev.window.data2 = (int32_t)wh;
    if (gQzSdlPushEvent(&ev)) {
        gQzSdlSyncedWindow = win;
        gQzSdlSyncedWinW = ww;
        gQzSdlSyncedWinH = wh;
        QLOG(@"[QuartzSdlHook] pushed SDL_EVENT_WINDOW_RESIZED(%dx%d, px=%dx%d, wid=%u, force=%d)",
             ww, wh, pxW, pxH, wid, force ? 1 : 0);
    }
    if (pxW >= 64 && pxH >= 64) {
        QzSdlEvent pev;
        memset(&pev, 0, sizeof(pev));
        pev.type = 0x207u; // SDL_EVENT_WINDOW_PIXEL_SIZE_CHANGED
        pev.window.timestamp = gQzSdlGetTicksNS ? gQzSdlGetTicksNS() : 0;
        pev.window.windowID = wid;
        pev.window.data1 = (int32_t)pxW;
        pev.window.data2 = (int32_t)pxH;
        gQzSdlPushEvent(&pev);
    }
}

static void quartz_sdl3_push_focus_events(void) {
    if (!quartz_sdl3_ensure_symbols() || !gQzSdlPushEvent) return;
    void *win = quartz_sdl3_primary_window();
    uint32_t wid = (win && gQzSdlGetWindowID) ? gQzSdlGetWindowID(win) : 0;
    if (wid == 0) return;
    uint32_t types[2] = { 0x20Cu, 0x20Eu }; // SDL_EVENT_WINDOW_MOUSE_ENTER, SDL_EVENT_WINDOW_FOCUS_GAINED
    for (int i = 0; i < 2; i++) {
        QzSdlEvent ev;
        memset(&ev, 0, sizeof(ev));
        ev.type = types[i];
        ev.window.timestamp = gQzSdlGetTicksNS ? gQzSdlGetTicksNS() : 0;
        ev.window.windowID = wid;
        gQzSdlPushEvent(&ev);
    }
    quartz_sdl3_sync_window_size(NO);
}

static void *qz_hook_SDL_CreateWindow(const char *title, int w, int h, uint64_t flags) {
    quartz_install_sdl_metalfx_layer_hook();
    void *win = gQzRealSdlCreateWindow ? gQzRealSdlCreateWindow(title, w, h, flags) : NULL;
    if (win) {
        gQzSdlCapturedWindow = win;
        QLOG(@"[QuartzSdlHook] captured SDL_CreateWindow=%p (%dx%d)", win, w, h);
        quartz_sdl3_push_focus_events();
    }
    return win;
}

static void *qz_hook_SDL_CreateWindowWithProperties(uint32_t props) {
    quartz_install_sdl_metalfx_layer_hook();
    void *win = gQzRealSdlCreateWindowWithProps ? gQzRealSdlCreateWindowWithProps(props) : NULL;
    if (win) {
        gQzSdlCapturedWindow = win;
        QLOG(@"[QuartzSdlHook] captured SDL_CreateWindowWithProperties=%p", win);
        quartz_sdl3_push_focus_events();
    }
    return win;
}

static void qz_hook_SDL_DestroyWindow(void *window) {
    if (window && window == gQzSdlCapturedWindow) {
        gQzSdlCapturedWindow = NULL;
    }
    if (window && window == gQzSdlSyncedWindow) {
        gQzSdlSyncedWindow = NULL;
        gQzSdlSyncedWinW = 0;
        gQzSdlSyncedWinH = 0;
        gQzSdlSyncedAfterTouch = NO;
    }
    if (gQzRealSdlDestroyWindow) gQzRealSdlDestroyWindow(window);
}

static void *qz_hook_SDL_GetWindowFromEvent(const void *event) {
    void *w = gQzRealSdlGetWindowFromEvent ? gQzRealSdlGetWindowFromEvent(event) : NULL;
    if (w == NULL) {
        w = quartz_sdl3_primary_window();
    }
    return w;
}

static uint64_t qz_hook_SDL_GetWindowFlags(void *window) {
    uint64_t f = gQzRealSdlGetWindowFlags ? gQzRealSdlGetWindowFlags(window) : 0;
    if (gQzAppBackgrounded) {
        return f & ~0x40ull & ~0x4ull;
    }
    return (f | 0x200ull) & ~0x40ull & ~0x4ull;
}

BOOL quartz_ios_is_sdl_relative_mouse_mode(void) {
    return gQzSdlRelativeMouseMode;
}

// iOS UIKit 的原生 SDL_SetWindowRelativeMouseMode 在未锁指针时会返回 false ("That operation is not supported")，
// 导致 MC 26.4 MouseHandler 反复报错且视角抓取异常；同步更新 iPadOS prefersPointerLocked。
extern void quartz_ios_reset_native_pointer_hover(void);

static bool qz_hook_SDL_SetWindowRelativeMouseMode(void *window, bool enabled) {
    gQzSdlRelativeMouseMode = enabled ? YES : NO;
    if (enabled) {
        quartz_ios_reset_native_pointer_hover();
    }
    dispatch_async(dispatch_get_main_queue(), ^{
        if (gQuartzSurfaceView) {
            gQuartzGrabbed = enabled ? YES : NO;
            [gQuartzSurfaceView.controlsOverlay setGrabbed:gQuartzGrabbed];
            [gQuartzSurfaceView quartzUpdateCursorVisual];
        }
        [[QuartzGameControllerManager shared] updatePointerLock];
    });
    if (quartz_ios_is_sdl_direct_input_enabled() && gQzRealSdlSetRelMode) {
        bool ok = gQzRealSdlSetRelMode(window, enabled);
        return ok || !enabled || quartz_ios_has_hardware_mouse();
    }
    return true;
}

static bool qz_hook_SDL_GetWindowRelativeMouseMode(void *window) {
    if (quartz_ios_is_sdl_direct_input_enabled() && gQzRealSdlGetRelMode) {
        return gQzRealSdlGetRelMode(window) || gQzSdlRelativeMouseMode;
    }
    return gQzSdlRelativeMouseMode ? true : false;
}

static bool qz_hook_SDL_SetWindowMouseGrab(void *window, bool grabbed) {
    gQzSdlMouseGrab = grabbed ? YES : NO;
    [[QuartzGameControllerManager shared] updatePointerLock];
    if (quartz_ios_is_sdl_direct_input_enabled() && gQzRealSdlSetMouseGrab) {
        bool ok = gQzRealSdlSetMouseGrab(window, grabbed);
        return ok || !grabbed || quartz_ios_has_hardware_mouse();
    }
    return true;
}

static bool qz_hook_SDL_GetWindowMouseGrab(void *window) {
    if (quartz_ios_is_sdl_direct_input_enabled() && gQzRealSdlGetMouseGrab) {
        return gQzRealSdlGetMouseGrab(window);
    }
    return gQzSdlMouseGrab ? true : false;
}

static bool qz_hook_SDL_SetWindowKeyboardGrab(void *window, bool grabbed) {
    gQzSdlKeyboardGrab = grabbed ? YES : NO;
    if (quartz_ios_is_sdl_direct_input_enabled() && gQzRealSdlSetKbGrab) {
        return gQzRealSdlSetKbGrab(window, grabbed);
    }
    return true;
}

static bool qz_hook_SDL_GetWindowKeyboardGrab(void *window) {
    if (quartz_ios_is_sdl_direct_input_enabled() && gQzRealSdlGetKbGrab) {
        return gQzRealSdlGetKbGrab(window);
    }
    return gQzSdlKeyboardGrab ? true : false;
}

static bool qz_hook_SDL_HideCursor(void) {
    gQzSdlCursorVisible = NO;
    if (quartz_ios_is_sdl_direct_input_enabled() && gQzRealSdlHideCursor) {
        return gQzRealSdlHideCursor();
    }
    return true;
}

static bool qz_hook_SDL_ShowCursor(void) {
    gQzSdlCursorVisible = YES;
    if (quartz_ios_is_sdl_direct_input_enabled() && gQzRealSdlShowCursor) {
        return gQzRealSdlShowCursor();
    }
    return true;
}

static bool qz_hook_SDL_CursorVisible(void) {
    if (quartz_ios_is_sdl_direct_input_enabled() && gQzRealSdlCursorVisible) {
        return gQzRealSdlCursorVisible();
    }
    return gQzSdlCursorVisible ? true : false;
}

static void quartz_sdl3_point_to_sdl_coords(CGPoint pt, CGSize viewBounds, float *outX, float *outY, float *outScaleX, float *outScaleY);
static CGSize quartz_active_overlay_bounds_size(void);
static void quartz_sdl3_push_mouse_motion_pt(CGPoint pt, CGFloat relPtX, CGFloat relPtY);

static uint32_t qz_hook_SDL_GetMouseState(float *x, float *y) {
    if (quartz_ios_is_sdl_direct_input_enabled() && gQzRealSdlGetMouseState) {
        uint32_t mask = gQzRealSdlGetMouseState(x, y);
        double scale = quartz_sdl3_upscale_scale();
        if (scale < 0.999) {
            if (x) *x = (float)((double)(*x) * scale);
            if (y) *y = (float)((double)(*y) * scale);
        }
        return mask;
    }
    float sx = 0.0f, sy = 0.0f;
    quartz_sdl3_point_to_sdl_coords(gQuartzCursorPt, quartz_active_overlay_bounds_size(), &sx, &sy, NULL, NULL);
    if (x) *x = sx;
    if (y) *y = sy;
    return gQzSdlMouseButtonMask;
}

static void qz_hook_SDL_WarpMouseInWindow(void *window, float x, float y) {
    if (quartz_ios_is_sdl_direct_input_enabled() && gQzRealSdlWarpMouseInWindow) {
        double scale = quartz_sdl3_upscale_scale();
        if (scale < 0.999 && scale > 0.01) {
            x = (float)((double)x / scale);
            y = (float)((double)y / scale);
        }
        gQzRealSdlWarpMouseInWindow(window, x, y);
        return;
    }
    CGSize bsz = quartz_active_overlay_bounds_size();
    int ww = 0, wh = 0;
    void *win = window ? window : quartz_sdl3_primary_window();
    if (win && gQzSdlGetWindowSize && gQzSdlGetWindowSize(win, &ww, &wh) && ww > 0 && wh > 0) {
        quartz_sdl3_scale_dim(&ww, &wh, NO);
        CGFloat ptX = (CGFloat)x * (bsz.width / (CGFloat)ww);
        CGFloat ptY = (CGFloat)y * (bsz.height / (CGFloat)wh);
        gQuartzCursorPt = CGPointMake(MIN(MAX(0.0, ptX), MAX(1.0, bsz.width)),
                                      MIN(MAX(0.0, ptY), MAX(1.0, bsz.height)));
        gQuartzCursorInit = YES;
        if (!gQzSdlRelativeMouseMode) {
            quartz_sdl3_push_mouse_motion_pt(gQuartzCursorPt, 0.0, 0.0);
        }
    }
}

// iOS 文本输入由 QuartzControlsOverlay 的隐藏 UITextField + quartz_ios_sdl3_send_text 接管。
// 此前用 dispatch_sync(main) 调 SDL_StartTextInput* 会在 MC 26.4 LanguageSelectScreen.init()
// 聚焦搜索框时与主线程/UIKit 产生死锁（且 SDL_SetTextInputArea / SDL_ClearComposition 未拦截会直接在渲染线程碰 UIKit）。
// 改为纯非阻塞状态跟踪，彻底消除打开语言/搜索框界面时渲染线程卡死。
static bool qz_hook_SDL_StartTextInput(void *window) {
    (void)window;
    gQzSdlTextInputActive = YES;
    return true;
}

static bool qz_hook_SDL_StartTextInputWithProperties(void *window, uint32_t props) {
    (void)window;
    (void)props;
    gQzSdlTextInputActive = YES;
    return true;
}

static bool qz_hook_SDL_StopTextInput(void *window) {
    (void)window;
    gQzSdlTextInputActive = NO;
    return true;
}

static bool qz_hook_SDL_SetTextInputArea(void *window, const void *rect, int cursor) {
    (void)window;
    (void)rect;
    (void)cursor;
    return true;
}

static bool qz_hook_SDL_ClearComposition(void *window) {
    (void)window;
    return true;
}

static bool qz_hook_SDL_TextInputActive(void *window) {
    (void)window;
    return gQzSdlTextInputActive ? true : false;
}

static bool qz_hook_SDL_InitSubSystem(uint32_t flags) {
    gQzSdlSubSystemInited = YES;
    if (!quartz_ios_is_sdl_direct_input_enabled()) {
        qz_fn_SDL_SetHint setHint = (qz_fn_SDL_SetHint)gQzOrigDlsym(RTLD_DEFAULT, "SDL_SetHint");
        if (setHint) {
            setHint("SDL_TOUCH_MOUSE_EVENTS", "0");
            setHint("SDL_MOUSE_TOUCH_EVENTS", "0");
        }
    }
    return gQzRealSdlInitSubSystem ? gQzRealSdlInitSubSystem(flags) : false;
}

static void *quartz_sdl3_wrap_symbol(const char *name, void *real);

// 与 QuartzMetalFXLayer.quartzScaledSizeForNative: 保持 1:1 一致，
// 防止 MC 26.x (SDL3+MoltenVK) 用原生像素尺寸建 swapchain 而 QuartzMetalFXLayer
// 返回缩放后代理纹理触发每帧 VK_ERROR_OUT_OF_DATE_KHR 无限重建黑屏。
static void quartz_sdl3_canonical_sizes(void *window, int *outWinW, int *outWinH, int *outPxW, int *outPxH) {
    int rawW = 0, rawH = 0;
    if (window && gQzSdlGetWindowSize) {
        gQzSdlGetWindowSize(window, &rawW, &rawH);
    }
    if (rawW < 64 || rawH < 64) {
        CGSize b = [UIScreen mainScreen].bounds.size;
        rawW = (int)llround(b.width);
        rawH = (int)llround(b.height);
    }
    CGFloat screenScale = [UIScreen mainScreen].scale;
    if (screenScale < 1.0) screenScale = 2.0;
    int winW = rawW, winH = rawH;
    int pxW = (int)llround((double)rawW * (double)screenScale);
    int pxH = (int)llround((double)rawH * (double)screenScale);
    quartz_sdl3_scale_dim(&winW, &winH, NO);
    quartz_sdl3_scale_dim(&pxW, &pxH, YES);
    if (outWinW) *outWinW = winW;
    if (outWinH) *outWinH = winH;
    if (outPxW) *outPxW = pxW;
    if (outPxH) *outPxH = pxH;
}

static void quartz_sdl3_rewrite_window_event(QzSdlEvent *ev) {
    if (!ev) return;
    double scale = quartz_sdl3_upscale_scale();
    if (scale >= 0.999) return;
    if (ev->type == 0x206u || ev->type == 0x207u) {
        void *win = quartz_sdl3_primary_window();
        int winW = 0, winH = 0, pxW = 0, pxH = 0;
        quartz_sdl3_canonical_sizes(win, &winW, &winH, &pxW, &pxH);
        if (ev->type == 0x206u && winW >= 64 && winH >= 64) {
            ev->window.data1 = (int32_t)winW;
            ev->window.data2 = (int32_t)winH;
        } else if (ev->type == 0x207u && pxW >= 64 && pxH >= 64) {
            ev->window.data1 = (int32_t)pxW;
            ev->window.data2 = (int32_t)pxH;
        }
    } else if (quartz_ios_is_sdl_direct_input_enabled()) {
        float sf = (float)scale;
        if (ev->type == 0x400u) { // SDL_EVENT_MOUSE_MOTION
            ev->motion.x *= sf;
            ev->motion.y *= sf;
            ev->motion.xrel *= sf;
            ev->motion.yrel *= sf;
        } else if (ev->type == 0x401u || ev->type == 0x402u) { // SDL_EVENT_MOUSE_BUTTON_DOWN / UP
            ev->button.x *= sf;
            ev->button.y *= sf;
        } else if (ev->type == 0x403u) { // SDL_EVENT_MOUSE_WHEEL
            ev->wheel.mouse_x *= sf;
            ev->wheel.mouse_y *= sf;
        }
    }
}

static bool qz_hook_SDL_GetWindowSizeInPixels(void *window, int *w, int *h) {
    bool ok = gQzRealSdlGetWindowSizeInPixels ? gQzRealSdlGetWindowSizeInPixels(window, w, h) : false;
    if (!ok) return false;
    int rawW = w ? *w : 0;
    int rawH = h ? *h : 0;
    double scale = quartz_sdl3_upscale_scale();
    if (scale < 0.999) {
        int pxW = 0, pxH = 0;
        quartz_sdl3_canonical_sizes(window, NULL, NULL, &pxW, &pxH);
        if (pxW >= 64 && pxH >= 64) {
            if (w) *w = pxW;
            if (h) *h = pxH;
        } else {
            quartz_sdl3_scale_dim(w, h, YES);
        }
    }
    if (!gQzSdlLoggedPixelSize) {
        gQzSdlLoggedPixelSize = YES;
        QLOG(@"[QuartzSdlHook] SDL_GetWindowSizeInPixels raw=%dx%d -> %dx%d",
             rawW, rawH, w ? *w : 0, h ? *h : 0);
    }
    return true;
}

// 同步缩放逻辑窗口尺寸与像素密度，避免 MC 26.x 用未缩放的 SDL_GetWindowSize(1180x820)
// 布局 UI 却绘制到 MetalFX 代理交换链(1580x1098)，导致画面放大 ~1.5x 并被裁切。
static bool qz_hook_SDL_GetWindowSize(void *window, int *w, int *h) {
    bool ok = gQzRealSdlGetWindowSize ? gQzRealSdlGetWindowSize(window, w, h) : false;
    if (!ok) return false;
    quartz_sdl3_scale_dim(w, h, NO);
    return true;
}

static float qz_hook_SDL_GetWindowPixelDensity(void *window) {
    CGFloat screenScale = [UIScreen mainScreen].scale;
    if (quartz_sdl3_upscale_scale() < 0.999 && screenScale >= 1.0) {
        return (float)screenScale;
    }
    float density = gQzRealSdlGetWindowPixelDensity ? gQzRealSdlGetWindowPixelDensity(window) : 1.0f;
    return density > 0.0f ? density : 1.0f;
}

static float qz_hook_SDL_GetWindowDisplayScale(void *window) {
    CGFloat screenScale = [UIScreen mainScreen].scale;
    if (quartz_sdl3_upscale_scale() < 0.999 && screenScale >= 1.0) {
        return (float)screenScale;
    }
    float ds = gQzRealSdlGetWindowDisplayScale ? gQzRealSdlGetWindowDisplayScale(window) : 1.0f;
    return ds > 0.0f ? ds : 1.0f;
}

static BOOL quartz_sdl3_should_drop_native_input(const QzSdlEvent *ev) {
    if (!ev || quartz_ios_is_sdl_direct_input_enabled()) return NO;
    uint32_t t = ev->type;
    // In launcher proxy mode, QuartzControlsOverlay / QuartzGameController owns all pointer & touch input
    // and tags synthetic SDL events with kQzSdlSynthMouseID. Drop SDL3's own UIKit/GCMouse mouse & finger
    // events so they never collide with Quartz deltas (eliminates SDL camera twitching/jitter).
    if (t == 0x400u) return ev->motion.which != kQzSdlSynthMouseID;
    if (t == 0x401u || t == 0x402u) return ev->button.which != kQzSdlSynthMouseID;
    if (t == 0x403u) return ev->wheel.which != kQzSdlSynthMouseID;
    if (t == 0x700u || t == 0x701u || t == 0x702u) return YES; // SDL_EVENT_FINGER_DOWN / UP / MOTION
    return NO;
}

static bool qz_hook_SDL_PollEvent(QzSdlEvent *event) {
    if (!gQzRealSdlPollEvent) return false;
    while (gQzRealSdlPollEvent(event)) {
        if (event && quartz_sdl3_should_drop_native_input(event)) {
            continue;
        }
        if (event) {
            quartz_sdl3_rewrite_window_event(event);
        }
        return true;
    }
    return false;
}

static bool qz_hook_SDL_WaitEvent(QzSdlEvent *event) {
    if (!gQzRealSdlWaitEvent) return false;
    while (gQzRealSdlWaitEvent(event)) {
        if (event && quartz_sdl3_should_drop_native_input(event)) {
            continue;
        }
        if (event) {
            quartz_sdl3_rewrite_window_event(event);
        }
        return true;
    }
    return false;
}

static void *qz_hook_SDL_LoadFunction(void *handle, const char *name) {
    void *real = gQzRealSdlLoadFunction ? gQzRealSdlLoadFunction(handle, name) : NULL;
    if (!real || !name) return real;
    return quartz_sdl3_wrap_symbol(name, real);
}

static void *quartz_sdl3_wrap_symbol(const char *name, void *real) {
    if (!name || !real) return real;
    if (strcmp(name, "SDL_CreateWindow") == 0) {
        if (!gQzRealSdlCreateWindow) gQzRealSdlCreateWindow = (qz_fn_SDL_CreateWindow)real;
        return (void *)qz_hook_SDL_CreateWindow;
    }
    if (strcmp(name, "SDL_CreateWindowWithProperties") == 0) {
        if (!gQzRealSdlCreateWindowWithProps) gQzRealSdlCreateWindowWithProps = (qz_fn_SDL_CreateWindowWithProperties)real;
        return (void *)qz_hook_SDL_CreateWindowWithProperties;
    }
    if (strcmp(name, "SDL_DestroyWindow") == 0) {
        if (!gQzRealSdlDestroyWindow) gQzRealSdlDestroyWindow = (qz_fn_SDL_DestroyWindow)real;
        return (void *)qz_hook_SDL_DestroyWindow;
    }
    if (strcmp(name, "SDL_GetWindowFromEvent") == 0) {
        if (!gQzRealSdlGetWindowFromEvent) gQzRealSdlGetWindowFromEvent = (qz_fn_SDL_GetWindowFromEvent)real;
        return (void *)qz_hook_SDL_GetWindowFromEvent;
    }
    if (strcmp(name, "SDL_GetWindowFlags") == 0) {
        if (!gQzRealSdlGetWindowFlags) gQzRealSdlGetWindowFlags = (qz_fn_SDL_GetWindowFlags)real;
        return (void *)qz_hook_SDL_GetWindowFlags;
    }
    if (strcmp(name, "SDL_SetWindowRelativeMouseMode") == 0) {
        if (!gQzRealSdlSetRelMode) gQzRealSdlSetRelMode = (qz_fn_SDL_SetWindowRelativeMouseMode)real;
        return (void *)qz_hook_SDL_SetWindowRelativeMouseMode;
    }
    if (strcmp(name, "SDL_GetWindowRelativeMouseMode") == 0) {
        if (!gQzRealSdlGetRelMode) gQzRealSdlGetRelMode = (qz_fn_SDL_GetWindowRelativeMouseMode)real;
        return (void *)qz_hook_SDL_GetWindowRelativeMouseMode;
    }
    if (strcmp(name, "SDL_SetWindowMouseGrab") == 0) {
        if (!gQzRealSdlSetMouseGrab) gQzRealSdlSetMouseGrab = (qz_fn_SDL_SetWindowMouseGrab)real;
        return (void *)qz_hook_SDL_SetWindowMouseGrab;
    }
    if (strcmp(name, "SDL_GetWindowMouseGrab") == 0) {
        if (!gQzRealSdlGetMouseGrab) gQzRealSdlGetMouseGrab = (qz_fn_SDL_GetWindowMouseGrab)real;
        return (void *)qz_hook_SDL_GetWindowMouseGrab;
    }
    if (strcmp(name, "SDL_SetWindowKeyboardGrab") == 0) {
        if (!gQzRealSdlSetKbGrab) gQzRealSdlSetKbGrab = (qz_fn_SDL_SetWindowKeyboardGrab)real;
        return (void *)qz_hook_SDL_SetWindowKeyboardGrab;
    }
    if (strcmp(name, "SDL_GetWindowKeyboardGrab") == 0) {
        if (!gQzRealSdlGetKbGrab) gQzRealSdlGetKbGrab = (qz_fn_SDL_GetWindowKeyboardGrab)real;
        return (void *)qz_hook_SDL_GetWindowKeyboardGrab;
    }
    if (strcmp(name, "SDL_HideCursor") == 0) {
        if (!gQzRealSdlHideCursor) gQzRealSdlHideCursor = (qz_fn_SDL_HideCursor)real;
        return (void *)qz_hook_SDL_HideCursor;
    }
    if (strcmp(name, "SDL_ShowCursor") == 0) {
        if (!gQzRealSdlShowCursor) gQzRealSdlShowCursor = (qz_fn_SDL_ShowCursor)real;
        return (void *)qz_hook_SDL_ShowCursor;
    }
    if (strcmp(name, "SDL_CursorVisible") == 0) {
        if (!gQzRealSdlCursorVisible) gQzRealSdlCursorVisible = (qz_fn_SDL_CursorVisible)real;
        return (void *)qz_hook_SDL_CursorVisible;
    }
    if (strcmp(name, "SDL_GetMouseState") == 0) {
        if (!gQzRealSdlGetMouseState) gQzRealSdlGetMouseState = (qz_fn_SDL_GetMouseState)real;
        return (void *)qz_hook_SDL_GetMouseState;
    }
    if (strcmp(name, "SDL_WarpMouseInWindow") == 0) {
        if (!gQzRealSdlWarpMouseInWindow) gQzRealSdlWarpMouseInWindow = (qz_fn_SDL_WarpMouseInWindow)real;
        return (void *)qz_hook_SDL_WarpMouseInWindow;
    }
    if (strcmp(name, "SDL_StartTextInput") == 0) {
        if (!gQzRealSdlStartTextInput) gQzRealSdlStartTextInput = (qz_fn_SDL_StartTextInput)real;
        return (void *)qz_hook_SDL_StartTextInput;
    }
    if (strcmp(name, "SDL_StartTextInputWithProperties") == 0) {
        if (!gQzRealSdlStartTextInputWithProps) gQzRealSdlStartTextInputWithProps = (qz_fn_SDL_StartTextInputWithProperties)real;
        return (void *)qz_hook_SDL_StartTextInputWithProperties;
    }
    if (strcmp(name, "SDL_StopTextInput") == 0) {
        if (!gQzRealSdlStopTextInput) gQzRealSdlStopTextInput = (qz_fn_SDL_StopTextInput)real;
        return (void *)qz_hook_SDL_StopTextInput;
    }
    if (strcmp(name, "SDL_SetTextInputArea") == 0) {
        return (void *)qz_hook_SDL_SetTextInputArea;
    }
    if (strcmp(name, "SDL_ClearComposition") == 0) {
        return (void *)qz_hook_SDL_ClearComposition;
    }
    if (strcmp(name, "SDL_TextInputActive") == 0) {
        return (void *)qz_hook_SDL_TextInputActive;
    }
    if (strcmp(name, "SDL_InitSubSystem") == 0) {
        if (!gQzRealSdlInitSubSystem) gQzRealSdlInitSubSystem = (qz_fn_SDL_InitSubSystem)real;
        return (void *)qz_hook_SDL_InitSubSystem;
    }
    if (strcmp(name, "SDL_GetWindowSizeInPixels") == 0) {
        if (!gQzRealSdlGetWindowSizeInPixels) gQzRealSdlGetWindowSizeInPixels = (qz_fn_SDL_GetWindowSizeInPixels)real;
        return (void *)qz_hook_SDL_GetWindowSizeInPixels;
    }
    if (strcmp(name, "SDL_GetWindowSize") == 0) {
        if (!gQzRealSdlGetWindowSize) gQzRealSdlGetWindowSize = (qz_fn_SDL_GetWindowSize)real;
        return (void *)qz_hook_SDL_GetWindowSize;
    }
    if (strcmp(name, "SDL_GetWindowPixelDensity") == 0) {
        if (!gQzRealSdlGetWindowPixelDensity) gQzRealSdlGetWindowPixelDensity = (qz_fn_SDL_GetWindowPixelDensity)real;
        return (void *)qz_hook_SDL_GetWindowPixelDensity;
    }
    if (strcmp(name, "SDL_GetWindowDisplayScale") == 0) {
        if (!gQzRealSdlGetWindowDisplayScale) gQzRealSdlGetWindowDisplayScale = (qz_fn_SDL_GetWindowPixelDensity)real;
        return (void *)qz_hook_SDL_GetWindowDisplayScale;
    }
    if (strcmp(name, "SDL_PollEvent") == 0) {
        if (!gQzRealSdlPollEvent) gQzRealSdlPollEvent = (qz_fn_SDL_PollEvent)real;
        return (void *)qz_hook_SDL_PollEvent;
    }
    if (strcmp(name, "SDL_WaitEvent") == 0) {
        if (!gQzRealSdlWaitEvent) gQzRealSdlWaitEvent = (qz_fn_SDL_WaitEvent)real;
        return (void *)qz_hook_SDL_WaitEvent;
    }
    if (strcmp(name, "SDL_LoadFunction") == 0) {
        if (!gQzRealSdlLoadFunction) gQzRealSdlLoadFunction = (qz_fn_SDL_LoadFunction)real;
        return (void *)qz_hook_SDL_LoadFunction;
    }
    return real;
}

// ---------------------------------------------------------------------------
// 32MB 栈专用线程（glslang / spirv-cross 深度递归防 JVM 1MB 栈溢出）
// ---------------------------------------------------------------------------

typedef void *(*qz_fn_shaderc_compile)(
    const void *compiler,
    const char *source_text,
    size_t source_text_size,
    int shader_kind,
    const char *input_file_name,
    const char *entry_point_name,
    const void *additional_options);
typedef int (*qz_fn_spvc_context_parse_spirv)(
    void *context,
    const uint32_t *spirv,
    size_t word_count,
    void **parsed_ir);
typedef int (*qz_fn_spvc_compiler_compile)(
    void *compiler,
    const char **source);

static qz_fn_shaderc_compile gQzRealShadercSpv = NULL;
static qz_fn_shaderc_compile gQzRealShadercAsm = NULL;
static qz_fn_shaderc_compile gQzRealShadercPre = NULL;
static qz_fn_spvc_context_parse_spirv gQzRealSpvcParse = NULL;
static qz_fn_spvc_compiler_compile gQzRealSpvcCompile = NULL;

typedef struct {
    void (*fn)(void *ctx);
    void *ctx;
} QzBigStackJob;

static pthread_mutex_t gQzBigStackCallMu = PTHREAD_MUTEX_INITIALIZER;
static pthread_mutex_t gQzBigStackStateMu = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t gQzBigStackReqCond = PTHREAD_COND_INITIALIZER;
static pthread_cond_t gQzBigStackDoneCond = PTHREAD_COND_INITIALIZER;
static pthread_t gQzBigStackThread;
static BOOL gQzBigStackReady = NO;
static BOOL gQzBigStackHasJob = NO;
static BOOL gQzBigStackDone = NO;
static QzBigStackJob gQzBigStackJob = { NULL, NULL };

static void *quartz_big_stack_worker(void *arg) {
    (void)arg;
    pthread_setname_np("quartz-shader-32m");
    pthread_mutex_lock(&gQzBigStackStateMu);
    for (;;) {
        while (!gQzBigStackHasJob) {
            pthread_cond_wait(&gQzBigStackReqCond, &gQzBigStackStateMu);
        }
        QzBigStackJob job = gQzBigStackJob;
        gQzBigStackHasJob = NO;
        pthread_mutex_unlock(&gQzBigStackStateMu);

        if (job.fn) {
            job.fn(job.ctx);
        }

        pthread_mutex_lock(&gQzBigStackStateMu);
        gQzBigStackDone = YES;
        pthread_cond_signal(&gQzBigStackDoneCond);
    }
    return NULL;
}

static BOOL quartz_big_stack_ensure_worker(void) {
    if (gQzBigStackReady) return YES;
    pthread_attr_t attr;
    if (pthread_attr_init(&attr) != 0) return NO;
    (void)pthread_attr_setstacksize(&attr, 32u * 1024u * 1024u);
    int rc = pthread_create(&gQzBigStackThread, &attr, quartz_big_stack_worker, NULL);
    pthread_attr_destroy(&attr);
    if (rc == 0) {
        gQzBigStackReady = YES;
        QLOG(@"[QuartzStackHook] spawned 32MB-stack worker thread for shaderc/spvc");
        return YES;
    }
    QLOG(@"[QuartzStackHook] failed to spawn 32MB-stack worker thread (rc=%d)", rc);
    return NO;
}

static void quartz_run_on_32mb_stack(void (*fn)(void *), void *ctx) {
    if (!fn) return;
    if (gQzBigStackReady && pthread_equal(pthread_self(), gQzBigStackThread)) {
        fn(ctx);
        return;
    }
    pthread_mutex_lock(&gQzBigStackCallMu);
    if (!quartz_big_stack_ensure_worker()) {
        pthread_mutex_unlock(&gQzBigStackCallMu);
        fn(ctx);
        return;
    }
    pthread_mutex_lock(&gQzBigStackStateMu);
    gQzBigStackJob.fn = fn;
    gQzBigStackJob.ctx = ctx;
    gQzBigStackDone = NO;
    gQzBigStackHasJob = YES;
    pthread_cond_signal(&gQzBigStackReqCond);
    while (!gQzBigStackDone) {
        pthread_cond_wait(&gQzBigStackDoneCond, &gQzBigStackStateMu);
    }
    pthread_mutex_unlock(&gQzBigStackStateMu);
    pthread_mutex_unlock(&gQzBigStackCallMu);
}

typedef struct {
    qz_fn_shaderc_compile real;
    const void *compiler;
    const char *source_text;
    size_t source_text_size;
    int shader_kind;
    const char *input_file_name;
    const char *entry_point_name;
    const void *additional_options;
    void *result;
} QzShadercCallCtx;

static void quartz_shaderc_call_trampoline(void *p) {
    QzShadercCallCtx *c = (QzShadercCallCtx *)p;
    c->result = c->real ? c->real(
        c->compiler, c->source_text, c->source_text_size, c->shader_kind,
        c->input_file_name, c->entry_point_name, c->additional_options) : NULL;
}

static void *qz_hook_shaderc_compile_into_spv(
    const void *compiler, const char *source_text, size_t source_text_size,
    int shader_kind, const char *input_file_name, const char *entry_point_name,
    const void *additional_options) {
    QzShadercCallCtx ctx = {
        gQzRealShadercSpv, compiler, source_text, source_text_size,
        shader_kind, input_file_name, entry_point_name, additional_options, NULL
    };
    quartz_run_on_32mb_stack(quartz_shaderc_call_trampoline, &ctx);
    return ctx.result;
}

static void *qz_hook_shaderc_compile_into_spv_assembly(
    const void *compiler, const char *source_text, size_t source_text_size,
    int shader_kind, const char *input_file_name, const char *entry_point_name,
    const void *additional_options) {
    QzShadercCallCtx ctx = {
        gQzRealShadercAsm, compiler, source_text, source_text_size,
        shader_kind, input_file_name, entry_point_name, additional_options, NULL
    };
    quartz_run_on_32mb_stack(quartz_shaderc_call_trampoline, &ctx);
    return ctx.result;
}

static void *qz_hook_shaderc_compile_into_preprocessed_text(
    const void *compiler, const char *source_text, size_t source_text_size,
    int shader_kind, const char *input_file_name, const char *entry_point_name,
    const void *additional_options) {
    QzShadercCallCtx ctx = {
        gQzRealShadercPre, compiler, source_text, source_text_size,
        shader_kind, input_file_name, entry_point_name, additional_options, NULL
    };
    quartz_run_on_32mb_stack(quartz_shaderc_call_trampoline, &ctx);
    return ctx.result;
}

typedef struct {
    qz_fn_spvc_context_parse_spirv real;
    void *context;
    const uint32_t *spirv;
    size_t word_count;
    void **parsed_ir;
    int result;
} QzSpvcParseCtx;

static void quartz_spvc_parse_trampoline(void *p) {
    QzSpvcParseCtx *c = (QzSpvcParseCtx *)p;
    c->result = c->real ? c->real(c->context, c->spirv, c->word_count, c->parsed_ir) : -1;
}

static int qz_hook_spvc_context_parse_spirv(
    void *context, const uint32_t *spirv, size_t word_count, void **parsed_ir) {
    QzSpvcParseCtx ctx = { gQzRealSpvcParse, context, spirv, word_count, parsed_ir, -1 };
    quartz_run_on_32mb_stack(quartz_spvc_parse_trampoline, &ctx);
    return ctx.result;
}

typedef struct {
    qz_fn_spvc_compiler_compile real;
    void *compiler;
    const char **source;
    int result;
} QzSpvcCompileCtx;

static void quartz_spvc_compile_trampoline(void *p) {
    QzSpvcCompileCtx *c = (QzSpvcCompileCtx *)p;
    c->result = c->real ? c->real(c->compiler, c->source) : -1;
}

static int qz_hook_spvc_compiler_compile(void *compiler, const char **source) {
    QzSpvcCompileCtx ctx = { gQzRealSpvcCompile, compiler, source, -1 };
    quartz_run_on_32mb_stack(quartz_spvc_compile_trampoline, &ctx);
    return ctx.result;
}

static void *quartz_shader_wrap_symbol(const char *name, void *real) {
    if (!name || !real) return real;
    if (strcmp(name, "shaderc_compile_into_spv") == 0) {
        if (!gQzRealShadercSpv) {
            gQzRealShadercSpv = (qz_fn_shaderc_compile)real;
            QLOG(@"[QuartzStackHook] dlsym intercepted: shaderc_compile_into_spv -> 32MB-stack wrapper");
        }
        return (void *)qz_hook_shaderc_compile_into_spv;
    }
    if (strcmp(name, "shaderc_compile_into_spv_assembly") == 0) {
        if (!gQzRealShadercAsm) {
            gQzRealShadercAsm = (qz_fn_shaderc_compile)real;
            QLOG(@"[QuartzStackHook] dlsym intercepted: shaderc_compile_into_spv_assembly -> 32MB-stack wrapper");
        }
        return (void *)qz_hook_shaderc_compile_into_spv_assembly;
    }
    if (strcmp(name, "shaderc_compile_into_preprocessed_text") == 0) {
        if (!gQzRealShadercPre) {
            gQzRealShadercPre = (qz_fn_shaderc_compile)real;
            QLOG(@"[QuartzStackHook] dlsym intercepted: shaderc_compile_into_preprocessed_text -> 32MB-stack wrapper");
        }
        return (void *)qz_hook_shaderc_compile_into_preprocessed_text;
    }
    if (strcmp(name, "spvc_context_parse_spirv") == 0) {
        if (!gQzRealSpvcParse) {
            gQzRealSpvcParse = (qz_fn_spvc_context_parse_spirv)real;
            QLOG(@"[QuartzStackHook] dlsym intercepted: spvc_context_parse_spirv -> 32MB-stack wrapper");
        }
        return (void *)qz_hook_spvc_context_parse_spirv;
    }
    if (strcmp(name, "spvc_compiler_compile") == 0) {
        if (!gQzRealSpvcCompile) {
            gQzRealSpvcCompile = (qz_fn_spvc_compiler_compile)real;
            QLOG(@"[QuartzStackHook] dlsym intercepted: spvc_compiler_compile -> 32MB-stack wrapper");
        }
        return (void *)qz_hook_spvc_compiler_compile;
    }
    return real;
}

static void *quartz_hooked_dlsym(void *handle, const char *name) {
    void *real = gQzOrigDlsym(handle, name);
    if (!real || !name) return real;
    if (strncmp(name, "SDL_", 4) == 0) {
        return quartz_sdl3_wrap_symbol(name, real);
    }
    if (strncmp(name, "shaderc_", 8) == 0 || strncmp(name, "spvc_", 5) == 0) {
        return quartz_shader_wrap_symbol(name, real);
    }
    return real;
}

static BOOL quartz_patch_pointer_slot(void **slot, void *replacement) {
    if (!slot || *slot == replacement) return NO;
    vm_address_t page = (vm_address_t)((uintptr_t)slot & ~(vm_page_size - 1));
    kern_return_t kr = vm_protect(mach_task_self(), page, vm_page_size, FALSE,
                                  VM_PROT_READ | VM_PROT_WRITE);
    if (kr != KERN_SUCCESS) {
        kr = vm_protect(mach_task_self(), page, vm_page_size, FALSE,
                        VM_PROT_READ | VM_PROT_WRITE | VM_PROT_COPY);
    }
    if (kr == KERN_SUCCESS) {
        *slot = replacement;
        return YES;
    }
    return NO;
}

static uint32_t quartz_rebind_dlsym_direct_section(const struct section_64 *section,
                                                   intptr_t slide) {
    void **bindings = (void **)((uintptr_t)slide + section->addr);
    uint64_t count = section->size / sizeof(void *);
    void *target = (void *)gQzOrigDlsym;
    uint32_t patched = 0;
    for (uint64_t i = 0; i < count; i++) {
        if (bindings[i] == target) {
            if (quartz_patch_pointer_slot(&bindings[i], (void *)quartz_hooked_dlsym)) {
                patched++;
            }
        }
    }
    return patched;
}

static uint32_t quartz_rebind_dlsym_section(const struct section_64 *section,
                                            intptr_t slide,
                                            const struct nlist_64 *symtab,
                                            const char *strtab,
                                            const uint32_t *indirect_symtab) {
    uint32_t *indirect_symbol_indices = (uint32_t *)(indirect_symtab + section->reserved1);
    void **indirect_symbol_bindings = (void **)((uintptr_t)slide + section->addr);
    uint64_t count = section->size / sizeof(void *);
    uint32_t patched = 0;
    for (uint64_t i = 0; i < count; i++) {
        uint32_t symtab_index = indirect_symbol_indices[i];
        if (symtab_index == INDIRECT_SYMBOL_ABS ||
            symtab_index == INDIRECT_SYMBOL_LOCAL ||
            symtab_index == (INDIRECT_SYMBOL_LOCAL | INDIRECT_SYMBOL_ABS)) {
            continue;
        }
        uint32_t strtab_offset = symtab[symtab_index].n_un.n_strx;
        const char *symbol_name = strtab + strtab_offset;
        if (symbol_name[0] == '_' && strcmp(symbol_name + 1, "dlsym") == 0) {
            if (quartz_patch_pointer_slot(&indirect_symbol_bindings[i], (void *)quartz_hooked_dlsym)) {
                patched++;
            }
        }
    }
    return patched;
}

static void quartz_dyld_image_added_cb(const struct mach_header *header, intptr_t slide) {
    if (!header || header->magic != MH_MAGIC_64) return;
    Dl_info selfInfo;
    if (dladdr((const void *)&quartz_hooked_dlsym, &selfInfo) != 0 && selfInfo.dli_fbase == (const void *)header) {
        return;
    }
    Dl_info info;
    if (dladdr(header, &info) == 0 || !info.dli_fname) return;
    // 跳过系统库与 dyld shared cache，仅重绑定 JRE / LWJGL / SDL / shaderc / spvc 动态库
    if (strncmp(info.dli_fname, "/System/", 8) == 0 ||
        strncmp(info.dli_fname, "/usr/lib/", 9) == 0) {
        return;
    }
    const struct segment_command_64 *linkedit_seg = NULL;
    const struct symtab_command *symtab_cmd = NULL;
    const struct dysymtab_command *dysymtab_cmd = NULL;

    uintptr_t cur = (uintptr_t)header + sizeof(struct mach_header_64);
    for (uint32_t i = 0; i < header->ncmds; i++) {
        const struct load_command *cmd = (const struct load_command *)cur;
        if (cmd->cmd == LC_SEGMENT_64) {
            const struct segment_command_64 *seg = (const struct segment_command_64 *)cur;
            if (strcmp(seg->segname, SEG_LINKEDIT) == 0) {
                linkedit_seg = seg;
            }
        } else if (cmd->cmd == LC_SYMTAB) {
            symtab_cmd = (const struct symtab_command *)cur;
        } else if (cmd->cmd == LC_DYSYMTAB) {
            dysymtab_cmd = (const struct dysymtab_command *)cur;
        }
        cur += cmd->cmdsize;
    }

    BOOL hasIndirect = (linkedit_seg && symtab_cmd && dysymtab_cmd && dysymtab_cmd->nindirectsyms > 0);
    const struct nlist_64 *symtab = NULL;
    const char *strtab = NULL;
    const uint32_t *indirect_symtab = NULL;
    if (hasIndirect) {
        uintptr_t linkedit_base = (uintptr_t)slide + linkedit_seg->vmaddr - linkedit_seg->fileoff;
        symtab = (const struct nlist_64 *)(linkedit_base + symtab_cmd->symoff);
        strtab = (const char *)(linkedit_base + symtab_cmd->stroff);
        indirect_symtab = (const uint32_t *)(linkedit_base + dysymtab_cmd->indirectsymoff);
    }

    uint32_t totalPatched = 0;
    cur = (uintptr_t)header + sizeof(struct mach_header_64);
    for (uint32_t i = 0; i < header->ncmds; i++) {
        const struct load_command *cmd = (const struct load_command *)cur;
        if (cmd->cmd == LC_SEGMENT_64) {
            const struct segment_command_64 *seg = (const struct segment_command_64 *)cur;
            if (strcmp(seg->segname, SEG_DATA) == 0 ||
                strcmp(seg->segname, "__DATA_CONST") == 0) {
                const struct section_64 *sections =
                    (const struct section_64 *)(cur + sizeof(struct segment_command_64));
                for (uint32_t j = 0; j < seg->nsects; j++) {
                    uint32_t stype = sections[j].flags & SECTION_TYPE;
                    if (stype == S_LAZY_SYMBOL_POINTERS || stype == S_NON_LAZY_SYMBOL_POINTERS) {
                        // 1) 直接匹配已由 LC_DYLD_CHAINED_FIXUPS 解析的 __got 指针（现代 arm64 dylib nindirectsyms==0）
                        totalPatched += quartz_rebind_dlsym_direct_section(&sections[j], slide);
                        // 2) 兼容传统 indirect symbol table（未解析的 lazy stub）
                        if (hasIndirect) {
                            totalPatched += quartz_rebind_dlsym_section(
                                &sections[j], slide, symtab, strtab, indirect_symtab);
                        }
                    }
                }
            }
        }
        cur += cmd->cmdsize;
    }
    if (totalPatched > 0) {
        const char *slash = strrchr(info.dli_fname, '/');
        const char *base = slash ? (slash + 1) : info.dli_fname;
        QLOG(@"[QuartzSdlHook] rebound _dlsym in %s (%u slot(s))", base, totalPatched);
    }
}

// 阻止 SDL_uikitview* / SDL_uikitwindow 层级内的隐藏 UITextField 抢占 iPadOS 27 异步键盘会话（Prisma Task254）
static BOOL (*gQzOrigTextFieldBecomeFirstResponder)(id, SEL) = NULL;
static uint32_t gQzBlockedSdlTextFieldCount = 0;

static BOOL quartz_swizzled_textField_becomeFirstResponder(id self, SEL _cmd) {
    if ([self isKindOfClass:[UIView class]]) {
        UIView *v = ((UIView *)self).superview;
        while (v) {
            const char *clsName = object_getClassName(v);
            if (clsName && strncmp(clsName, "SDL_uikit", 9) == 0) {
                gQzBlockedSdlTextFieldCount++;
                if (gQzBlockedSdlTextFieldCount <= 5) {
                    QLOG(@"[QuartzSdlHook] blocked SDL-internal UITextField.becomeFirstResponder #%u (parent=%s)",
                         gQzBlockedSdlTextFieldCount, clsName);
                }
                return NO;
            }
            v = v.superview;
        }
    }
    return gQzOrigTextFieldBecomeFirstResponder ? gQzOrigTextFieldBecomeFirstResponder(self, _cmd) : NO;
}

static void quartz_install_sdl_textfield_guard(void) {
    Method m = class_getInstanceMethod([UITextField class], @selector(becomeFirstResponder));
    if (!m) return;
    IMP orig = method_setImplementation(m, (IMP)quartz_swizzled_textField_becomeFirstResponder);
    gQzOrigTextFieldBecomeFirstResponder = (BOOL (*)(id, SEL))orig;
    QLOG(@"[QuartzSdlHook] UITextField.becomeFirstResponder guard installed for SDL_uikit* hierarchy");
}

// 让 SDL3 (MC 26.3 / 26.4+ MoltenVK) 的 SDL_uikitmetalview 使用 QuartzMetalFXLayer，
// 使 MetalFX 超分与帧生成覆盖所有渲染器（GL4ES/ANGLE + Sunrise wgpu + SDL3/MoltenVK）。
// 当超分关闭时 QuartzMetalFXLayer 自动直通原生 CAMetalLayer，零开销。
static Class quartz_swizzled_sdl_metal_layerClass(id self, SEL _cmd) {
    (void)self;
    (void)_cmd;
    return [QuartzMetalFXLayer class];
}

static void quartz_install_sdl_metalfx_layer_hook(void) {
    static BOOL sInstalled = NO;
    if (sInstalled) return;
    Class sdlMetalCls = NSClassFromString(@"SDL_uikitmetalview");
    if (!sdlMetalCls) return;
    Class metaCls = object_getClass(sdlMetalCls);
    Method m = class_getClassMethod(sdlMetalCls, @selector(layerClass));
    if (m) {
        method_setImplementation(m, (IMP)quartz_swizzled_sdl_metal_layerClass);
        sInstalled = YES;
        QLOG(@"[QuartzMetalFX] swizzled +[SDL_uikitmetalview layerClass] -> QuartzMetalFXLayer");
    } else if (metaCls) {
        class_addMethod(metaCls, @selector(layerClass), (IMP)quartz_swizzled_sdl_metal_layerClass, "#@:");
        sInstalled = YES;
        QLOG(@"[QuartzMetalFX] added +[SDL_uikitmetalview layerClass] -> QuartzMetalFXLayer");
    }
}

static void quartz_install_sdl3_dlsym_hooks(void) {
    static dispatch_once_t sHookOnce;
    dispatch_once(&sHookOnce, ^{
        quartz_install_sdl_textfield_guard();
        _dyld_register_func_for_add_image(quartz_dyld_image_added_cb);
        QLOG(@"[QuartzSdlHook] installed Mach-O dlsym hooks for SDL3 + shaderc/spvc 32MB-stack");
    });
}

static uint32_t quartz_sdl3_primary_window_id(void) {
    void *win = quartz_sdl3_primary_window();
    return (win && gQzSdlGetWindowID) ? gQzSdlGetWindowID(win) : 0;
}

static void quartz_sdl3_point_to_sdl_coords(CGPoint pt, CGSize viewBounds, float *outX, float *outY, float *outScaleX, float *outScaleY) {
    CGFloat bw = MAX(1.0, viewBounds.width);
    CGFloat bh = MAX(1.0, viewBounds.height);
    float sx = 1.0f;
    float sy = 1.0f;
    void *win = quartz_sdl3_primary_window();
    if (win && gQzSdlGetWindowSize) {
        if (!gQzSdlSyncedAfterTouch) {
            quartz_sdl3_sync_window_size(YES);
            gQzSdlSyncedAfterTouch = YES;
        } else {
            quartz_sdl3_sync_window_size(NO);
        }
        int ww = 0, wh = 0;
        if (gQzSdlGetWindowSize(win, &ww, &wh) && ww > 0 && wh > 0) {
            quartz_sdl3_scale_dim(&ww, &wh, NO);
            sx = (float)((double)ww / (double)bw);
            sy = (float)((double)wh / (double)bh);
        }
    }
    if (outX) *outX = (float)(pt.x * sx);
    if (outY) *outY = (float)(pt.y * sy);
    if (outScaleX) *outScaleX = sx;
    if (outScaleY) *outScaleY = sy;
}

static CGSize quartz_active_overlay_bounds_size(void) {
    UIWindow *sdlWin = quartz_find_sdl_window();
    if (sdlWin) return sdlWin.bounds.size;
    if (gQuartzSurfaceView) return gQuartzSurfaceView.bounds.size;
    return [UIScreen mainScreen].bounds.size;
}

static BOOL quartz_sdl3_push_event(QzSdlEvent *ev) {
    if (!quartz_sdl3_ensure_symbols() || !gQzSdlPushEvent) return NO;
    if (ev->key.timestamp == 0 && gQzSdlGetTicksNS) {
        ev->key.timestamp = gQzSdlGetTicksNS();
    }
    return gQzSdlPushEvent(ev) ? YES : NO;
}

static CFTimeInterval gQuartzLastNativeHoverTs = 0.0;
static BOOL gQuartzPrimaryTouchIsIndirect = NO;

void quartz_ios_reset_native_pointer_hover(void) {
    gQuartzLastNativeHoverTs = 0.0;
}

BOOL quartz_ios_sdl3_is_active(void) {
    return (gQzSdlCapturedWindow != NULL) || (quartz_find_sdl_window() != nil);
}

BOOL quartz_ios_is_sdl3_expected(void) {
    if (gQzSdlCapturedWindow != NULL || gQzSdlSubSystemInited || quartz_find_sdl_window() != nil) return YES;
    const char *env = getenv("QUARTZ_USE_SDL3");
    return (env != NULL && strcmp(env, "1") == 0);
}

BOOL quartz_ios_is_native_pointer_hovering(void) {
    if (gQuartzGrabbed || gQuartzLastNativeHoverTs <= 0.0) return NO;
    return (CACurrentMediaTime() - gQuartzLastNativeHoverTs) < 0.15;
}

static BOOL quartz_sdl3_is_relative_mouse_mode(void) {
    if (gQzSdlRelativeMouseMode) return YES;
    void *win = quartz_sdl3_primary_window();
    return (win && gQzSdlGetRelMode) ? (gQzSdlGetRelMode(win) ? YES : NO) : NO;
}

static uint32_t quartz_glfw_to_sdl_scancode(int glfw) {
    if (glfw >= 65 && glfw <= 90) return (uint32_t)(4 + (glfw - 65));      // A-Z
    if (glfw >= 49 && glfw <= 57) return (uint32_t)(30 + (glfw - 49));     // 1-9
    if (glfw == 48) return 39;                                             // 0
    if (glfw >= 290 && glfw <= 301) return (uint32_t)(58 + (glfw - 290));  // F1-F12
    switch (glfw) {
        case 257: return 40;  // Enter
        case 256: return 41;  // Escape
        case 259: return 42;  // Backspace
        case 258: return 43;  // Tab
        case 32:  return 44;  // Space
        case 45:  return 45;  // Minus
        case 61:  return 46;  // Equal
        case 91:  return 47;  // Left Bracket
        case 93:  return 48;  // Right Bracket
        case 92:  return 49;  // Backslash
        case 59:  return 51;  // Semicolon
        case 39:  return 52;  // Apostrophe
        case 96:  return 53;  // Grave
        case 44:  return 54;  // Comma
        case 46:  return 55;  // Period
        case 47:  return 56;  // Slash
        case 260: return 73;  // Insert
        case 268: return 74;  // Home
        case 266: return 75;  // PageUp
        case 261: return 76;  // Delete
        case 269: return 77;  // End
        case 267: return 78;  // PageDown
        case 280: return 57;  // CapsLock
        case 281: return 71;  // ScrollLock
        case 282: return 83;  // NumLock
        case 283: return 70;  // PrintScreen
        case 284: return 72;  // Pause
        case 320: return 98;  // KP 0
        case 321: return 89;  // KP 1
        case 322: return 90;  // KP 2
        case 323: return 91;  // KP 3
        case 324: return 92;  // KP 4
        case 325: return 93;  // KP 5
        case 326: return 94;  // KP 6
        case 327: return 95;  // KP 7
        case 328: return 96;  // KP 8
        case 329: return 97;  // KP 9
        case 330: return 99;  // KP Decimal
        case 331: return 84;  // KP Divide
        case 332: return 85;  // KP Multiply
        case 333: return 86;  // KP Subtract
        case 334: return 87;  // KP Add
        case 335: return 88;  // KP Enter
        case 336: return 103; // KP Equal
        case 262: return 79;  // Right
        case 263: return 80;  // Left
        case 264: return 81;  // Down
        case 265: return 82;  // Up
        case 341: return 224; // LControl
        case 340: return 225; // LShift
        case 342: return 226; // LAlt
        case 343: return 227; // LSuper
        case 345: return 228; // RControl
        case 344: return 229; // RShift
        case 346: return 230; // RAlt
        case 347: return 231; // RSuper
        default:  return 0;
    }
}

static uint32_t quartz_sdl3_keycode_from_scancode(uint32_t sc) {
    if (sc >= 4 && sc <= 29)  return (uint32_t)('a' + (sc - 4));
    if (sc >= 30 && sc <= 38) return (uint32_t)('1' + (sc - 30));
    if (sc == 39)             return (uint32_t)'0';
    switch (sc) {
        case 40: return 0x0D; // Return
        case 41: return 0x1B; // Escape
        case 42: return 0x08; // Backspace
        case 43: return 0x09; // Tab
        case 44: return 0x20; // Space
        case 45: return 0x2D; // '-'
        case 46: return 0x3D; // '='
        case 47: return 0x5B; // '['
        case 48: return 0x5D; // ']'
        case 49: return 0x5C; // '\\'
        case 51: return 0x3B; // ';'
        case 52: return 0x27; // '\''
        case 53: return 0x60; // '`'
        case 54: return 0x2C; // ','
        case 55: return 0x2E; // '.'
        case 56: return 0x2F; // '/'
        default: return sc | 0x40000000u;
    }
}

#define QZ_SDL_KMOD_LSHIFT 0x0001u
#define QZ_SDL_KMOD_RSHIFT 0x0002u
#define QZ_SDL_KMOD_LCTRL  0x0040u
#define QZ_SDL_KMOD_RCTRL  0x0080u
#define QZ_SDL_KMOD_LALT   0x0100u
#define QZ_SDL_KMOD_RALT   0x0200u
#define QZ_SDL_KMOD_LGUI   0x0400u
#define QZ_SDL_KMOD_RGUI   0x0800u
#define QZ_SDL_KMOD_MANAGED (0x0003u | 0x00C0u | 0x0300u | 0x0C00u)

static void quartz_sdl3_sync_kb_state(uint32_t sc, bool down) {
    if (gQzSdlKbState == NULL && gQzSdlGetKbState != NULL) {
        int n = 0;
        gQzSdlKbState = (bool *)gQzSdlGetKbState(&n);
        gQzSdlKbNumKeys = n;
    }
    if (gQzSdlKbState != NULL && sc > 0 && (int)sc < gQzSdlKbNumKeys) {
        gQzSdlKbState[sc] = down;
    }
    uint16_t bit = 0;
    switch (sc) {
        case 225: bit = QZ_SDL_KMOD_LSHIFT; break;
        case 229: bit = QZ_SDL_KMOD_RSHIFT; break;
        case 224: bit = QZ_SDL_KMOD_LCTRL;  break;
        case 228: bit = QZ_SDL_KMOD_RCTRL;  break;
        case 226: bit = QZ_SDL_KMOD_LALT;   break;
        case 230: bit = QZ_SDL_KMOD_RALT;   break;
        case 227: bit = QZ_SDL_KMOD_LGUI;   break;
        case 231: bit = QZ_SDL_KMOD_RGUI;   break;
        default: break;
    }
    if (bit) {
        if (down) gQzSdlVirtualMods |= bit;
        else gQzSdlVirtualMods &= (uint16_t)~bit;
        if (gQzSdlGetModState && gQzSdlSetModState) {
            uint16_t real = gQzSdlGetModState();
            uint16_t merged = (uint16_t)((real & ~QZ_SDL_KMOD_MANAGED) | gQzSdlVirtualMods);
            gQzSdlSetModState(merged);
        }
    }
}

void quartz_ios_sdl3_send_key(int glfwKey, int action) {
    if (!quartz_sdl3_ensure_symbols()) return;
    uint32_t sc = quartz_glfw_to_sdl_scancode(glfwKey);
    if (sc == 0) return;
    bool down = (action != 0);
    quartz_sdl3_sync_kb_state(sc, down);
    QzSdlEvent ev;
    memset(&ev, 0, sizeof(ev));
    ev.key.type = down ? 0x300u : 0x301u;
    ev.key.windowID = quartz_sdl3_primary_window_id();
    ev.key.scancode = sc;
    ev.key.key = quartz_sdl3_keycode_from_scancode(sc);
    ev.key.mod = gQzSdlGetModState ? gQzSdlGetModState() : gQzSdlVirtualMods;
    ev.key.down = down;
    ev.key.repeat = (action == 2);
    quartz_sdl3_push_event(&ev);
}

static void quartz_sdl3_push_mouse_motion_pt(CGPoint pt, CGFloat relPtX, CGFloat relPtY) {
    if (!quartz_sdl3_ensure_symbols()) return;
    float sx = 1.0f, sy = 1.0f, x = 0.0f, y = 0.0f;
    quartz_sdl3_point_to_sdl_coords(pt, quartz_active_overlay_bounds_size(), &x, &y, &sx, &sy);
    QzSdlEvent ev;
    memset(&ev, 0, sizeof(ev));
    ev.motion.type = 0x400u; // SDL_EVENT_MOUSE_MOTION
    ev.motion.windowID = quartz_sdl3_primary_window_id();
    ev.motion.which = kQzSdlSynthMouseID;
    ev.motion.state = gQzSdlMouseButtonMask;
    ev.motion.x = x;
    ev.motion.y = y;
    ev.motion.xrel = (float)(relPtX * sx);
    ev.motion.yrel = (float)(relPtY * sy);
    quartz_sdl3_push_event(&ev);
}

static void quartz_sdl3_push_mouse_motion(float dx, float dy) {
    if (!quartz_sdl3_ensure_symbols()) return;
    float x = 0.0f, y = 0.0f;
    quartz_sdl3_point_to_sdl_coords(gQuartzCursorPt, quartz_active_overlay_bounds_size(), &x, &y, NULL, NULL);
    QzSdlEvent ev;
    memset(&ev, 0, sizeof(ev));
    ev.motion.type = 0x400u; // SDL_EVENT_MOUSE_MOTION
    ev.motion.windowID = quartz_sdl3_primary_window_id();
    ev.motion.which = kQzSdlSynthMouseID;
    ev.motion.state = gQzSdlMouseButtonMask;
    ev.motion.x = x;
    ev.motion.y = y;
    ev.motion.xrel = dx;
    ev.motion.yrel = dy;
    quartz_sdl3_push_event(&ev);
}

void quartz_ios_sdl3_send_mouse_button(int glfwButton, int action) {
    if (!quartz_sdl3_ensure_symbols()) return;
    uint8_t sdlBtn = 1; // SDL_BUTTON_LEFT
    if (glfwButton == 1) sdlBtn = 3;      // SDL_BUTTON_RIGHT
    else if (glfwButton == 2) sdlBtn = 2; // SDL_BUTTON_MIDDLE
    bool down = (action != 0);
    uint32_t mask = 1u << (sdlBtn - 1);
    if (down) gQzSdlMouseButtonMask |= mask;
    else gQzSdlMouseButtonMask &= ~mask;

    float x = 0.0f, y = 0.0f;
    quartz_sdl3_point_to_sdl_coords(gQuartzCursorPt, quartz_active_overlay_bounds_size(), &x, &y, NULL, NULL);
    QzSdlEvent ev;
    memset(&ev, 0, sizeof(ev));
    ev.button.type = down ? 0x401u : 0x402u; // SDL_EVENT_MOUSE_BUTTON_DOWN / UP
    ev.button.windowID = quartz_sdl3_primary_window_id();
    ev.button.which = kQzSdlSynthMouseID;
    ev.button.button = sdlBtn;
    ev.button.down = down;
    ev.button.clicks = 1;
    ev.button.x = x;
    ev.button.y = y;
    quartz_sdl3_push_event(&ev);
}

void quartz_ios_sdl3_send_scroll(double dx, double dy) {
    if (!quartz_sdl3_ensure_symbols()) return;
    float mx = 0.0f, my = 0.0f;
    quartz_sdl3_point_to_sdl_coords(gQuartzCursorPt, quartz_active_overlay_bounds_size(), &mx, &my, NULL, NULL);
    QzSdlEvent ev;
    memset(&ev, 0, sizeof(ev));
    ev.wheel.type = 0x403u; // SDL_EVENT_MOUSE_WHEEL
    ev.wheel.windowID = quartz_sdl3_primary_window_id();
    ev.wheel.which = kQzSdlSynthMouseID;
    int32_t ix = (dx > 0.05) ? (int32_t)ceil(dx) : ((dx < -0.05) ? (int32_t)floor(dx) : 0);
    int32_t iy = (dy > 0.05) ? (int32_t)ceil(dy) : ((dy < -0.05) ? (int32_t)floor(dy) : 0);
    ev.wheel.x = (float)dx;
    ev.wheel.y = (float)dy;
    ev.wheel.direction = 0;
    ev.wheel.mouse_x = mx;
    ev.wheel.mouse_y = my;
    ev.wheel.integer_x = ix;
    ev.wheel.integer_y = iy;
    quartz_sdl3_push_event(&ev);
}

void quartz_ios_sdl3_send_text(const char *utf8) {
    if (!utf8 || utf8[0] == '\0' || !quartz_sdl3_ensure_symbols()) return;
    static char sRing[16][64];
    static int sSlot = 0;
    char *buf = sRing[sSlot & 15];
    sSlot++;
    strncpy(buf, utf8, 63);
    buf[63] = '\0';
    QzSdlEvent ev;
    memset(&ev, 0, sizeof(ev));
    ev.text.type = 0x303u; // SDL_EVENT_TEXT_INPUT
    ev.text.windowID = quartz_sdl3_primary_window_id();
    ev.text.text = buf;
    quartz_sdl3_push_event(&ev);
}

@implementation QuartzGameSurfaceView

// 层类指定 CAMetalLayer（UIView layerClass 约定，替代手动换层）
+ (Class)layerClass {
    return [QuartzMetalFXLayer class];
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
        ml.framebufferOnly = NO;
        ml.maximumDrawableCount = 3;
        ml.presentsWithTransaction = NO;
        ml.needsDisplayOnBoundsChange = YES;
        // 注：CAOpenGLLayer 的 asynchronous 属性在 CAMetalLayer 上不存在
        //（首跑 CI 实锤 364:12 编译错）；CAMetalLayer 的 drawable 呈现本就
        // 由 Core Animation 合成器异步消费，无需开关（计划 §2.3 呈现层
        // 异步提交的语义由 framebufferOnly + drawableSize 显式设置达成）。
        // drawableSize 由 quartz_ios_surface_create/resize 按（像素）显式设置，
        // 此处随 frame 的点尺寸 × scale 先垫一个保守值。
        CGFloat scale = [UIScreen mainScreen].scale ?: 1.0;
        ml.contentsScale = scale;
        ml.magnificationFilter = kCAFilterNearest;
        ml.drawsAsynchronously = YES;
        ml.allowsNextDrawableTimeout = YES;
        ml.drawableSize = CGSizeMake(frame.size.width * scale, frame.size.height * scale);
        if ([ml isKindOfClass:[QuartzMetalFXLayer class]]) {
            [(QuartzMetalFXLayer *)ml quartzReloadUpscaleConfigFromEnv];
        }

        // 前后台 pause/resume（呈现循环随 app 生命周期，§2.7 后台稳定口径）
        [[NSNotificationCenter defaultCenter] addObserver:self
                                                 selector:@selector(quartzAppWillResignActive:)
                                                     name:UIApplicationWillResignActiveNotification
                                                   object:nil];
        [[NSNotificationCenter defaultCenter] addObserver:self
                                                 selector:@selector(quartzAppDidBecomeActive:)
                                                     name:UIApplicationDidBecomeActiveNotification
                                                   object:nil];
        [[NSNotificationCenter defaultCenter] addObserver:self
                                                 selector:@selector(quartzWindowDidChange:)
                                                     name:UIWindowDidBecomeVisibleNotification
                                                   object:nil];
        [[NSNotificationCenter defaultCenter] addObserver:self
                                                 selector:@selector(quartzWindowDidChange:)
                                                     name:UIWindowDidBecomeKeyNotification
                                                   object:nil];

        quartz_load_touch_settings();
        gQuartzGrabbed = (quartz_bridge_is_grabbed() != 0);
        QuartzControlsOverlay *overlay = [[QuartzControlsOverlay alloc] initWithFrame:self.bounds];
        overlay.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
        overlay.surfaceDelegate = self;
        [self addSubview:overlay];
        self.controlsOverlay = overlay;
        [overlay syncVirtualMouseBadge:gQuartzVirtualMouseEnabled];
        [overlay setGrabbed:gQuartzGrabbed];
        [self quartzUpdateCursorVisual];
        if (@available(iOS 13.4, *)) {
            UIHoverGestureRecognizer *hover =
                [[UIHoverGestureRecognizer alloc] initWithTarget:self action:@selector(quartzOnSurfaceHover:)];
            [self addGestureRecognizer:hover];
        }

        [self quartzStartDisplayLink];
    }
    return self;
}

- (void)quartzOnSurfaceHover:(UIHoverGestureRecognizer *)gr API_AVAILABLE(ios(13.4)) {
    if (gQuartzGrabbed) return;
    if (quartz_ios_is_sdl3_expected() && quartz_ios_is_sdl_direct_input_enabled()) return;
    if (gr.state == UIGestureRecognizerStateBegan || gr.state == UIGestureRecognizerStateChanged) {
        CGPoint loc = [gr locationInView:[self quartzTouchHostView]];
        [self quartzUpdateNativePointerPoint:loc];
    }
}

#pragma mark - QuartzControlsSurfaceDelegate

- (BOOL)quartzIsVirtualMouseEnabled {
    return gQuartzVirtualMouseEnabled;
}

- (void)quartzSendMouseButton:(int)button action:(int)action {
    if (quartz_ios_sdl3_is_active()) {
        quartz_ios_sdl3_send_mouse_button(button, action);
    } else {
        quartz_bridge_send_mouse_button(button, action, 0);
    }
}

- (CGSize)quartzRenderScaleXY {
    CGFloat fallback = [self quartzDisplayScale];
    CGSize bsz = self.bounds.size;
    if (bsz.width > 0.0 && bsz.height > 0.0 && [self.layer isKindOfClass:[CAMetalLayer class]]) {
        CGSize rsz = ((CAMetalLayer *)self.layer).drawableSize;
        if (rsz.width >= 64.0 && rsz.height >= 64.0) {
            return CGSizeMake(rsz.width / bsz.width, rsz.height / bsz.height);
        }
    }
    return CGSizeMake(fallback, fallback);
}

- (void)quartzSendCursorPoint:(CGPoint)pt relPtX:(CGFloat)rx relPtY:(CGFloat)ry {
    if (quartz_ios_sdl3_is_active()) {
        quartz_sdl3_push_mouse_motion_pt(pt, rx, ry);
    } else {
        CGSize rscale = [self quartzRenderScaleXY];
        quartz_bridge_send_cursor_pos((float)(pt.x * rscale.width), (float)(pt.y * rscale.height));
    }
}

- (UIView *)quartzTouchHostView {
    if (self.controlsOverlay && self.controlsOverlay.superview != nil) {
        return self.controlsOverlay;
    }
    return self;
}

- (void)quartzSetVirtualMouseEnabled:(BOOL)enabled {
    gQuartzVirtualMouseEnabled = enabled;
    [self quartzUpdateCursorVisual];
    if (gQuartzDoubleTapDragging) {
        [self quartzSendMouseButton:kQuartzGlfwMouseButtonLeft action:kQuartzGlfwRelease];
        gQuartzDoubleTapDragging = NO;
    }
}

- (float)quartzLookSensitivity {
    return gQuartzLookSensitivity;
}

- (void)quartzSetLookSensitivity:(float)val {
    gQuartzLookSensitivity = fminf(4.0f, fmaxf(0.2f, val));
}

- (float)quartzCursorSensitivity {
    return gQuartzCursorSensitivity;
}

- (void)quartzSetCursorSensitivity:(float)val {
    gQuartzCursorSensitivity = fminf(4.0f, fmaxf(0.2f, val));
}

- (void)quartzDispatchPassThroughDeltaX:(CGFloat)dx deltaY:(CGFloat)dy {
    if (gQuartzGrabbed) {
        float scaledDx = (float)(dx * 1.45 * gQuartzLookSensitivity);
        float scaledDy = (float)(dy * 1.45 * gQuartzLookSensitivity);
        if (quartz_ios_sdl3_is_active()) {
            quartz_sdl3_push_mouse_motion(scaledDx, scaledDy);
        } else {
            gQuartzVirtualXY.x += scaledDx;
            gQuartzVirtualXY.y += scaledDy;
            quartz_bridge_send_cursor_pos((float)gQuartzVirtualXY.x, (float)gQuartzVirtualXY.y);
        }
    } else {
        CGSize bsz = [self quartzTouchHostView].bounds.size;
        if (!gQuartzCursorInit) {
            gQuartzCursorPt = CGPointMake(bsz.width * 0.5, bsz.height * 0.5);
            gQuartzCursorInit = YES;
        }
        CGFloat mdx = dx * gQuartzCursorSensitivity;
        CGFloat mdy = dy * gQuartzCursorSensitivity;
        gQuartzHwPointerActive = YES;
        gQuartzCursorPt.x = MIN(MAX(0.0, gQuartzCursorPt.x + mdx), MAX(1.0, bsz.width));
        gQuartzCursorPt.y = MIN(MAX(0.0, gQuartzCursorPt.y + mdy), MAX(1.0, bsz.height));
        [self quartzUpdateCursorVisual];
        [self quartzSendCursorPoint:gQuartzCursorPt relPtX:mdx relPtY:mdy];
    }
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
    static BOOL sFirstTickLogged = NO;
    static uint32_t sAttachCheckTick = 0;
    if (!sFirstTickLogged) {
        sFirstTickLogged = YES;
        QLOG(@"[QuartzIosBridge] first displayLink tick (main thread alive, bounds=%.0fx%.0f hidden=%d)",
             self.bounds.size.width, self.bounds.size.height, self.hidden ? 1 : 0);
        [self quartzEnsureControlsOverlayAttached];
    } else if (((++sAttachCheckTick) & 0x1Fu) == 0) {
        // Re-verify overlay attachment only every ~32 frames (window notifications handle immediate changes),
        // keeping the 60/120Hz main-thread displayLink tick near zero-overhead.
        [self quartzEnsureControlsOverlayAttached];
    }
    BOOL sdlActive = (gQzSdlCapturedWindow != NULL);
    BOOL grabbed = sdlActive ? quartz_sdl3_is_relative_mouse_mode() : (quartz_bridge_is_grabbed() != 0);
    if (grabbed != gQuartzGrabbed) {
        gQuartzGrabbed = grabbed;
        [self.controlsOverlay setGrabbed:grabbed];
        [self quartzUpdateCursorVisual];
        if (grabbed && gQuartzDoubleTapDragging) {
            [self quartzSendMouseButton:kQuartzGlfwMouseButtonLeft action:kQuartzGlfwRelease];
            gQuartzDoubleTapDragging = NO;
        }
    }
    quartz_ios_surface_present();
}

- (void)quartzWindowDidChange:(NSNotification *)note {
    (void)note;
    if ([NSThread isMainThread]) {
        [self quartzEnsureControlsOverlayAttached];
    } else {
        dispatch_async(dispatch_get_main_queue(), ^{
            [self quartzEnsureControlsOverlayAttached];
        });
    }
}

- (void)quartzEnsureControlsOverlayAttached {
    QuartzControlsOverlay *overlay = self.controlsOverlay;
    if (!overlay || self.hidden) return;
    UIWindow *sdlWin = quartz_find_sdl_window();
    if (sdlWin) {
        if (overlay.superview != sdlWin) {
            overlay.frame = sdlWin.bounds;
            overlay.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
            [sdlWin addSubview:overlay];
            [sdlWin bringSubviewToFront:overlay];
            [overlay setNeedsLayout];
            [self quartzUpdateCursorVisual];
            [[QuartzGameControllerManager shared] updatePointerLock];
            QLOG(@"[QuartzIosBridge] reparented controlsOverlay onto SDL window %@ (vc=%@, %.0fx%.0f)",
                 NSStringFromClass([sdlWin class]),
                 sdlWin.rootViewController ? NSStringFromClass([sdlWin.rootViewController class]) : @"nil",
                 sdlWin.bounds.size.width, sdlWin.bounds.size.height);
        } else {
            if (!CGRectEqualToRect(overlay.frame, sdlWin.bounds)) {
                overlay.frame = sdlWin.bounds;
                [overlay setNeedsLayout];
                [self quartzUpdateCursorVisual];
            }
            if (sdlWin.subviews.lastObject != overlay) {
                [sdlWin bringSubviewToFront:overlay];
            }
        }
        quartz_sdl3_sync_window_size(NO);
    } else if (overlay.superview != self) {
        overlay.frame = self.bounds;
        overlay.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
        [self addSubview:overlay];
        [self bringSubviewToFront:overlay];
        [overlay setNeedsLayout];
    }
}

- (void)quartzAppWillResignActive:(NSNotification *)note {
    (void)note;
    gQzAppBackgrounded = YES;
    self.displayLink.paused = YES;
}

- (void)quartzAppDidBecomeActive:(NSNotification *)note {
    (void)note;
    gQzAppBackgrounded = NO;
    self.displayLink.paused = NO;
    if (quartz_ios_sdl3_is_active()) {
        quartz_sdl3_push_focus_events();
    }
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

- (CGFloat)quartzDisplayScale {
    if (self.window && self.window.screen) {
        return self.window.screen.scale ?: 1.0;
    }
    return [UIScreen mainScreen].scale ?: 1.0;
}

- (CGPoint)quartzPixelPointForTouch:(UITouch *)touch {
    CGPoint loc = [touch locationInView:self];
    CGSize rscale = [self quartzRenderScaleXY];
    return CGPointMake(loc.x * rscale.width, loc.y * rscale.height);
}

- (CAShapeLayer *)quartzEnsureCursorLayer {
    CALayer *hostLayer = self.controlsOverlay ? self.controlsOverlay.layer : self.layer;
    CAShapeLayer *cursor = (CAShapeLayer *)[self.layer valueForKey:@"quartzCursorLayer"];
    if (!cursor) {
        cursor = [CAShapeLayer layer];
        UIBezierPath *path = [UIBezierPath bezierPath];
        [path moveToPoint:CGPointMake(0, 0)];
        [path addLineToPoint:CGPointMake(0, 18)];
        [path addLineToPoint:CGPointMake(5, 13.5)];
        [path addLineToPoint:CGPointMake(9.5, 22)];
        [path addLineToPoint:CGPointMake(12.5, 20.5)];
        [path addLineToPoint:CGPointMake(8, 12)];
        [path addLineToPoint:CGPointMake(14.5, 11.5)];
        [path closePath];
        cursor.path = path.CGPath;
        cursor.fillColor = [UIColor whiteColor].CGColor;
        cursor.strokeColor = [UIColor blackColor].CGColor;
        cursor.lineWidth = 1.5;
        cursor.zPosition = 9999;
        [hostLayer addSublayer:cursor];
        [self.layer setValue:cursor forKey:@"quartzCursorLayer"];
    } else if (cursor.superlayer != hostLayer) {
        [cursor removeFromSuperlayer];
        [hostLayer addSublayer:cursor];
    }
    return cursor;
}

- (void)quartzUpdateNativePointerPoint:(CGPoint)pt {
    if (gQuartzGrabbed) {
        gQuartzLastNativeHoverTs = 0.0;
        return;
    }
    gQuartzLastNativeHoverTs = CACurrentMediaTime();
    gQuartzCursorPt = pt;
    gQuartzCursorInit = YES;
    gQuartzHwPointerActive = NO;
    [self quartzUpdateCursorVisual];
    [self quartzSendCursorPoint:pt relPtX:0.0 relPtY:0.0];
}

- (void)quartzUpdateCursorVisual {
    CAShapeLayer *cursor = [self quartzEnsureCursorLayer];
    if (gQuartzGrabbed) {
        gQuartzLastNativeHoverTs = 0.0;
    }
    BOOL directSdl = quartz_ios_is_sdl3_expected() && quartz_ios_is_sdl_direct_input_enabled();
    BOOL nativeHwPointer = quartz_ios_has_hardware_mouse() && !quartz_ios_is_pointer_capture_enabled();
    BOOL nativeHoverActive = quartz_ios_is_native_pointer_hovering();
    cursor.hidden = gQuartzGrabbed || directSdl || nativeHwPointer || nativeHoverActive || (!gQuartzVirtualMouseEnabled && !gQuartzHwPointerActive);
    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    cursor.position = gQuartzCursorPt;
    [CATransaction commit];
}

- (void)quartzOverlayTouchesBegan:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    [self touchesBegan:touches withEvent:event];
}

- (void)quartzOverlayTouchesMoved:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    [self touchesMoved:touches withEvent:event];
}

- (void)quartzOverlayTouchesEnded:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    [self touchesEnded:touches withEvent:event];
}

- (void)quartzOverlayTouchesCancelled:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    [self touchesCancelled:touches withEvent:event];
}

static NSSet<UITouch *> *quartz_bridge_filter_touches(NSSet<UITouch *> *touches) {
    if (!quartz_ios_has_hardware_mouse()) return touches;
    NSMutableSet<UITouch *> *out = nil;
    for (UITouch *t in touches) {
        BOOL isIndirect = (t.type == UITouchTypeIndirect);
        if (@available(iOS 13.4, *)) {
            if (t.type == UITouchTypeIndirectPointer) isIndirect = YES;
        }
        if (isIndirect) {
            if (!out) out = [touches mutableCopy];
            [out removeObject:t];
        }
    }
    return out ? out : touches;
}

- (void)touchesBegan:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    touches = quartz_bridge_filter_touches(touches);
    if (touches.count == 0) return;
    UIView *host = [self quartzTouchHostView];
    static BOOL sFirstTouchLogged = NO;
    if (!sFirstTouchLogged) {
        sFirstTouchLogged = YES;
        QLOG(@"[QuartzIosBridge] first touch received (sdl=%d grabbed=%d virtualMouse=%d bounds=%.0fx%.0f scale=%.1f)",
             quartz_ios_sdl3_is_active() ? 1 : 0,
             gQuartzGrabbed ? 1 : 0,
             gQuartzVirtualMouseEnabled ? 1 : 0,
             host.bounds.size.width,
             host.bounds.size.height,
             [self quartzDisplayScale]);
    }
    if (!gQuartzCursorInit) {
        gQuartzCursorPt = CGPointMake(host.bounds.size.width * 0.5, host.bounds.size.height * 0.5);
        gQuartzCursorInit = YES;
        [self quartzUpdateCursorVisual];
    }

    if (gQuartzGrabbed) {
        // 第一人称视角模式（grabbed == YES）：单指滑动旋转视角，轻点左键攻击，第二指按住右键使用/放置
        for (UITouch *t in touches) {
            if (gQuartzPrimaryTouchId == NULL) {
                gQuartzPrimaryTouchId = (__bridge void *)t;
                CGPoint loc = [t locationInView:host];
                gQuartzDownPt = loc;
                gQuartzLastPt = loc;
                gQuartzMoved = NO;
            } else if (gQuartzSecondaryTouchId == NULL) {
                gQuartzSecondaryTouchId = (__bridge void *)t;
                [self quartzSendMouseButton:kQuartzGlfwMouseButtonRight action:kQuartzGlfwPress];
            }
        }
        return;
    }

    // 菜单/背包模式（grabbed == NO）：虚拟鼠标模式下双指轻点 = 右键单击
    if (gQuartzVirtualMouseEnabled && event.allTouches.count >= 2) {
        [self quartzSendCursorPoint:gQuartzCursorPt relPtX:0 relPtY:0];
        [self quartzSendMouseButton:kQuartzGlfwMouseButtonRight action:kQuartzGlfwPress];
        [self quartzSendMouseButton:kQuartzGlfwMouseButtonRight action:kQuartzGlfwRelease];
        return;
    }
    for (UITouch *t in touches) {
        if (gQuartzPrimaryTouchId == NULL) {
            gQuartzPrimaryTouchId = (__bridge void *)t;
            CGPoint loc = [t locationInView:host];
            gQuartzDownPt = loc;
            gQuartzLastPt = loc;
            gQuartzMoved = NO;
            gQuartzDoubleTapDragging = NO;
            BOOL isIndirectPtr = (t.type == UITouchTypeIndirect);
            if (@available(iOS 13.4, *)) {
                if (t.type == UITouchTypeIndirectPointer) isIndirectPtr = YES;
            }
            gQuartzPrimaryTouchIsIndirect = isIndirectPtr;
            if (isIndirectPtr) {
                gQuartzLastNativeHoverTs = CACurrentMediaTime();
            } else {
                gQuartzLastNativeHoverTs = 0.0;
            }
            if (gQuartzVirtualMouseEnabled && !isIndirectPtr) {
                // 虚拟鼠标开启（手指触控）：相对拖动模式，按下不跳光标、不立即按左键；双击按住拖动 = 左键拖拽
                [self quartzUpdateCursorVisual];
                [self quartzSendCursorPoint:gQuartzCursorPt relPtX:0 relPtY:0];
                NSTimeInterval now = CACurrentMediaTime();
                if (gQuartzLastTapUpAt > 0 && (now - gQuartzLastTapUpAt) <= 0.26) {
                    gQuartzDoubleTapDragging = YES;
                    [self quartzSendMouseButton:kQuartzGlfwMouseButtonLeft action:kQuartzGlfwPress];
                }
            } else {
                // 关闭虚拟鼠标 或 iPadOS 妙控键盘触控板间接指针点击：直接精确定位并按下左键
                gQuartzCursorPt = loc;
                [self quartzUpdateCursorVisual];
                [self quartzSendCursorPoint:loc relPtX:0 relPtY:0];
                [self quartzSendMouseButton:kQuartzGlfwMouseButtonLeft action:kQuartzGlfwPress];
            }
        }
    }
}

- (void)touchesMoved:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    (void)event;
    touches = quartz_bridge_filter_touches(touches);
    if (touches.count == 0) return;
    UIView *host = [self quartzTouchHostView];
    CGSize bsz = host.bounds.size;
    for (UITouch *t in touches) {
        if ((__bridge void *)t == gQuartzPrimaryTouchId) {
            CGPoint loc = [t locationInView:host];
            if (fabs(loc.x - gQuartzDownPt.x) > 8.0 || fabs(loc.y - gQuartzDownPt.y) > 8.0) {
                gQuartzMoved = YES;
            }
            if (gQuartzGrabbed) {
                CGFloat dx = loc.x - gQuartzLastPt.x;
                CGFloat dy = loc.y - gQuartzLastPt.y;
                gQuartzLastPt = loc;
                float scaledDx = (float)(dx * 1.45 * gQuartzLookSensitivity);
                float scaledDy = (float)(dy * 1.45 * gQuartzLookSensitivity);
                if (quartz_ios_sdl3_is_active()) {
                    quartz_sdl3_push_mouse_motion(scaledDx, scaledDy);
                } else {
                    gQuartzVirtualXY.x += scaledDx;
                    gQuartzVirtualXY.y += scaledDy;
                    quartz_bridge_send_cursor_pos((float)gQuartzVirtualXY.x, (float)gQuartzVirtualXY.y);
                }
            } else if (gQuartzVirtualMouseEnabled && !gQuartzPrimaryTouchIsIndirect) {
                CGFloat dx = (loc.x - gQuartzLastPt.x) * gQuartzCursorSensitivity;
                CGFloat dy = (loc.y - gQuartzLastPt.y) * gQuartzCursorSensitivity;
                gQuartzLastPt = loc;
                gQuartzCursorPt.x = MIN(MAX(0.0, gQuartzCursorPt.x + dx), MAX(1.0, bsz.width));
                gQuartzCursorPt.y = MIN(MAX(0.0, gQuartzCursorPt.y + dy), MAX(1.0, bsz.height));
                [self quartzUpdateCursorVisual];
                [self quartzSendCursorPoint:gQuartzCursorPt relPtX:dx relPtY:dy];
            } else {
                CGFloat dx = loc.x - gQuartzLastPt.x;
                CGFloat dy = loc.y - gQuartzLastPt.y;
                gQuartzLastPt = loc;
                gQuartzCursorPt = loc;
                [self quartzSendCursorPoint:loc relPtX:dx relPtY:dy];
            }
        }
    }
}

- (void)touchesEnded:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    (void)event;
    touches = quartz_bridge_filter_touches(touches);
    if (touches.count == 0) return;
    for (UITouch *t in touches) {
        if ((__bridge void *)t == gQuartzSecondaryTouchId) {
            [self quartzSendMouseButton:kQuartzGlfwMouseButtonRight action:kQuartzGlfwRelease];
            gQuartzSecondaryTouchId = NULL;
        } else if ((__bridge void *)t == gQuartzPrimaryTouchId) {
            if (gQuartzGrabbed) {
                if (!gQuartzMoved) {
                    [self quartzSendMouseButton:kQuartzGlfwMouseButtonLeft action:kQuartzGlfwPress];
                    [self quartzSendMouseButton:kQuartzGlfwMouseButtonLeft action:kQuartzGlfwRelease];
                }
            } else if (gQuartzVirtualMouseEnabled && !gQuartzPrimaryTouchIsIndirect) {
                if (gQuartzDoubleTapDragging) {
                    [self quartzSendMouseButton:kQuartzGlfwMouseButtonLeft action:kQuartzGlfwRelease];
                    gQuartzDoubleTapDragging = NO;
                    gQuartzLastTapUpAt = 0;
                } else if (!gQuartzMoved) {
                    // 单指轻点 = 当前光标位置左键单击
                    [self quartzSendCursorPoint:gQuartzCursorPt relPtX:0 relPtY:0];
                    [self quartzSendMouseButton:kQuartzGlfwMouseButtonLeft action:kQuartzGlfwPress];
                    [self quartzSendMouseButton:kQuartzGlfwMouseButtonLeft action:kQuartzGlfwRelease];
                    gQuartzLastTapUpAt = CACurrentMediaTime();
                }
            } else {
                [self quartzSendMouseButton:kQuartzGlfwMouseButtonLeft action:kQuartzGlfwRelease];
            }
            gQuartzPrimaryTouchId = NULL;
            gQuartzPrimaryTouchIsIndirect = NO;
        }
    }
}

- (void)layoutSubviews {
    [super layoutSubviews];
    CGFloat scale = self.window.screen.scale ?: [UIScreen mainScreen].scale ?: 1.0;
    CGSize sz = self.bounds.size;
    int pw = (int)lround(sz.width * scale);
    int ph = (int)lround(sz.height * scale);
    if (pw > 0 && ph > 0) {
        QuartzMetalFXLayer *ml = (QuartzMetalFXLayer *)self.layer;
        ml.contentsScale = scale;
        CGSize prevNative = ml.quartzNativeDrawableSize;
        if ((int)lround(prevNative.width) != pw || (int)lround(prevNative.height) != ph) {
            [ml quartzSetNativeDrawableSize:CGSizeMake((CGFloat)pw, (CGFloat)ph)];
            CGSize renderSz = ml.drawableSize;
            int rw = (int)lround(renderSz.width);
            int rh = (int)lround(renderSz.height);
            quartz_bridge_send_screen_size(rw >= 64 ? rw : pw, rh >= 64 ? rh : ph);
        }
    }
}

- (void)touchesCancelled:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    // 取消与结束同语义（来电/手势系统抢占）：抬起 + 清主指，防按下悬挂
    [self touchesEnded:touches withEvent:event];
}

@end

// key window root view：iOS 15+ keyWindow 正统；iOS 14 走 foregroundActive
// scene 首窗；legacy keyWindow 兜底（iPadOS 26 多窗口场景取活跃 scene）。
extern int quartz_sunrise_ui_stop(void);

static UIWindow *quartz_active_key_window(void) {
    UIWindow *win = nil;
    UIWindow *fallback = nil;
    for (UIScene *scene in [UIApplication sharedApplication].connectedScenes) {
        if (![scene isKindOfClass:[UIWindowScene class]]) continue;
        UIWindowScene *ws = (UIWindowScene *)scene;
        UIWindow *cand = nil;
        if (@available(iOS 15.0, *)) {
            cand = ws.keyWindow ?: ws.windows.firstObject;
        } else {
            cand = ws.windows.firstObject;
        }
        if (!cand) continue;
        if (scene.activationState == UISceneActivationStateForegroundActive) {
            win = cand;
            break;
        }
        if (!fallback && scene.activationState == UISceneActivationStateForegroundInactive) {
            fallback = cand;
        }
    }
    if (!win) win = fallback;
    if (!win) {
        #pragma clang diagnostic push
        #pragma clang diagnostic ignored "-Wdeprecated-declarations"
        win = [UIApplication sharedApplication].keyWindow; // legacy 兜底
        #pragma clang diagnostic pop
    }
    return win;
}

static UIView *quartz_key_root_view(void) {
    return quartz_active_key_window().rootViewController.view;
}

#define QUARTZ_RESUME_PILL_TAG 0x51524553 // "QRES"

void quartz_ios_resume_game_from_launcher(void);

@interface QuartzResumePillTarget : NSObject
+ (instancetype)shared;
- (void)onResumeTap;
@end

@implementation QuartzResumePillTarget
+ (instancetype)shared {
    static QuartzResumePillTarget *inst = nil;
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        inst = [[QuartzResumePillTarget alloc] init];
    });
    return inst;
}
- (void)onResumeTap {
    quartz_ios_resume_game_from_launcher();
}
@end

static UIView *quartz_find_active_game_view(void) {
    if (gQuartzSurfaceView) return gQuartzSurfaceView;
    UIWindow *win = quartz_active_key_window();
    if (!win) return nil;
    UIView *sunrise = [win viewWithTag:0x53554E52];
    if (sunrise) return sunrise;
    return nil;
}

static void quartz_remove_resume_pill(void) {
    UIView *root = quartz_key_root_view();
    UIView *pill = [root viewWithTag:QUARTZ_RESUME_PILL_TAG];
    if (pill) [pill removeFromSuperview];
    UIWindow *win = quartz_active_key_window();
    UIView *winPill = [win viewWithTag:QUARTZ_RESUME_PILL_TAG];
    if (winPill) [winPill removeFromSuperview];
}

void quartz_ios_minimize_game_to_launcher(void) {
    if (![NSThread isMainThread]) {
        dispatch_sync(dispatch_get_main_queue(), ^{
            quartz_ios_minimize_game_to_launcher();
        });
        return;
    }
    UIView *gameView = quartz_find_active_game_view();
    UIWindow *sdlWin = quartz_find_sdl_window();
    if (sdlWin) {
        gQuartzMinimizedSdlWindow = sdlWin;
        sdlWin.hidden = YES;
        if (gQuartzSurfaceView && gQuartzSurfaceView.window) {
            [gQuartzSurfaceView.window makeKeyAndVisible];
        }
    }
    UIView *root = quartz_key_root_view();
    if (!gameView || !root) return;

    gameView.hidden = YES;
    gameView.userInteractionEnabled = NO;
    quartz_remove_resume_pill();

    UIEdgeInsets safe = UIEdgeInsetsZero;
    if (@available(iOS 11.0, *)) {
        safe = root.safeAreaInsets;
    }
    CGFloat w = 114.0;
    CGFloat h = 36.0;
    CGFloat x = MAX(12.0, root.bounds.size.width - safe.right - w - 16.0);
    CGFloat y = MAX(12.0, root.bounds.size.height - safe.bottom - h - 18.0);

    UIButton *pill = [UIButton buttonWithType:UIButtonTypeSystem];
    pill.tag = QUARTZ_RESUME_PILL_TAG;
    pill.frame = CGRectMake(x, y, w, h);
    pill.autoresizingMask = UIViewAutoresizingFlexibleLeftMargin | UIViewAutoresizingFlexibleTopMargin;
    pill.backgroundColor = [UIColor colorWithRed:0.055 green:0.647 blue:0.914 alpha:0.95];
    pill.layer.cornerRadius = 18.0;
    pill.layer.borderWidth = 1.0;
    pill.layer.borderColor = [UIColor colorWithWhite:1.0 alpha:0.35].CGColor;
    pill.titleLabel.font = [UIFont boldSystemFontOfSize:13.0];
    [pill setTitle:@"▶ 回到游戏" forState:UIControlStateNormal];
    [pill setTitleColor:[UIColor whiteColor] forState:UIControlStateNormal];
    [pill addTarget:[QuartzResumePillTarget shared]
             action:@selector(onResumeTap)
   forControlEvents:UIControlEventTouchUpInside];
    [root addSubview:pill];
    [root bringSubviewToFront:pill];
}

void quartz_ios_resume_game_from_launcher(void) {
    if (![NSThread isMainThread]) {
        dispatch_sync(dispatch_get_main_queue(), ^{
            quartz_ios_resume_game_from_launcher();
        });
        return;
    }
    quartz_remove_resume_pill();
    UIView *gameView = quartz_find_active_game_view();
    if (!gameView) return;
    gameView.hidden = NO;
    gameView.userInteractionEnabled = YES;
    [gameView.superview bringSubviewToFront:gameView];
    UIWindow *sdlWin = gQuartzMinimizedSdlWindow;
    if (sdlWin) {
        gQuartzMinimizedSdlWindow = nil;
        sdlWin.hidden = NO;
        [sdlWin makeKeyAndVisible];
    }
    if (gQuartzSurfaceView) {
        [gQuartzSurfaceView quartzEnsureControlsOverlayAttached];
    }
}

void quartz_ios_stop_active_game(void) {
    if (![NSThread isMainThread]) {
        dispatch_sync(dispatch_get_main_queue(), ^{
            quartz_ios_stop_active_game();
        });
        return;
    }
    quartz_remove_resume_pill();
    if (gQuartzSurfaceView) {
        quartz_ios_surface_dispose();
    }
    UIWindow *win = quartz_active_key_window();
    if (win && [win viewWithTag:0x53554E52]) {
        quartz_sunrise_ui_stop();
    }
}

int quartz_ios_surface_create(int width, int height) {
    @autoreleasepool {
        quartz_shell_ios_bridge_anchor(); // 桥符号需求链收口（幂等空转）
        if (![NSThread isMainThread]) {
            __block int rc = 0;
            dispatch_sync(dispatch_get_main_queue(), ^{
                rc = quartz_ios_surface_create(width, height);
            });
            return rc;
        }
        quartz_remove_resume_pill();
        if (gQuartzSurfaceView) {
            quartz_ios_surface_dispose(); // 重入：先注销旧 surface
        }
        // 直接挂载到 UIWindow（与 QuartzSunriseUi.m 一致），避免挂载在 rootViewController.view
        // （wry/WKWebView 容器）下被 WKWebView 的 UIScrollView/手势识别器拦截触摸。
        UIWindow *host = quartz_active_key_window();
        if (!host) {
            quartz_set_last_error(@"quartz_ios_surface_create：无可用 key window（app 未活跃？）");
            return 0;
        }
        // width/height = 像素（桥语义）；视图 frame 用点（UIKit 布局语义）
        CGFloat scale = host.screen.scale ?: [UIScreen mainScreen].scale ?: 1.0;
        CGRect frame = CGRectMake(0, 0, width / scale, height / scale);
        QuartzGameSurfaceView *v = [[QuartzGameSurfaceView alloc] initWithFrame:frame];
        v.frame = host.bounds; // 全屏铺开（autoresizing 已设，随宿主自适应）
        [host addSubview:v];
        [host bringSubviewToFront:v]; // 盖过 WebView（游戏运行期 UI 切游戏页）

        QuartzMetalFXLayer *ml = (QuartzMetalFXLayer *)v.layer;
        ml.contentsScale = scale;
        [ml quartzReloadUpscaleConfigFromEnv];
        [ml quartzSetNativeDrawableSize:CGSizeMake(width, height)];
        CGSize renderSz = ml.drawableSize;
        int rw = (int)lround(renderSz.width);
        int rh = (int)lround(renderSz.height);
        if (rw < 64 || rh < 64) { rw = width; rh = height; }
        gQuartzSurfaceView = v;

        // 层注册给 Rust 显示桥（传入实际渲染尺寸 rw x rh，确保 GL4ES/ANGLE/MoltenVK 与 MetalFX 代理层 1:1 对齐）
        int rc = quartz_bridge_ios_set_surface((__bridge void *)ml, NULL, rw, rh);
        if (rc != 1) {
            quartz_set_last_error(@"quartz_ios_surface_create：层注册失败（Rust 桥拒绝）");
            [v removeFromSuperview];
            [v quartzStopDisplayLink];
            gQuartzSurfaceView = nil;
            return 0;
        }
        quartz_bridge_send_screen_size(rw, rh);
        QLOG(@"[QuartzIosBridge] surface created native=%@x%@ render=%@x%@ px (scale %.1f)",
              @(width), @(height), @(rw), @(rh), scale);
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
        quartz_remove_resume_pill();
        if (!gQuartzSurfaceView) return;
        quartz_bridge_ios_clear_surface();
        [gQuartzSurfaceView.controlsOverlay removeFromSuperview];
        [gQuartzSurfaceView removeFromSuperview];
        [gQuartzSurfaceView quartzStopDisplayLink];
        gQuartzSurfaceView = nil;
        gQuartzPrimaryTouchId = NULL;
        gQuartzSecondaryTouchId = NULL;
        gQuartzGrabbed = NO;
        QLOG(@"[QuartzIosBridge] surface disposed");
    }
}

static void quartz_ios_surface_render_size(int *out_w, int *out_h) {
    void (^readSz)(void) = ^{
        if (gQuartzSurfaceView && [gQuartzSurfaceView.layer isKindOfClass:[CAMetalLayer class]]) {
            CGSize rsz = ((CAMetalLayer *)gQuartzSurfaceView.layer).drawableSize;
            if (rsz.width >= 64.0 && rsz.height >= 64.0) {
                if (out_w) *out_w = (int)lround(rsz.width);
                if (out_h) *out_h = (int)lround(rsz.height);
            }
        }
    };
    if ([NSThread isMainThread]) readSz();
    else dispatch_sync(dispatch_get_main_queue(), readSz);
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
        QuartzMetalFXLayer *ml = (QuartzMetalFXLayer *)gQuartzSurfaceView.layer;
        ml.contentsScale = scale;
        [ml quartzSetNativeDrawableSize:CGSizeMake(width, height)];
        CGSize renderSz = ml.drawableSize;
        int rw = (int)lround(renderSz.width);
        int rh = (int)lround(renderSz.height);
        if (rw < 64 || rh < 64) { rw = width; rh = height; }
        // 同层尺寸更新（指针不变）重新注册：Rust 标 NEW_WINDOW，渲染线程下帧
        // 换绑 EGLSurface（安全换绑在渲染线程 EGL 锁内，同 Android surfaceChanged）
        int rc = quartz_bridge_ios_set_surface((__bridge void *)ml, NULL, rw, rh);
        quartz_bridge_send_screen_size(rw, rh);
        QLOG(@"[QuartzIosBridge] surface resized native=%@x%@ render=%@x%@ px (rc=%d)", @(width), @(height), @(rw), @(rh), rc);
        return rc;
    }
}

void quartz_ios_surface_present(void) {
    // 呈现循环挂点（CADisplayLink → 本函数）：MC 渲染线程自驱 swap，本函数
    // 不触发 GL/Metal 呈现调用（见 QuartzGameSurfaceView quartzOnFrameTick
    // 注释；FSR/帧率解锁拦截为 M-i3）。surface 缺席时静默返回。
}

int quartz_ios_surface_ready(void) {
    return quartz_bridge_ios_surface_ready();
}

int quartz_ios_renderer_load(const char *base_dir, const char *pack_id) {
    @autoreleasepool {
        // v0.2.84：下载态渲染器 dylib 无签名 —— Rust 侧 dlopen 前确保
        // DyldLVBypass 就位（幂等；首次调用通常已在 quartz_ios_launch_game
        // 完成，此处为「渲染器先于 JVM 装载」调用序的兜底）。未就绪不阻断
        // 本调用 —— 内置渲染器（ios-lwjgl，ldid 伪签）无需 bypass，
        // 下载态渲染器的失败由 LOAD_DIAG 逐候选诊断透出。
        int qdlv = quartz_dyldlv_prepare();
        if (qdlv != 0) {
            QLOG(@"[QuartzIosBridge] DyldLVBypass 未就绪(%d) —— 下载态渲染器 dlopen 可能报 code signature invalid（详见 [QuartzDyldLV]/[DyldLVBypass] 日志）", qdlv);
        }
        int rc = quartz_bridge_ios_load_renderer(base_dir, pack_id);
        QLOG(@"[QuartzIosBridge] renderer load %@ rc=%d",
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
}


int quartz_ios_stop_game(void) {
    // Unblock any render thread waiting on background-to-foreground condvar first.
    quartz_ios_lifecycle_wake_waiters();

    BOOL sent = NO;
    if (quartz_sdl3_ensure_symbols() && gQzSdlPushEvent) {
        QzSdlEvent quitEv;
        memset(&quitEv, 0, sizeof(quitEv));
        quitEv.type = 0x100; // SDL_EVENT_QUIT
        if (gQzSdlPushEvent(&quitEv)) {
            sent = YES;
        }
    }

    // GLFW / Pojav bridge path: only report success when an actual surface/bridge
    // teardown or terminate signal is dispatched (never return false-positive 1
    // solely because gQuartzJvmUsed was set in an earlier session).
    if (!sent && gQuartzSurfaceView != nil) {
        gQuartzGrabbed = NO;
        quartz_bridge_ios_clear_surface();
        typedef void (*QzPojavTerminateFn)(void);
        QzPojavTerminateFn termFn = (QzPojavTerminateFn)dlsym(RTLD_DEFAULT, "pojavTerminate");
        if (termFn) {
            termFn();
            sent = YES;
        }
        dispatch_async(dispatch_get_main_queue(), ^{
            if (gQuartzSurfaceView) {
                [gQuartzSurfaceView removeFromSuperview];
                gQuartzSurfaceView = nil;
            }
        });
    } else if (sent) {
        gQuartzGrabbed = NO;
    }
    return sent ? 1 : 0;
}
