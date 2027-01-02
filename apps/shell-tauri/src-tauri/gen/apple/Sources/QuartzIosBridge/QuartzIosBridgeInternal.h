// QuartzIosBridgeInternal.h — QuartzIosBridge 三个独立 .m 编译单元之间的内部接口
//
// 编译单元分工：
//   - QuartzIosBridge.m        : JVM 启动编排、渲染器装载、表面创建/销毁、对外 C FFI
//   - QuartzIosBridgeJvm.m     : SDL3 事件/输入桥接、dlsym/MetalFX 钩子、SDL 窗口查找
//   - QuartzIosBridgeSurface.m : QuartzGameSurfaceView（CAMetalLayer、触控/虚拟鼠标、
//                                UIPointerInteraction、UIKeyCommand、TouchController 桥接）

#import <UIKit/UIKit.h>
#import <Metal/Metal.h>
#import <QuartzCore/QuartzCore.h>
#import "QuartzIosBridge.h"
#import "QuartzControlsOverlay.h"
#import "QuartzLifecycle.h"
#import "QuartzMetalFX.h"
#import "QuartzGameController.h"
#import "QuartzTouchController.h"

NS_ASSUME_NONNULL_BEGIN

#define QLOG(fmt, ...) quartz_ios_log_line([NSString stringWithFormat:(fmt), ##__VA_ARGS__])

// ---------------------------------------------------------------------------
// Rust 桥接外部符号（由 crates/quartz-bridge 导出）
// ---------------------------------------------------------------------------
extern int quartz_bridge_ios_set_surface(void *layer, void * _Nullable iosurface, int width, int height);
extern void quartz_bridge_ios_clear_surface(void);
extern void quartz_bridge_send_cursor_pos(float x, float y);
extern void quartz_bridge_send_mouse_button(int button, int action, int mods);
extern void quartz_bridge_send_screen_size(int width, int height);
extern void quartz_bridge_send_key(int key, int scancode, int action, int mods);
extern int quartz_bridge_is_grabbed(void);

// ---------------------------------------------------------------------------
// QuartzIosBridge.m 导出的内部状态与辅助函数
// ---------------------------------------------------------------------------
extern const int kQuartzGlfwPress;
extern const int kQuartzGlfwRelease;
extern const int kQuartzGlfwMouseButtonLeft;
extern const int kQuartzGlfwMouseButtonRight;

extern void * _Nullable gQuartzPrimaryTouchId;
extern void * _Nullable gQuartzSecondaryTouchId;
extern BOOL gQuartzVirtualMouseEnabled;
extern BOOL gQuartzHwPointerActive;
extern BOOL gQuartzGrabbed;
extern CGPoint gQuartzCursorPt;
extern BOOL gQuartzCursorInit;
extern CGPoint gQuartzVirtualXY;
extern float gQuartzLookSensitivity;
extern float gQuartzCursorSensitivity;
extern CGPoint gQuartzDownPt;
extern CGPoint gQuartzLastPt;
extern BOOL gQuartzMoved;
extern BOOL gQuartzDoubleTapDragging;
extern NSTimeInterval gQuartzLastTapUpAt;

@class QuartzGameSurfaceView;
extern QuartzGameSurfaceView * _Nullable gQuartzSurfaceView;

extern void quartz_ios_log_line(NSString *line);
extern void quartz_load_touch_settings(void);
extern BOOL quartz_ios_is_sdl_direct_input_enabled(void);

// ---------------------------------------------------------------------------
// QuartzIosBridgeJvm.m 导出的内部状态与 SDL3 桥接函数
// ---------------------------------------------------------------------------
extern __weak UIWindow * _Nullable gQuartzMinimizedSdlWindow;
extern void * _Nullable gQzSdlCapturedWindow;
extern volatile BOOL gQzAppBackgrounded;
extern CFTimeInterval gQuartzLastNativeHoverTs;
extern BOOL gQuartzPrimaryTouchIsIndirect;

extern UIWindow * _Nullable quartz_find_sdl_window(void);
extern void quartz_install_sdl_metalfx_layer_hook(void);
extern void quartz_install_sdl3_dlsym_hooks(void);
extern BOOL quartz_sdl3_ensure_symbols(void);
extern BOOL quartz_sdl3_push_quit_event(void);
extern BOOL quartz_sdl3_is_relative_mouse_mode(void);
extern void quartz_sdl3_sync_window_size(BOOL force);
extern void quartz_sdl3_push_focus_events(void);
extern void quartz_sdl3_push_mouse_motion_pt(CGPoint pt, CGFloat relPtX, CGFloat relPtY);
extern void quartz_sdl3_push_mouse_motion(float dx, float dy);

// ---------------------------------------------------------------------------
// QuartzGameSurfaceView（定义在 QuartzIosBridgeSurface.m）
// ---------------------------------------------------------------------------
@interface QuartzGameSurfaceView : UIView <QuartzControlsSurfaceDelegate>
@property (nonatomic, strong, nullable) CADisplayLink *displayLink;
@property (nonatomic, strong, nullable) QuartzControlsOverlay *controlsOverlay;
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

NS_ASSUME_NONNULL_END
