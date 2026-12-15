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
@end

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

@end

NS_ASSUME_NONNULL_END
