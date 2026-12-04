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

// 壳层锚点（apps/shell-tauri/src-tauri/src/ios_bridge.rs）：libapp.a 同链接
// 单元普通 C 符号直连。调用它不是空转冗余 —— rustc staticlib 不捆绑零引用
// rlib 成员（v0.2.52 首跑 CI 实锤 Undefined symbols），锚点内的函数地址
// 重定位是 pojav* / 输入注入全表落地 final binary 的唯一确定性引用链
//（MC patched natives 运行时 dlopen 绑定面同样依赖本锚点）。
extern void quartz_shell_ios_bridge_anchor(void);

int quartz_ios_launch_game(const char *plan_json, const char *jre_root) {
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
        return quartz_launch_with_jli([NSString stringWithUTF8String:jre_root], obj);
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

// GLFW 输入动作码（Rust ios_bridge.rs 真值，桥内测试钉死；UIKit 主指映射左键）
static const int kQuartzGlfwPress = 1;
static const int kQuartzGlfwRelease = 0;
static const int kQuartzGlfwMouseButtonLeft = 0;

// 主指 identity（UITouch 指针值，仅比较不持有；见 QuartzGameSurfaceView
// touches 注释）。先于类定义声明：touches* 在 @implementation 内引用。
static void *gQuartzPrimaryTouchId = NULL;
// 前向声明：static 变量先于 @interface 引用该类型（create/dispose 持引用）
@class QuartzGameSurfaceView;
// 当前 GameSurfaceView（create/dispose 串行路径访问；呈现循环主线程）
static QuartzGameSurfaceView *gQuartzSurfaceView = nil;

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
    (void)event;
    for (UITouch *t in touches) {
        if (gQuartzPrimaryTouchId == NULL) {
            gQuartzPrimaryTouchId = (__bridge void *)t; // identity（不持有）
            CGPoint p = [self quartzPixelPointForTouch:t];
            quartz_bridge_send_cursor_pos((float)p.x, (float)p.y);
            quartz_bridge_send_mouse_button(kQuartzGlfwMouseButtonLeft, kQuartzGlfwPress, 0);
        }
    }
}

- (void)touchesMoved:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    (void)event;
    for (UITouch *t in touches) {
        if ((__bridge void *)t == gQuartzPrimaryTouchId) {
            CGPoint p = [self quartzPixelPointForTouch:t];
            quartz_bridge_send_cursor_pos((float)p.x, (float)p.y);
        }
    }
}

- (void)touchesEnded:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    (void)event;
    for (UITouch *t in touches) {
        if ((__bridge void *)t == gQuartzPrimaryTouchId) {
            quartz_bridge_send_mouse_button(kQuartzGlfwMouseButtonLeft, kQuartzGlfwRelease, 0);
            gQuartzPrimaryTouchId = NULL;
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
static UIView *quartz_key_root_view(void) {
    UIWindow *win = nil;
    for (UIScene *scene in [UIApplication sharedApplication].connectedScenes) {
        if ([scene isKindOfClass:[UIWindowScene class]]
            && scene.activationState == UISceneActivationStateForegroundActive) {
            UIWindowScene *ws = (UIWindowScene *)scene;
            if (@available(iOS 15.0, *)) {
                win = ws.keyWindow ?: ws.windows.firstObject;
            } else {
                win = ws.windows.firstObject;
            }
            if (win) break;
        }
    }
    if (!win) {
        win = [UIApplication sharedApplication].keyWindow; // legacy 兜底
    }
    return win.rootViewController.view;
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

        // 层注册给 Rust 显示桥（IOSurface 常规 EGL-on-CAMetalLayer 路径为
        // NULL —— MobileGL 系 IOSurface 直连模式预留，见 ios_bridge.rs 注释）
        int rc = quartz_bridge_ios_set_surface((__bridge void *)ml, NULL, width, height);
        if (rc != 1) {
            quartz_set_last_error(@"quartz_ios_surface_create：层注册失败（Rust 桥拒绝）");
            [v removeFromSuperview];
            [v quartzStopDisplayLink];
            gQuartzSurfaceView = nil;
            return 0;
        }
        quartz_bridge_send_screen_size(width, height);
        NSLog(@"[QuartzIosBridge] surface created %@x%@ px (scale %.1f)",
              @(width), @(height), scale);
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
        quartz_bridge_ios_clear_surface();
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
        // 同层尺寸更新（指针不变）重新注册：Rust 标 NEW_WINDOW，渲染线程下帧
        // 换绑 EGLSurface（安全换绑在渲染线程 EGL 锁内，同 Android surfaceChanged）
        int rc = quartz_bridge_ios_set_surface((__bridge void *)ml, NULL, width, height);
        quartz_bridge_send_screen_size(width, height);
        NSLog(@"[QuartzIosBridge] surface resized %@x%@ px (rc=%d)", @(width), @(height), rc);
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
}
