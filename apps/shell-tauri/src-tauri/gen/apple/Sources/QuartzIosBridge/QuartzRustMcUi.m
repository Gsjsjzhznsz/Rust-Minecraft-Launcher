/* Quartz Rust MC iOS UI 胶水（v0.2.59 重做：Rust 原生 MC 无 JIT / 无网页）。
 *
 * 与 QuartzIosBridge.m（Java 桥）平行、互不共享状态。本文件只负责一件事：
 * 给 quartz-rustmc 原生引擎递一块可渲染的原生画布 ——
 *   - quartz_rustmc_ui_start：主线程同步建全屏 UIView（backing layer 定制为
 *     CAMetalLayer），盖在 keyWindow 之上（z 高于启动器 WebView），返回
 *     视图句柄。引擎（rustmc_bridge.rs ios_launch → quartz-rustmc）经
 *     raw-window-handle UiKit 口径用该视图建 wgpu Surface：引擎 AOT 静态
 *     链接进 libapp.a，无 JIT、不经过任何 WebView / WebAssembly。
 *   - quartz_rustmc_ui_stop：主线程移除画布视图并清引用。
 *
 * 失败语义（Rust 侧据此报错并中止启动）：
 *   start 无 keyWindow / 无 Metal 设备 / 已在运行（幂等重入）→ 返回 NULL；
 *   stop 无可移除视图 → 返回 -1（非 0）。
 *
 * 视图 tag 固定 0x52555354（"RUST" 四字节 ASCII）：stop 时静态引用失联
 * （窗口重建 / 引用被清）可按 tag 兜底找回。
 */

#import <UIKit/UIKit.h>
#import <Metal/Metal.h>
#import <QuartzCore/CAMetalLayer.h>

// 引擎画布视图：唯一目的是把 backing layer 换成 CAMetalLayer（UIView 默认
// layerClass 是 CALayer，Metal 层必须经 layerClass 定制注入）。
@interface QuartzRustMcView : UIView
@end

@implementation QuartzRustMcView
+ (Class)layerClass {
    return [CAMetalLayer class];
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

// 主线程同步：建全屏 CAMetalLayer 画布视图，返回视图句柄（引擎侧经
// UiKitWindowHandle 口径建 Surface，backing layer 即本视图的 CAMetalLayer）；
// 失败返回 NULL。返回视图而非层 —— raw-window-handle 的 UiKit 口径以
// UIView/NSView 为窗口句柄，层由引擎侧从视图自取（view.layer 已是 CAMetalLayer）。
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
        layer.contentsScale = window.screen.scale ?: [UIScreen mainScreen].scale ?: 1.0;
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
