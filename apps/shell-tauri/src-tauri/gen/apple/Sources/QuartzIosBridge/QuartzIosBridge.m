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
#include <fcntl.h>
#include <mach/mach.h>
#include <objc/runtime.h>
#include <sys/sysctl.h>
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

static volatile BOOL gQuartzJvmUsed = NO;          // 进程内 JVM 只能创建一次
static char gQuartzLastError[2048] = {0};          // 诊断原文（dlerror 族）
static void *gQuartzJliHandle = NULL;              // libjli.dylib dlopen 句柄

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

static BOOL quartz_is_trollstore(void) {
    // TrollStore 安装特征：/var/mobile/Library/Preferences 下 TrollStore 声明
    // 与 jb.pmap_cs.custom_trust entitlement。两种探测互证，命中其一即可。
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
// JLI_Launch 装载
// ---------------------------------------------------------------------------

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
    chdir(workingDir.fileSystemRepresentation);
    setenv("QUARTZ_GAME_CWD", workingDir.UTF8String, 1);

    // stdout/stderr → 启动日志文件（Rust 侧已建且 UI 可读的 logs/launch-*.log）。
    // JVM/游戏全部输出（含 hs_err 落盘前的 panic 打印）进同一文件，app 崩溃后
    // 重进可读 —— 同进程无崩溃隔离（fork 禁止）时的取证通道。
    NSString *logFile = plan[@"log_file"];
    if (logFile.length > 0) {
        int lfd = open(logFile.fileSystemRepresentation, O_WRONLY | O_CREAT | O_APPEND, 0644);
        if (lfd >= 0) {
            dup2(lfd, STDOUT_FILENO);
            dup2(lfd, STDERR_FILENO);
            if (lfd > STDERR_FILENO) close(lfd);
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
        quartz_set_last_error([NSString stringWithFormat:@"无可用 JRE 运行时：%@/lib[/jli]/libjli.dylib 均不存在（QUARTZ_JRE_ROOT=%@）", jreRoot, jreRoot]);
        return -3;
    }
    if (!gQuartzJliHandle) {
        gQuartzJliHandle = dlopen(jliPath.fileSystemRepresentation, RTLD_GLOBAL | RTLD_NOW);
        if (!gQuartzJliHandle) {
            const char *dl = dlerror();
            quartz_set_last_error([NSString stringWithFormat:@"dlopen libjli 失败：%@",
                dl ? [NSString stringWithUTF8String:dl] : @"(no dlerror)"]);
            return -4;
        }
    }
    JLI_Launch_t jli = (JLI_Launch_t)dlsym(gQuartzJliHandle, "JLI_Launch");
    if (!jli) {
        quartz_set_last_error(@"JLI_Launch 符号缺失（libjli 版本不匹配或裁剪版）");
        dlclose(gQuartzJliHandle);
        gQuartzJliHandle = NULL;
        return -2;
    }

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

    NSLog(@"[QuartzIosBridge] JLI_Launch argc=%d main=%@", argc, mainClass);
    gQuartzJvmUsed = YES;
    // JLI_Launch 在当前线程返回后 JVM 于独立线程继续（START_ON_FIRST_THREAD 已禁）；
    // 返回值 0=启动成功。JVM 终结语义由 exit 抑制（M-i1）管理。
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

int quartz_ios_launch_game(const char *plan_json, const char *jre_root) {
    @autoreleasepool {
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
        return quartz_launch_with_jli([NSString stringWithUTF8String:jre_root], obj);
    }
}
