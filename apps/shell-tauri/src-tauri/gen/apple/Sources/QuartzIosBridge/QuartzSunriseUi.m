/* Quartz Sunrise 26.3 iOS UI 胶水（阶段二：引擎进程内接线，docs/SUNRISE.md）。
 *
 * 与 QuartzRustMcUi.m（Rust MC 体素引擎）平行、互不共享状态。引擎宿主
 * libsunrise_embed.a（crates/sunrise-embed）静态链入同一二进制：本文件把
 * CAMetalLayer 与触摸交给它，渲染/事件循环全在引擎。
 *
 *   1. quartz_sunrise_ui_start：主线程同步建全屏 UIView（layerClass =
 *      CAMetalLayer），盖在 keyWindow 之上；返回视图句柄。
 *   2. quartz_sunrise_ui_stop：主线程摘除画布视图。
 *   3. quartz_sunrise_ui_size：画布像素尺寸（contentsScale 已乘）。
 *   4. quartz_sunrise_ui_layer：backing CAMetalLayer 指针（启动时取一次）。
 *   5. quartz_sunrise_ui_active：前台活跃探测（1=Active）。
 *   6. 触摸路由（QuartzSunriseView，对齐 Java 版虚拟鼠标与直触双模式）：
 *      - virtualMouseEnabled == YES（默认，读取 quartz-settings.json）：
 *        全屏作为触控板相对拖动虚拟鼠标光标（PHASE_HOVER=4，按下不瞬移/不按左键），
 *        单指轻点左键单击、双击按住拖拽、双指轻点右键、双指纵向拖动滚轮；
 *      - virtualMouseEnabled == NO：
 *        左半屏起点直接触碰鼠标（sunrise_embed_touch），右半屏拖动转视角
 *        （sunrise_embed_turn），第二指纵向拖动触发滚轮（sunrise_embed_scroll）。
 *
 * 视图 tag 0x53554E52（"SUNR"）：stop 与切回启动器兜底找回。
 */

#import <UIKit/UIKit.h>
#import <Metal/Metal.h>
#import <QuartzCore/CAMetalLayer.h>
#import "QuartzMetalFX.h"
#import "QuartzControlsOverlay.h"
#include <dlfcn.h>
#include <math.h>

// 引擎宿主导出（crates/sunrise-embed lib.rs，#[no_mangle] pub extern "C"）。
// phase 口径 0=Began 1=Moved 2=Ended 3=Cancelled 4=Hover；坐标为物理像素。
static void *gQuartzSunriseEngineHandle = NULL;
void quartz_sunrise_ui_set_engine_handle(void *handle) {
    gQuartzSunriseEngineHandle = handle;
}
void *quartz_sunrise_ui_sym(const char *name) {
    void *h = gQuartzSunriseEngineHandle ? gQuartzSunriseEngineHandle : RTLD_DEFAULT;
    return dlsym(h, name);
}
static inline void *quartz_sunrise_sym(const char *name) {
    return quartz_sunrise_ui_sym(name);
}
static void quartz_sunrise_send_touch(float x, float y, int phase, long pointer_id) {
    typedef void (*fn_t)(float, float, int, long);
    fn_t fn = (fn_t)quartz_sunrise_sym("sunrise_embed_touch");
    if (fn) fn(x, y, phase, pointer_id);
}
static void quartz_sunrise_send_scroll(float x, float y, float steps) {
    typedef void (*fn_t)(float, float, float);
    fn_t fn = (fn_t)quartz_sunrise_sym("sunrise_embed_scroll");
    if (fn) fn(x, y, steps);
}
static void quartz_sunrise_send_turn(float dyaw, float dpitch) {
    typedef void (*fn_t)(float, float);
    fn_t fn = (fn_t)quartz_sunrise_sym("sunrise_embed_turn");
    if (fn) fn(dyaw, dpitch);
}
static void quartz_sunrise_send_resize(uint32_t w, uint32_t h) {
    typedef void (*fn_t)(uint32_t, uint32_t);
    fn_t fn = (fn_t)quartz_sunrise_sym("sunrise_embed_resize");
    if (fn) fn(w, h);
}
static void quartz_sunrise_send_mouse(int button, int pressed) {
    typedef void (*fn_t)(int, int);
    fn_t fn = (fn_t)quartz_sunrise_sym("sunrise_embed_mouse");
    if (fn) fn(button, pressed);
}
static int quartz_sunrise_query_grabbed(void) {
    typedef int (*fn_t)(void);
    fn_t fn = (fn_t)quartz_sunrise_sym("sunrise_embed_is_grabbed");
    if (!fn) return -1; // 旧版缓存 dylib 尚无此导出符号
    return fn() ? 1 : 0;
}

@interface QuartzSunriseView : UIView <QuartzControlsSurfaceDelegate>
@property (nonatomic, strong) QuartzControlsOverlay *controlsOverlay;
@property (nonatomic, assign) BOOL virtualMouseEnabled;
@property (nonatomic, assign) float lookSensitivity;
@property (nonatomic, assign) float cursorSensitivity;
@end

@implementation QuartzSunriseView {
    CADisplayLink *_grabPollLink;
    BOOL _isGrabbed;

    // 菜单虚拟鼠标状态（_isGrabbed == NO && _virtualMouseEnabled == YES）
    void *_vmPrimaryTouchId;
    CGPoint _vmCursorPt;
    BOOL _vmCursorInit;
    BOOL _hwPointerActive;
    CGPoint _vmDownPt;
    CGPoint _vmLastPt;
    BOOL _vmMoved;
    BOOL _vmDoubleTapDragging;
    NSTimeInterval _vmLastTapUpAt;
    void *_vmSecondTouchId;
    CGFloat _vmSecondLastY;
    BOOL _vmSecondMoved;

    // 菜单直触状态（_isGrabbed == NO && _virtualMouseEnabled == NO）
    void *_directPrimaryTouchId;
    void *_directSecondTouchId;
    CGFloat _directSecondLastY;

    // 游戏内视角 + 攻击/使用状态（_isGrabbed == YES，不受虚拟鼠标开关影响）
    void *_gameLookTouchId;
    CGPoint _gameLookDownPt;
    CGPoint _gameLookLastPt;
    NSTimeInterval _gameLookDownAt;
    BOOL _gameLookMoved;
    void *_gameSecondTouchId;
}

+ (Class)layerClass {
    return [QuartzMetalFXLayer class];
}

- (instancetype)initWithFrame:(CGRect)frame {
    if (self = [super initWithFrame:frame]) {
        self.multipleTouchEnabled = YES;
        _virtualMouseEnabled = YES;
        _isGrabbed = NO;
        _lookSensitivity = 1.0f;
        _cursorSensitivity = 1.0f;
        [self loadTouchSettings];
        QuartzControlsOverlay *overlay = [[QuartzControlsOverlay alloc] initWithFrame:self.bounds];
        overlay.autoresizingMask = UIViewAutoresizingFlexibleWidth | UIViewAutoresizingFlexibleHeight;
        overlay.sunriseMode = YES;
        overlay.surfaceDelegate = self;
        [self addSubview:overlay];
        self.controlsOverlay = overlay;
        [overlay syncVirtualMouseBadge:_virtualMouseEnabled];
        // 初始处于标题/菜单界面（grabbed = NO），后续由引擎 sunrise_embed_is_grabbed() 自动驱动，
        // 绝不随虚拟鼠标开关反向切换控件图层。
        [overlay setGrabbed:NO];
        [self updateCursorVisual];

        _grabPollLink = [CADisplayLink displayLinkWithTarget:self selector:@selector(pollGrabbedState)];
        if (@available(iOS 10.0, *)) {
            _grabPollLink.preferredFramesPerSecond = 15;
        }
        [_grabPollLink addToRunLoop:[NSRunLoop mainRunLoop] forMode:NSRunLoopCommonModes];
    }
    return self;
}

- (void)willMoveToSuperview:(UIView *)newSuperview {
    [super willMoveToSuperview:newSuperview];
    if (newSuperview == nil && _grabPollLink) {
        [_grabPollLink invalidate];
        _grabPollLink = nil;
    }
}

- (void)dealloc {
    if (_grabPollLink) {
        [_grabPollLink invalidate];
        _grabPollLink = nil;
    }
}

- (void)resetActiveTouches {
    if (_vmDoubleTapDragging) {
        CGFloat scale = [self displayScale];
        quartz_sunrise_send_touch((float)(_vmCursorPt.x * scale), (float)(_vmCursorPt.y * scale), 2 /* PHASE_ENDED */, 1);
        _vmDoubleTapDragging = NO;
    }
    if (_gameSecondTouchId != NULL) {
        quartz_sunrise_send_mouse(1, 0);
        _gameSecondTouchId = NULL;
    }
    _vmPrimaryTouchId = NULL;
    _vmSecondTouchId = NULL;
    _directPrimaryTouchId = NULL;
    _directSecondTouchId = NULL;
    _gameLookTouchId = NULL;
}

- (void)pollGrabbedState {
    int state = quartz_sunrise_query_grabbed();
    if (state < 0) return; // 旧版 dylib 未导出 sunrise_embed_is_grabbed，保留用户手动切换状态
    BOOL grabbed = (state != 0);
    if (grabbed != _isGrabbed) {
        _isGrabbed = grabbed;
        [self resetActiveTouches];
        [self.controlsOverlay setGrabbed:grabbed];
        [self updateCursorVisual];
    }
}

- (void)quartzToggleManualGrabbed {
    _isGrabbed = !_isGrabbed;
    [self resetActiveTouches];
    [self.controlsOverlay setGrabbed:_isGrabbed];
    [self updateCursorVisual];
}

- (void)layoutSubviews {
    [super layoutSubviews];
    CGFloat scale = self.window.screen.scale ?: [UIScreen mainScreen].scale ?: 1.0;
    CGSize sz = self.bounds.size;
    uint32_t pw = (uint32_t)lround(sz.width * scale);
    uint32_t ph = (uint32_t)lround(sz.height * scale);
    if (pw > 0 && ph > 0) {
        QuartzMetalFXLayer *ml = (QuartzMetalFXLayer *)self.layer;
        ml.contentsScale = scale;
        CGSize prevNative = ml.quartzNativeDrawableSize;
        if ((uint32_t)lround(prevNative.width) != pw || (uint32_t)lround(prevNative.height) != ph) {
            [ml quartzSetNativeDrawableSize:CGSizeMake((CGFloat)pw, (CGFloat)ph)];
            CGSize renderSz = ml.drawableSize;
            uint32_t rw = (uint32_t)lround(renderSz.width);
            uint32_t rh = (uint32_t)lround(renderSz.height);
            quartz_sunrise_send_resize(rw > 0 ? rw : pw, rh > 0 ? rh : ph);
        }
    }
}

#pragma mark - QuartzControlsSurfaceDelegate

- (BOOL)quartzIsVirtualMouseEnabled {
    return _virtualMouseEnabled;
}

- (void)quartzSetVirtualMouseEnabled:(BOOL)enabled {
    _virtualMouseEnabled = enabled;
    [self resetActiveTouches];
    [self updateCursorVisual];
}

- (float)quartzLookSensitivity {
    return _lookSensitivity;
}

- (void)quartzSetLookSensitivity:(float)val {
    _lookSensitivity = fminf(4.0f, fmaxf(0.2f, val));
}

- (float)quartzCursorSensitivity {
    return _cursorSensitivity;
}

- (void)quartzSetCursorSensitivity:(float)val {
    _cursorSensitivity = fminf(4.0f, fmaxf(0.2f, val));
}

- (void)quartzDispatchPassThroughDeltaX:(CGFloat)dx deltaY:(CGFloat)dy {
    if (!_isGrabbed) {
        if (!_vmCursorInit) {
            _vmCursorPt = CGPointMake(self.bounds.size.width * 0.5, self.bounds.size.height * 0.5);
            _vmCursorInit = YES;
        }
        _hwPointerActive = YES;
        _vmCursorPt.x = MIN(MAX(0.0, _vmCursorPt.x + dx * _cursorSensitivity), MAX(1.0, self.bounds.size.width));
        _vmCursorPt.y = MIN(MAX(0.0, _vmCursorPt.y + dy * _cursorSensitivity), MAX(1.0, self.bounds.size.height));
        [self updateCursorVisual];
        CGFloat scale = [self displayScale];
        quartz_sunrise_send_touch((float)(_vmCursorPt.x * scale), (float)(_vmCursorPt.y * scale), 4 /* PHASE_HOVER */, 1);
    } else {
        float tx = (float)(dx * _lookSensitivity * 0.5);
        float ty = (float)(dy * _lookSensitivity * 0.5);
        if (tx != 0.0f || ty != 0.0f) {
            quartz_sunrise_send_turn(tx, ty);
        }
    }
}

- (void)loadTouchSettings {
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
        _virtualMouseEnabled = [dict[@"virtualMouseEnabled"] boolValue];
    }
    if ([dict[@"lookSensitivity"] isKindOfClass:[NSNumber class]]) {
        float v = [dict[@"lookSensitivity"] floatValue];
        _lookSensitivity = fminf(4.0f, fmaxf(0.2f, v));
    }
    if ([dict[@"cursorSensitivity"] isKindOfClass:[NSNumber class]]) {
        float v = [dict[@"cursorSensitivity"] floatValue];
        _cursorSensitivity = fminf(4.0f, fmaxf(0.2f, v));
    }
}

- (CGFloat)displayScale {
    CGFloat base = self.layer.contentsScale ?: [UIScreen mainScreen].scale ?: 1.0;
    CGSize bsz = self.bounds.size;
    if (bsz.width > 0.0 && [self.layer isKindOfClass:[CAMetalLayer class]]) {
        CGSize rsz = ((CAMetalLayer *)self.layer).drawableSize;
        if (rsz.width >= 64.0) {
            return rsz.width / bsz.width;
        }
    }
    return base;
}

- (CAShapeLayer *)ensureCursorLayer {
    CAShapeLayer *cursor = (CAShapeLayer *)[self.layer valueForKey:@"quartzSunriseCursorLayer"];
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
        [self.layer addSublayer:cursor];
        [self.layer setValue:cursor forKey:@"quartzSunriseCursorLayer"];
    }
    return cursor;
}

- (void)updateCursorVisual {
    CAShapeLayer *cursor = [self ensureCursorLayer];
    cursor.hidden = _isGrabbed || (!_virtualMouseEnabled && !_hwPointerActive);
    [CATransaction begin];
    [CATransaction setDisableActions:YES];
    cursor.position = _vmCursorPt;
    [CATransaction commit];
}

// ---------------------------------------------------------------------------
// 模式 A：虚拟鼠标开启（对齐 Java 版触控板相对拖动 + 轻点点击）
// ---------------------------------------------------------------------------

- (void)handleVirtualMouseBegan:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    (void)event;
    if (!_vmCursorInit) {
        _vmCursorPt = CGPointMake(self.bounds.size.width * 0.5, self.bounds.size.height * 0.5);
        _vmCursorInit = YES;
        [self updateCursorVisual];
    }
    CGFloat scale = [self displayScale];
    for (UITouch *t in touches) {
        if (_vmPrimaryTouchId == NULL) {
            _vmPrimaryTouchId = (__bridge void *)t;
            CGPoint loc = [t locationInView:self];
            _vmDownPt = loc;
            _vmLastPt = loc;
            _vmMoved = NO;
            _vmDoubleTapDragging = NO;
            [self updateCursorVisual];
            quartz_sunrise_send_touch((float)(_vmCursorPt.x * scale), (float)(_vmCursorPt.y * scale), 4 /* PHASE_HOVER */, 1);
            NSTimeInterval now = CACurrentMediaTime();
            if (_vmLastTapUpAt > 0 && (now - _vmLastTapUpAt) <= 0.26) {
                _vmDoubleTapDragging = YES;
                quartz_sunrise_send_touch((float)(_vmCursorPt.x * scale), (float)(_vmCursorPt.y * scale), 0 /* PHASE_BEGAN */, 1);
            }
        } else if (_vmSecondTouchId == NULL) {
            _vmSecondTouchId = (__bridge void *)t;
            _vmSecondLastY = [t locationInView:self].y;
            _vmSecondMoved = NO;
        }
    }
}

- (void)handleVirtualMouseMoved:(NSSet<UITouch *> *)touches {
    CGFloat scale = [self displayScale];
    for (UITouch *t in touches) {
        if ((__bridge void *)t == _vmSecondTouchId) {
            CGFloat y = [t locationInView:self].y;
            if (fabs(y - _vmSecondLastY) > 6.0) {
                _vmSecondMoved = YES;
            }
            float steps = (float)((_vmSecondLastY - y) / 48.0);
            if (fabsf(steps) >= 0.25f) {
                quartz_sunrise_send_scroll((float)(_vmCursorPt.x * scale), (float)(_vmCursorPt.y * scale), steps);
                _vmSecondLastY = y;
            }
        } else if ((__bridge void *)t == _vmPrimaryTouchId) {
            CGPoint loc = [t locationInView:self];
            if (fabs(loc.x - _vmDownPt.x) > 8.0 || fabs(loc.y - _vmDownPt.y) > 8.0) {
                _vmMoved = YES;
            }
            CGFloat dx = (loc.x - _vmLastPt.x) * _cursorSensitivity;
            CGFloat dy = (loc.y - _vmLastPt.y) * _cursorSensitivity;
            _vmLastPt = loc;
            _vmCursorPt.x = MIN(MAX(0.0, _vmCursorPt.x + dx), MAX(1.0, self.bounds.size.width));
            _vmCursorPt.y = MIN(MAX(0.0, _vmCursorPt.y + dy), MAX(1.0, self.bounds.size.height));
            [self updateCursorVisual];
            int phase = _vmDoubleTapDragging ? 1 /* PHASE_MOVED */ : 4 /* PHASE_HOVER */;
            quartz_sunrise_send_touch((float)(_vmCursorPt.x * scale), (float)(_vmCursorPt.y * scale), phase, 1);
        }
    }
}

- (void)handleVirtualMouseEnded:(NSSet<UITouch *> *)touches {
    CGFloat scale = [self displayScale];
    for (UITouch *t in touches) {
        if ((__bridge void *)t == _vmSecondTouchId) {
            if (!_vmSecondMoved && !_vmMoved) {
                quartz_sunrise_send_touch((float)(_vmCursorPt.x * scale), (float)(_vmCursorPt.y * scale), 4 /* PHASE_HOVER */, 1);
                quartz_sunrise_send_mouse(1, 1);
                quartz_sunrise_send_mouse(1, 0);
            }
            _vmSecondTouchId = NULL;
        } else if ((__bridge void *)t == _vmPrimaryTouchId) {
            if (_vmDoubleTapDragging) {
                quartz_sunrise_send_touch((float)(_vmCursorPt.x * scale), (float)(_vmCursorPt.y * scale), 2 /* PHASE_ENDED */, 1);
                _vmDoubleTapDragging = NO;
                _vmLastTapUpAt = 0;
            } else if (!_vmMoved && _vmSecondTouchId == NULL) {
                float cx = (float)(_vmCursorPt.x * scale);
                float cy = (float)(_vmCursorPt.y * scale);
                quartz_sunrise_send_touch(cx, cy, 0 /* PHASE_BEGAN */, 1);
                quartz_sunrise_send_touch(cx, cy, 2 /* PHASE_ENDED */, 1);
                _vmLastTapUpAt = CACurrentMediaTime();
            }
            _vmPrimaryTouchId = NULL;
        }
    }
}

// ---------------------------------------------------------------------------
// 模式 B：菜单直触模式（_isGrabbed == NO && _virtualMouseEnabled == NO）
// ---------------------------------------------------------------------------

- (void)handleDirectMenuTouch:(UITouch *)touch phase:(int)phase {
    void *tid = (__bridge void *)touch;
    CGPoint p = [touch locationInView:self];
    CGFloat scale = [self displayScale];
    float px = (float)(p.x * scale);
    float py = (float)(p.y * scale);

    if (phase == 0) {
        if (_directPrimaryTouchId == NULL) {
            _directPrimaryTouchId = tid;
            quartz_sunrise_send_touch(px, py, 0 /* PHASE_BEGAN */, 1);
        } else if (_directSecondTouchId == NULL && tid != _directPrimaryTouchId) {
            _directSecondTouchId = tid;
            _directSecondLastY = p.y;
        }
        return;
    }

    if (tid == _directPrimaryTouchId) {
        quartz_sunrise_send_touch(px, py, phase, 1);
        if (phase == 2 || phase == 3) {
            _directPrimaryTouchId = NULL;
        }
    } else if (tid == _directSecondTouchId) {
        if (phase == 1) {
            float steps = (float)((_directSecondLastY - p.y) / 48.0);
            if (fabsf(steps) >= 0.25f) {
                quartz_sunrise_send_scroll(px, py, steps);
                _directSecondLastY = p.y;
            }
        } else if (phase == 2 || phase == 3) {
            _directSecondTouchId = NULL;
        }
    }
}

// ---------------------------------------------------------------------------
// 模式 C：游戏内操作模式（_isGrabbed == YES，全屏拖动转视角 + 轻点左键 + 第二指右键）
// ---------------------------------------------------------------------------

- (void)handleGameTouchesBegan:(NSSet<UITouch *> *)touches {
    for (UITouch *t in touches) {
        void *tid = (__bridge void *)t;
        CGPoint p = [t locationInView:self];
        if (_gameLookTouchId == NULL) {
            _gameLookTouchId = tid;
            _gameLookDownPt = p;
            _gameLookLastPt = p;
            _gameLookDownAt = CACurrentMediaTime();
            _gameLookMoved = NO;
        } else if (_gameSecondTouchId == NULL && tid != _gameLookTouchId) {
            _gameSecondTouchId = tid;
            quartz_sunrise_send_mouse(1, 1); // 右键按下（放置/使用）
        }
    }
}

- (void)handleGameTouchesMoved:(NSSet<UITouch *> *)touches {
    for (UITouch *t in touches) {
        if ((__bridge void *)t == _gameLookTouchId) {
            CGPoint p = [t locationInView:self];
            CGFloat dx = p.x - _gameLookLastPt.x;
            CGFloat dy = p.y - _gameLookLastPt.y;
            _gameLookLastPt = p;
            if (!_gameLookMoved && hypot(p.x - _gameLookDownPt.x, p.y - _gameLookDownPt.y) > 8.0) {
                _gameLookMoved = YES;
            }
            if (dx != 0.0 || dy != 0.0) {
                float yaw = (float)(dx * _lookSensitivity * 0.45);
                float pitch = (float)(dy * _lookSensitivity * 0.45);
                quartz_sunrise_send_turn(yaw, pitch);
            }
        }
    }
}

- (void)handleGameTouchesEnded:(NSSet<UITouch *> *)touches cancelled:(BOOL)cancelled {
    for (UITouch *t in touches) {
        void *tid = (__bridge void *)t;
        if (tid == _gameSecondTouchId) {
            quartz_sunrise_send_mouse(1, 0);
            _gameSecondTouchId = NULL;
        } else if (tid == _gameLookTouchId) {
            NSTimeInterval dt = CACurrentMediaTime() - _gameLookDownAt;
            if (!cancelled && !_gameLookMoved && dt < 0.25 && _gameSecondTouchId == NULL) {
                quartz_sunrise_send_mouse(0, 1);
                dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(45 * NSEC_PER_MSEC)),
                               dispatch_get_main_queue(), ^{
                    quartz_sunrise_send_mouse(0, 0);
                });
            }
            _gameLookTouchId = NULL;
        }
    }
}

extern BOOL quartz_ios_has_hardware_mouse(void);

static NSSet<UITouch *> *quartz_sunrise_filter_touches(NSSet<UITouch *> *touches) {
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
    touches = quartz_sunrise_filter_touches(touches);
    if (touches.count == 0) return;
    if (_isGrabbed) {
        [self handleGameTouchesBegan:touches];
        return;
    }
    if (_virtualMouseEnabled) {
        [self handleVirtualMouseBegan:touches withEvent:event];
        return;
    }
    for (UITouch *t in touches) [self handleDirectMenuTouch:t phase:0];
}

- (void)touchesMoved:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    (void)event;
    touches = quartz_sunrise_filter_touches(touches);
    if (touches.count == 0) return;
    if (_isGrabbed) {
        [self handleGameTouchesMoved:touches];
        return;
    }
    if (_virtualMouseEnabled) {
        [self handleVirtualMouseMoved:touches];
        return;
    }
    for (UITouch *t in touches) [self handleDirectMenuTouch:t phase:1];
}

- (void)touchesEnded:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    (void)event;
    touches = quartz_sunrise_filter_touches(touches);
    if (touches.count == 0) return;
    if (_isGrabbed) {
        [self handleGameTouchesEnded:touches cancelled:NO];
        return;
    }
    if (_virtualMouseEnabled) {
        [self handleVirtualMouseEnded:touches];
        return;
    }
    for (UITouch *t in touches) [self handleDirectMenuTouch:t phase:2];
}

- (void)touchesCancelled:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event {
    (void)event;
    touches = quartz_sunrise_filter_touches(touches);
    if (touches.count == 0) return;
    if (_isGrabbed) {
        [self handleGameTouchesEnded:touches cancelled:YES];
        return;
    }
    if (_virtualMouseEnabled) {
        [self handleVirtualMouseEnded:touches];
        return;
    }
    for (UITouch *t in touches) [self handleDirectMenuTouch:t phase:3];
}

@end

static UIView *g_sunrise_view = nil;

static UIWindow *quartz_sunrise_key_window(void) {
    UIWindow *fallback = nil;
    if (@available(iOS 13.0, *)) {
        for (UIScene *scene in [UIApplication sharedApplication].connectedScenes) {
            if (![scene isKindOfClass:[UIWindowScene class]]) continue;
            UIWindowScene *ws = (UIWindowScene *)scene;
            UIWindow *cand = nil;
            if (@available(iOS 15.0, *)) {
                cand = ws.keyWindow ?: ws.windows.firstObject;
            } else {
                for (UIWindow *w in ws.windows) {
                    if (w.isKeyWindow) { cand = w; break; }
                }
                if (!cand) cand = ws.windows.firstObject;
            }
            if (!cand) continue;
            if (scene.activationState == UISceneActivationStateForegroundActive) {
                return cand;
            }
            if (!fallback && scene.activationState == UISceneActivationStateForegroundInactive) {
                fallback = cand;
            }
        }
    }
    if (fallback) return fallback;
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
        QuartzMetalFXLayer *layer = (QuartzMetalFXLayer *)view.layer;
        CGFloat scale = window.screen.scale ?: [UIScreen mainScreen].scale ?: 1.0;
        layer.device = device;
        layer.pixelFormat = MTLPixelFormatBGRA8Unorm;
        layer.contentsScale = scale;
        layer.frame = view.bounds;
        [layer quartzReloadUpscaleConfigFromEnv];
        layer.framebufferOnly = !layer.quartzUpscaleEnabled;
        CGSize nativeSz = CGSizeMake(round(view.bounds.size.width * scale), round(view.bounds.size.height * scale));
        if (nativeSz.width >= 64.0 && nativeSz.height >= 64.0) {
            [layer quartzSetNativeDrawableSize:nativeSz];
        }
        [window addSubview:view];
        [window bringSubviewToFront:view];
        [window endEditing:YES];
        [window makeKeyAndVisible];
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
        CGSize rsz = CGSizeMake(view.bounds.size.width * scale, view.bounds.size.height * scale);
        if ([view.layer isKindOfClass:[CAMetalLayer class]]) {
            CGSize dsz = ((CAMetalLayer *)view.layer).drawableSize;
            if (dsz.width >= 64.0 && dsz.height >= 64.0) {
                rsz = dsz;
            }
        }
        if (out_w) *out_w = rsz.width;
        if (out_h) *out_h = rsz.height;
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
