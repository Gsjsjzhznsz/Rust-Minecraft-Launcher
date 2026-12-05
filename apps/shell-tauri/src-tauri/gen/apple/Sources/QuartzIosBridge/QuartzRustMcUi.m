/* Quartz Rust MC iOS UI 胶水（v0.2.59 重做：Rust 原生 MC 无 JIT / 无网页）。
 *
 * 与 QuartzIosBridge.m（Java 桥）平行、互不共享状态。本文件职责：
 *   1. quartz_rustmc_ui_start：主线程同步建全屏 UIView（backing layer 定制
 *      为 CAMetalLayer），盖在 keyWindow 之上（z 高于启动器 WebView），返回
 *      视图句柄。引擎（rustmc_bridge.rs ios_launch → quartz-rustmc）经
 *      CoreAnimationLayer 口径用其 backing layer 建 wgpu Surface：引擎 AOT
 *      静态链入 libapp.a，无 JIT、不经过任何 WebView / WebAssembly。
 *   2. quartz_rustmc_ui_stop：主线程移除画布视图并清引用。
 *   3. quartz_rustmc_ui_size：画布像素尺寸（引擎每帧轮询，旋转/分屏跟随）。
 *   4. quartz_rustmc_ui_layer：backing layer 指针（引擎启动时取一次）。
 *   5. 触摸事件转发：QuartzRustMcView 捕获多点触摸 → rustmc_ios_touch
 *      （引擎导出符号）按像素坐标 + 相位投递，输入状态机在 Rust 侧。
 *
 * v0.2.61 热修（真机崩溃复盘）：指针登记原用 NSMutableDictionary
 * <UITouch *, NSNumber *> —— 字典插入会对 key 调 copyWithZone:，而
 * UITouch 不实现 NSCopying，Began 一到即抛 unrecognized selector
 * （-[UITouch copyWithZone:]）→ 画布全屏盖住 WebView，触摸必炸且无法
 * 退出（被困）。改用 NSMapTable（strong/strong + object personality）：
 * 身份语义 hash/isEqual，永不 copy，UITouch 天然可用。
 *
 * 失败语义（Rust 侧据此报错并中止启动）：
 *   start 无 keyWindow / 无 Metal 设备 / 已在运行（幂等重入）→ 返回 NULL；
 *   stop 无可移除视图 → 返回 -1（非 0）；size 无画布 → 返回 0。
 *
 * 视图 tag 固定 0x52555354（"RUST" 四字节 ASCII）：stop 时静态引用失联
 * （窗口重建 / 引用被清）可按 tag 兜底找回。
 */

#import <UIKit/UIKit.h>
#import <Metal/Metal.h>
#import <QuartzCore/CAMetalLayer.h>

// 引擎画布视图：唯一目的是把 backing layer 换成 CAMetalLayer（UIView 默认
// layerClass 是 CALayer，Metal 层必须经 layerClass 定制注入），并把触摸
// 事件按指针粒度转发给引擎。
// touchIds：UITouch（同一触摸会话内 UIKit 保证同一实例）→ 指针序号。
// 必须是 NSMapTable：NSMutableDictionary 插入时复制 key（UITouch 无
// NSCopying → copyWithZone: 崩溃，见文件头 v0.2.61 热修注记）；MapTable
// object personality 只用 hash/isEqual（NSObject 默认 = 指针身份），零拷贝。
@interface QuartzRustMcView : UIView
@property (nonatomic, strong) NSMapTable<UITouch *, NSNumber *> *touchIds;
@end

// 触摸序号发生器（触摸事件仅主线程回调 → 无竞态）。
static long g_rustmc_touch_seq = 0;

// Rust 侧导出（quartz-rustmc lib.rs，#[no_mangle] pub extern "C"）：
// phase 口径 0=Began 1=Moved 2=Ended 3=Cancelled（engine.rs Phase::from_c）。
extern void rustmc_ios_touch(float x, float y, int phase, long pointer_id);

@implementation QuartzRustMcView
+ (Class)layerClass {
    return [CAMetalLayer class];
}

- (instancetype)initWithFrame:(CGRect)frame {
    if (self = [super initWithFrame:frame]) {
        self.touchIds = [NSMapTable strongToStrongObjectsMapTable];
        self.multipleTouchEnabled = YES; // 左摇杆 + 右视角 + 跳跃并发
    }
    return self;
}

// 单指针投递：视图坐标 → 像素坐标（× contentsScale）。Ended/Cancelled 后
// 解绑指针 id（Began 时未登记的 Moved/Ended 丢弃，防幽灵指针）。
- (void)pushTouch:(UITouch *)touch phase:(int)phase {
    NSNumber *idNum = [self.touchIds objectForKey:touch];
    if (!idNum && phase == 0) {
        g_rustmc_touch_seq += 1;
        idNum = @(g_rustmc_touch_seq);
        [self.touchIds setObject:idNum forKey:touch]; // MapTable：不 copy key
    }
    if (!idNum) {
        return;
    }
    CGPoint p = [touch locationInView:self];
    CGFloat scale = self.layer.contentsScale ?: [UIScreen mainScreen].scale ?: 1.0;
    rustmc_ios_touch((float)(p.x * scale), (float)(p.y * scale), phase, idNum.longValue);
    if (phase == 2 || phase == 3) {
        [self.touchIds removeObjectForKey:touch];
    }
}

- (void)touchesBegan:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    for (UITouch *t in touches) [self pushTouch:t phase:0];
}

- (void)touchesMoved:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    for (UITouch *t in touches) [self pushTouch:t phase:1];
}

- (void)touchesEnded:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    for (UITouch *t in touches) [self pushTouch:t phase:2];
}

- (void)touchesCancelled:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    for (UITouch *t in touches) [self pushTouch:t phase:3];
}

@end

// 进程级引用：全部经主队列进出（start/stop 都 dispatch_sync 主线程），
// 不存在跨线程读写窗口。
static UIView *g_rustmc_view = nil;

// keyWindow 探测：iOS 13+ 多 scene，取 foregroundActive 场景的 keyWindow
// （QuartzIosBridge.m quartz_key_root_view 同款遍历口径）；legacy API 只作
// 兜底（deploymentTarget 14.0，理论不达）。
static UIWindow *quartz_rustmc_key_window(void) {
    if (@available(iOS 13.0, *)) {
        for (UIScene *scene in [UIApplication sharedApplication].connectedScenes) {
            if ([scene isKindOfClass:[UIWindowScene class]]
                && scene.activationState == UISceneActivationStateForegroundActive) {
                UIWindowScene *ws = (UIWindowScene *)scene;
                if (@available(iOS 15.0, *)) {
                    if (ws.keyWindow) return ws.keyWindow;
                }
                for (UIWindow *w in ws.windows) {
                    if (w.isKeyWindow) return w;
                }
            }
        }
    }
    #pragma clang diagnostic push
    #pragma clang diagnostic ignored "-Wdeprecated-declarations"
    return [UIApplication sharedApplication].keyWindow;
    #pragma clang diagnostic pop
}

// 主线程内联执行器：Rust 命令线程不会是主线程，但防御 dispatch_sync
// 自死锁 —— 已在主线程时直接执行。
static void quartz_rustmc_on_main(void (^block)(void)) {
    if ([NSThread isMainThread]) {
        block();
    } else {
        dispatch_sync(dispatch_get_main_queue(), block);
    }
}

// 主线程同步：建全屏 CAMetalLayer 画布视图，返回视图句柄；
// 失败返回 NULL。返回视图而非层 —— 层经 quartz_rustmc_ui_layer 单独取
// （CoreAnimationLayer 口径以 CAMetalLayer 为 Surface 目标）。
void *quartz_rustmc_ui_start(void) {
    __block void *view_ptr = NULL;
    quartz_rustmc_on_main(^{
        // 幂等重入：画布已挂窗 → 返回现有视图（正常流程 start/stop 配对，
        // 此分支仅防御 Rust 侧重试逻辑）。
        if (g_rustmc_view && g_rustmc_view.window) {
            view_ptr = (__bridge void *)g_rustmc_view;
            return;
        }

        UIWindow *window = quartz_rustmc_key_window();
        if (!window) {
            return; // NULL = 失败（app 未活跃 / 无 key window）
        }

        id<MTLDevice> device = MTLCreateSystemDefaultDevice();
        if (!device) {
            return; // NULL = 失败（模拟器 / 无 Metal 设备）
        }

        QuartzRustMcView *view = [[QuartzRustMcView alloc] initWithFrame:window.bounds];
        view.tag = 0x52555354;
        view.backgroundColor = UIColor.blackColor; // 引擎首帧前的黑场
        view.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
        view.clipsToBounds = YES;

        CAMetalLayer *layer = (CAMetalLayer *)view.layer;
        layer.device = device;
        layer.pixelFormat = MTLPixelFormatBGRA8Unorm;
        layer.framebufferOnly = YES; // 引擎只渲染不回读，允许驱动优化
        layer.frame = view.bounds;

        // 盖在 keyWindow 之上：addSubview 顶到 z 最高（高于 WebView）。
        [window addSubview:view];
        g_rustmc_view = view;

        view_ptr = (__bridge void *)view;
    });
    return view_ptr;
}

// 主线程移除画布视图并清引用；无可移除视图返回 -1。
int quartz_rustmc_ui_stop(void) {
    __block int rc = 0;
    quartz_rustmc_on_main(^{
        UIView *view = g_rustmc_view;
        // 兜底：静态引用失联（窗口重建 / 引用被清）时按固定 tag 找回。
        if (!view) {
            UIWindow *window = quartz_rustmc_key_window();
            view = [window viewWithTag:0x52555354];
        }
        if (!view) {
            rc = -1; // 未启动或已被系统回收，无可摘视图
            return;
        }
        [view removeFromSuperview];
        g_rustmc_view = nil;
    });
    return rc;
}

// 画布像素尺寸（contentsScale 已乘）：1=成功，0=无画布。引擎每帧轮询，
// 旋转 / 分屏 / 设备旋转跟随；主队列同步读（跨线程读写 bounds 禁止）。
int quartz_rustmc_ui_size(double *out_w, double *out_h) {
    __block int rc = 0;
    quartz_rustmc_on_main(^{
        UIView *view = g_rustmc_view;
        if (!view || !view.window) {
            rc = 0;
            return;
        }
        CGFloat scale = view.layer.contentsScale ?: [UIScreen mainScreen].scale ?: 1.0;
        if (out_w) *out_w = view.bounds.size.width * scale;
        if (out_h) *out_h = view.bounds.size.height * scale;
        rc = 1;
    });
    return rc;
}

// 画布 backing layer（CAMetalLayer）指针：引擎启动时取一次，用于
// wgpu SurfaceTargetUnsafe::CoreAnimationLayer。视图由本文件持有、
// ui_stop（引擎停止后）才摘除 → 生命周期安全。失败返回 NULL。
void *quartz_rustmc_ui_layer(void) {
    __block void *layer = NULL;
    quartz_rustmc_on_main(^{
        UIView *view = g_rustmc_view;
        if (view && view.window) {
            layer = (__bridge void *)view.layer;
        }
    });
    return layer;
}

// App 前台活跃探测（v0.2.62 新增）：1=Active，0=Inactive/Background。
// 引擎每帧轮询，不活跃即暂停绘制 —— 锁屏/后台时 CAMetalLayer 停止回收
// drawable，nextDrawable 永久阻塞是「引擎卡死且停不下来」的已确认根因。
// applicationState 经主线程内联执行器读取（跨线程读写该属性不合规）。
int quartz_rustmc_ui_active(void) {
    __block int active = 1;
    quartz_rustmc_on_main(^{
        UIApplicationState st = [UIApplication sharedApplication].applicationState;
        active = (st == UIApplicationStateActive) ? 1 : 0;
    });
    return active;
}
