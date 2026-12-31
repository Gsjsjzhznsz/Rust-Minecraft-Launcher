#import <UIKit/UIKit.h>

NS_ASSUME_NONNULL_BEGIN

@protocol QuartzControlsSurfaceDelegate <NSObject>
- (BOOL)quartzIsVirtualMouseEnabled;
- (void)quartzSetVirtualMouseEnabled:(BOOL)enabled;
- (float)quartzLookSensitivity;
- (void)quartzSetLookSensitivity:(float)val;
- (float)quartzCursorSensitivity;
- (void)quartzSetCursorSensitivity:(float)val;
- (void)quartzDispatchPassThroughDeltaX:(CGFloat)dx deltaY:(CGFloat)dy;
@optional
- (void)quartzToggleManualGrabbed;
- (void)quartzOverlayTouchesBegan:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event;
- (void)quartzOverlayTouchesMoved:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event;
- (void)quartzOverlayTouchesEnded:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event;
- (void)quartzOverlayTouchesCancelled:(NSSet<UITouch *> *)touches withEvent:(UIEvent *)event;
- (void)quartzUpdateNativePointerPoint:(CGPoint)pt;
@end

#ifdef __cplusplus
extern "C" {
#endif
BOOL quartz_ios_sdl3_is_active(void);
BOOL quartz_ios_is_sdl3_expected(void);
BOOL quartz_ios_is_native_pointer_hovering(void);
void quartz_ios_sdl3_send_key(int glfwKey, int action);
void quartz_ios_sdl3_send_mouse_button(int glfwButton, int action);
void quartz_ios_sdl3_send_scroll(double dx, double dy);
void quartz_ios_sdl3_send_text(const char *utf8);
#ifdef __cplusplus
}
#endif

/// iOS 原生游戏内虚拟控件叠加层（与 Android GameControls.kt 同构）：
/// 读取 Documents/quartz-game/controls/active.json 与 <id>.json，
/// 渲染摇杆、单/多组合按键、鼠标、滚轮、抽屉图层与高级功能按钮；
/// 缺省或为 classic 时自动使用内置默认摇杆布局。
@interface QuartzControlsOverlay : UIView

@property (nonatomic, weak, nullable) id<QuartzControlsSurfaceDelegate> surfaceDelegate;
@property (nonatomic, assign) BOOL sunriseMode;
@property (nonatomic, assign, readonly) BOOL isGrabbed;

- (void)reloadLayout;
- (void)setGrabbed:(BOOL)grabbed;
- (void)syncVirtualMouseBadge:(BOOL)enabled;
- (void)refreshVisibility;

@end

NS_ASSUME_NONNULL_END
