/* Quartz Sunrise 26.3 iOS UI 胶水（阶段二：引擎进程内接线，docs/SUNRISE.md）。
 *
 * 与 QuartzRustMcUi.m（Rust MC 体素引擎）平行、互不共享状态。引擎宿主
 * libsunrise_embed.a（crates/sunrise-embed，独立 cargo workspace + 上游补丁，
 * 见 scripts/sunrise-embed.patch）静态链入同一二进制：本文件把 CAMetalLayer
 * 与触摸交给它，渲染/事件循环全在引擎（无 winit、无窗口、无 JIT）。
 *
 *   1. quartz_sunrise_ui_start：主线程同步建全屏 UIView（layerClass =
 *      CAMetalLayer），盖在 keyWindow 之上；返回视图句柄。
 *   2. quartz_sunrise_ui_stop：主线程摘除画布视图。
 *   3. quartz_sunrise_ui_size：画布像素尺寸（contentsScale 已乘）。
 *   4. quartz_sunrise_ui_layer：backing CAMetalLayer 指针（启动时取一次）。
 *   5. quartz_sunrise_ui_active：前台活跃探测（1=Active）。
 *   6. 触摸路由（QuartzSunriseView）：
 *      - 左半屏起点 → 鼠标指针：sunrise_embed_touch（Began=按下点击，
 *        Moved=移动指针，Ended=抬起）——菜单/界面交互，与桌面鼠标一致；
 *      - 右半屏起点拖动 → 视角：sunrise_embed_turn（dx/2 度、-dy/2 度，
 *        走引擎 apply_player_turn 的桌面灵敏度口径）；
 *      - 第二根手指纵向拖动 → 滚轮：sunrise_embed_scroll（每 48px 一行）。
 *
 * 失败语义与 QuartzRustMcUi 相同：start 无 keyWindow / 无 Metal 设备 /
 * 已在运行 → NULL；stop 无可摘视图 → -1；size 无画布 → 0。
 * 视图 tag 0x53554E52（"SUNR"）：stop 兜底找回。
 */

#import <UIKit/UIKit.h>
#import <Metal/Metal.h>
#import <QuartzCore/CAMetalLayer.h>
#import "QuartzIosBridge.h"
#include "QuartzDyldBypass.h"
#include "QuartzLog.h"
#include <fcntl.h>
#include <math.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

// 动态绑定表：运行期由 sunrise_bridge.rs 在 dlopen(libsunrise_embed.dylib) 成功后注入，
// 彻底解除主二进制对静态 libsunrise_embed.a / sunrise-disabled.c 桩的链接依赖。
// phase 口径 0=Began 1=Moved 2=Ended 3=Cancelled；坐标为物理像素。
typedef void (*quartz_embed_touch_fn)(float x, float y, int phase, long pointer_id);
typedef void (*quartz_embed_scroll_fn)(float x, float y, float steps);
typedef void (*quartz_embed_turn_fn)(float dyaw, float dpitch);
typedef void (*quartz_embed_key_fn)(const char *name, int pressed);

static quartz_embed_touch_fn g_embed_touch = NULL;
static quartz_embed_scroll_fn g_embed_scroll = NULL;
static quartz_embed_turn_fn g_embed_turn = NULL;
static quartz_embed_key_fn g_embed_key = NULL;

void quartz_sunrise_ui_bind_api(
    quartz_embed_touch_fn touch_fn,
    quartz_embed_scroll_fn scroll_fn,
    quartz_embed_turn_fn turn_fn,
    quartz_embed_key_fn key_fn)
{
    g_embed_touch = touch_fn;
    g_embed_scroll = scroll_fn;
    g_embed_turn = turn_fn;
    g_embed_key = key_fn;
}

// 触摸序号发生器（触摸事件仅主线程回调 → 无竞态）。
static long g_sunrise_touch_seq = 0;

@interface QuartzSunriseView : UIView
@property (nonatomic, strong) NSMapTable<UITouch *, NSNumber *> *touchIds;
// 每指针的起点横坐标（判断左/右分区角色）与上一纵坐标（滚轮累计）。
@property (nonatomic, strong) NSMapTable<NSNumber *, NSValue *> *touchMeta; // id → {x0,y0}
@end

@implementation QuartzSunriseView
+ (Class)layerClass {
    return [CAMetalLayer class];
}

- (instancetype)initWithFrame:(CGRect)frame {
    if (self = [super initWithFrame:frame]) {
        self.touchIds = [NSMapTable strongToStrongObjectsMapTable]; // 不 copy key（v0.2.61 教训）
        self.touchMeta = [NSMapTable strongToStrongObjectsMapTable];
        self.multipleTouchEnabled = YES;
    }
    return self;
}

// 单指针路由。左半 = 鼠标；右半 = 视角拖动；第二指 = 滚轮。
- (void)routeTouch:(UITouch *)touch phase:(int)phase {
    NSNumber *idNum = [self.touchIds objectForKey:touch];
    if (!idNum && phase == 0) {
        g_sunrise_touch_seq += 1;
        idNum = @(g_sunrise_touch_seq);
        [self.touchIds setObject:idNum forKey:touch]; // MapTable：不 copy key
        CGPoint p0 = [touch locationInView:self];
        NSValue *meta = [NSValue valueWithCGPoint:p0];
        [self.touchMeta setObject:meta forKey:idNum];
    }
    if (!idNum) {
        return;
    }
    CGPoint p = [touch locationInView:self];
    CGFloat scale = self.layer.contentsScale ?: [UIScreen mainScreen].scale ?: 1.0;
    float px = (float)(p.x * scale);
    float py = (float)(p.y * scale);

    CGPoint p0 = CGPointZero;
    NSValue *meta = [self.touchMeta objectForKey:idNum];
    if (meta) p0 = meta.CGPointValue;

    BOOL isPrimary = idNum.longValue == 1; // 首个落下的指针（序号 1）
    BOOL secondFinger = !isPrimary;
    if (phase == 0) {
        secondFinger = [self.touchIds count] > 1;
    }

    if (secondFinger) {
        // 第二指：纵向拖动 → 滚轮（向上拖 = 向上滚，48px 一行）。
        if (phase == 1) {
            float steps = (float)((p0.y - p.y) / 48.0);
            if (fabsf(steps) >= 0.25f) {
                if (g_embed_scroll) g_embed_scroll(px, py, steps);
                [self.touchMeta setObject:[NSValue valueWithCGPoint:p] forKey:idNum];
            }
        }
    } else if (p0.x * scale < self.bounds.size.width * 0.5f) {
        // 左半屏 → 鼠标指针（菜单/界面/点击）。
        if (g_embed_touch) g_embed_touch(px, py, phase, idNum.longValue);
    } else {
        // 右半屏拖动 → 视角（度）：引擎 apply_player_turn 的桌面口径。
        if (phase == 1) {
            float dx = (float)(p.x - p0.x);
            float dy = (float)(p.y - p0.y);
            if (dx != 0.0f || dy != 0.0f) {
                if (g_embed_turn) g_embed_turn(dx * 0.5f, -dy * 0.5f);
                [self.touchMeta setObject:[NSValue valueWithCGPoint:p] forKey:idNum];
            }
        }
    }

    if (phase == 2 || phase == 3) {
        [self.touchIds removeObjectForKey:touch];
        [self.touchMeta removeObjectForKey:idNum];
    }
}

- (void)touchesBegan:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    for (UITouch *t in touches) [self routeTouch:t phase:0];
}

- (void)touchesMoved:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    for (UITouch *t in touches) [self routeTouch:t phase:1];
}

- (void)touchesEnded:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    for (UITouch *t in touches) [self routeTouch:t phase:2];
}

- (void)touchesCancelled:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    for (UITouch *t in touches) [self routeTouch:t phase:3];
}

@end

static UIView *g_sunrise_view = nil;

static UIWindow *quartz_sunrise_key_window(void) {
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

static void quartz_sunrise_on_main(void (^block)(void)) {
    if ([NSThread isMainThread]) {
        block();
    } else {
        dispatch_sync(dispatch_get_main_queue(), block);
    }
}

void *quartz_sunrise_ui_start(void) {
    __block void *view_ptr = NULL;
    quartz_sunrise_on_main(^{
        if (g_sunrise_view && g_sunrise_view.window) {
            view_ptr = (__bridge void *)g_sunrise_view;
            return;
        }
        UIWindow *window = quartz_sunrise_key_window();
        if (!window) {
            return;
        }
        id<MTLDevice> device = MTLCreateSystemDefaultDevice();
        if (!device) {
            return;
        }
        QuartzSunriseView *view = [[QuartzSunriseView alloc] initWithFrame:window.bounds];
        view.tag = 0x53554E52;
        view.backgroundColor = UIColor.blackColor;
        view.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
        view.clipsToBounds = YES;
        CAMetalLayer *layer = (CAMetalLayer *)view.layer;
        layer.device = device;
        layer.pixelFormat = MTLPixelFormatBGRA8Unorm;
        layer.framebufferOnly = YES;
        layer.frame = view.bounds;
        [window addSubview:view];
        g_sunrise_view = view;
        view_ptr = (__bridge void *)view;
    });
    return view_ptr;
}

int quartz_sunrise_ui_stop(void) {
    __block int rc = 0;
    quartz_sunrise_on_main(^{
        UIView *view = g_sunrise_view;
        if (!view) {
            UIWindow *window = quartz_sunrise_key_window();
            view = [window viewWithTag:0x53554E52];
        }
        if (!view) {
            rc = -1;
            return;
        }
        [view removeFromSuperview];
        g_sunrise_view = nil;
    });
    return rc;
}

int quartz_sunrise_ui_size(double *out_w, double *out_h) {
    __block int rc = 0;
    quartz_sunrise_on_main(^{
        UIView *view = g_sunrise_view;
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

void *quartz_sunrise_ui_layer(void) {
    __block void *layer = NULL;
    quartz_sunrise_on_main(^{
        UIView *view = g_sunrise_view;
        if (view && view.window) {
            layer = (__bridge void *)view.layer;
        }
    });
    return layer;
}

int quartz_sunrise_ui_active(void) {
    __block int active = 1;
    quartz_sunrise_on_main(^{
        UIApplicationState st = [UIApplication sharedApplication].applicationState;
        active = (st == UIApplicationStateActive) ? 1 : 0;
    });
    return active;
}

// ---------------------------------------------------------------------------
// 兼容 sunrise_bridge.rs 依赖的日志 / 崩溃探针 / dyld 库签名绕过 C ABI
// （Q15A 新架构将底层实现迁至 QuartzLog.c 与 QuartzDyldBypass.c）
// ---------------------------------------------------------------------------

void quartz_ios_set_log_file(const char *path) {
    if (!path || !*path) {
        return;
    }
    const char *slash = strrchr(path, '/');
    if (slash && slash > path) {
        size_t dir_len = (size_t)(slash - path);
        char dir[1024];
        if (dir_len < sizeof(dir)) {
            memcpy(dir, path, dir_len);
            dir[dir_len] = '\0';
            quartzLogStart(dir);
        }
    }
    char msg[1200];
    snprintf(msg, sizeof(msg), "[SUNRISE-iOS] engine log path=%s", path);
    quartzRenderLog(msg);
}

void quartz_ios_install_crash_hooks(const char *stage) {
    quartz_probe_install();
    char msg[256];
    snprintf(msg, sizeof(msg), "[SUNRISE-iOS] stage=%s", (stage && *stage) ? stage : "unknown");
    quartzRenderLog(msg);
}

void quartz_ios_redirect_stderr(const char *path) {
    if (!path || !*path) {
        return;
    }
    int fd = open(path, O_WRONLY | O_CREAT | O_APPEND, 0644);
    if (fd >= 0) {
        dup2(fd, STDERR_FILENO);
        close(fd);
    }
}

int quartz_ios_ensure_dyldlv(char *err_buf, int err_cap) {
    @autoreleasepool {
        if (quartz_ios_has_no_sandbox_ent() || access("/var/jb/usr/bin/trollstore", F_OK) == 0) {
            if (quartz_ios_cs_debugged()) {
                (void)quartzDyldBypassInstall();
            }
            return 0;
        }
        if (!quartz_ios_cs_debugged()) {
            const char *msg = "加载外部 Rust 26.3 引擎需要 JIT / 调试会话（请先在 StikDebug 等工具开启 JIT）";
            if (err_buf && err_cap > 0) {
                snprintf(err_buf, (size_t)err_cap, "%s", msg);
            }
            quartzRenderLog("[SUNRISE-iOS] FAIL: CS_DEBUGGED not set before dlopen");
            return -1;
        }
        int bypass = quartzDyldBypassInstall();
        if (!bypass) {
            const char *msg = "无法启用 dyld 库签名绕过（需要有效 JIT 调试会话或当前系统不支持）";
            if (err_buf && err_cap > 0) {
                snprintf(err_buf, (size_t)err_cap, "%s", msg);
            }
            quartzRenderLog("[SUNRISE-iOS] FAIL: quartzDyldBypassInstall returned 0");
            return -2;
        }
        return 0;
    }
}
