// QuartzIosBridgeSurface.m — 独立编译单元：QuartzGameSurfaceView
//
// 包含 CAMetalLayer 表面呈现、触控/虚拟鼠标、TouchController UDP 代理、
// iPadOS UIPointerInteraction 原生指针交互与硬件键盘 UIKeyCommand 快捷键。

#import "QuartzIosBridgeInternal.h"
#include <math.h>

@interface QuartzGameSurfaceView ()
@end

#if defined(__IPHONE_OS_VERSION_MAX_ALLOWED) && __IPHONE_OS_VERSION_MAX_ALLOWED >= 130400
@interface QuartzGameSurfaceView (QuartzPointerInteraction) <UIPointerInteractionDelegate>
@end
#endif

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
            UIPointerInteraction *ptrInteraction = [[UIPointerInteraction alloc] initWithDelegate:self];
            [self addInteraction:ptrInteraction];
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
    quartz_touch_controller_reset();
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
    if (touches.count > 0 && quartz_touch_controller_is_enabled()) {
        [[QuartzTouchController sharedController] handleTouchesBegan:touches inView:[self quartzTouchHostView]];
    }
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
    if (touches.count > 0 && quartz_touch_controller_is_enabled()) {
        [[QuartzTouchController sharedController] handleTouchesMoved:touches inView:[self quartzTouchHostView]];
    }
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
    if (touches.count > 0 && quartz_touch_controller_is_enabled()) {
        [[QuartzTouchController sharedController] handleTouchesEnded:touches inView:[self quartzTouchHostView]];
    }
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


#pragma mark - Hardware Keyboard UIKeyCommand

- (BOOL)canBecomeFirstResponder {
    return YES;
}

- (void)quartzDispatchHardwareGlfwKey:(int)glfwKey {
    if (quartz_ios_sdl3_is_active()) {
        quartz_ios_sdl3_send_key(glfwKey, 1);
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(30 * NSEC_PER_MSEC)), dispatch_get_main_queue(), ^{
            quartz_ios_sdl3_send_key(glfwKey, 0);
        });
    } else {
        quartz_bridge_send_key(glfwKey, 0, 1, 0);
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(30 * NSEC_PER_MSEC)), dispatch_get_main_queue(), ^{
            quartz_bridge_send_key(glfwKey, 0, 0, 0);
        });
    }
}

- (void)quartzOnKeyCommandEscape:(UIKeyCommand *)cmd {
    (void)cmd;
    [self quartzDispatchHardwareGlfwKey:256]; // GLFW_KEY_ESCAPE
}

- (void)quartzOnKeyCommandTab:(UIKeyCommand *)cmd {
    (void)cmd;
    [self quartzDispatchHardwareGlfwKey:258]; // GLFW_KEY_TAB
}

- (void)quartzOnKeyCommandF3:(UIKeyCommand *)cmd {
    (void)cmd;
    [self quartzDispatchHardwareGlfwKey:292]; // GLFW_KEY_F3
}

- (void)quartzOnKeyCommandF5:(UIKeyCommand *)cmd {
    (void)cmd;
    [self quartzDispatchHardwareGlfwKey:294]; // GLFW_KEY_F5
}

- (void)quartzOnKeyCommandF11:(UIKeyCommand *)cmd {
    (void)cmd;
    [self quartzDispatchHardwareGlfwKey:300]; // GLFW_KEY_F11
}

- (NSArray<UIKeyCommand *> *)keyCommands {
    NSMutableArray<UIKeyCommand *> *cmds = [NSMutableArray array];
    UIKeyCommand *esc = [UIKeyCommand keyCommandWithInput:UIKeyInputEscape
                                            modifierFlags:0
                                                   action:@selector(quartzOnKeyCommandEscape:)];
    UIKeyCommand *tab = [UIKeyCommand keyCommandWithInput:@"\t"
                                            modifierFlags:0
                                                   action:@selector(quartzOnKeyCommandTab:)];
    [cmds addObject:esc];
    [cmds addObject:tab];
    if (@available(iOS 13.4, *)) {
        UIKeyCommand *f3 = [UIKeyCommand keyCommandWithInput:UIKeyInputF3
                                               modifierFlags:0
                                                      action:@selector(quartzOnKeyCommandF3:)];
        UIKeyCommand *f5 = [UIKeyCommand keyCommandWithInput:UIKeyInputF5
                                               modifierFlags:0
                                                      action:@selector(quartzOnKeyCommandF5:)];
        UIKeyCommand *f11 = [UIKeyCommand keyCommandWithInput:UIKeyInputF11
                                                modifierFlags:0
                                                       action:@selector(quartzOnKeyCommandF11:)];
        [cmds addObject:f3];
        [cmds addObject:f5];
        [cmds addObject:f11];
    }
    if (@available(iOS 15.0, *)) {
        for (UIKeyCommand *c in cmds) {
            c.wantsPriorityOverSystemBehavior = YES;
        }
    }
    return cmds;
}

#pragma mark - UIPointerInteractionDelegate (iPadOS 13.4+)

- (nullable UIPointerRegion *)pointerInteraction:(UIPointerInteraction *)interaction
                                regionForRequest:(UIPointerRegionRequest *)request
                                   defaultRegion:(UIPointerRegion *)defaultRegion API_AVAILABLE(ios(13.4)) {
    (void)interaction;
    if (!gQuartzGrabbed && !(quartz_ios_is_sdl3_expected() && quartz_ios_is_sdl_direct_input_enabled())) {
        [self quartzUpdateNativePointerPoint:request.location];
    }
    return defaultRegion;
}

- (nullable UIPointerStyle *)pointerInteraction:(UIPointerInteraction *)interaction
                                 styleForRegion:(UIPointerRegion *)region API_AVAILABLE(ios(13.4)) {
    (void)interaction;
    (void)region;
    if (gQuartzGrabbed) {
        return [UIPointerStyle hiddenPointerStyle];
    }
    return nil;
}

@end
