#import <UIKit/UIKit.h>

@class QuartzControlsOverlay;

NS_ASSUME_NONNULL_BEGIN

/// Unified iOS physical peripheral manager (MFi/Xbox/DualSense GCController + GCMouse + GCKeyboard).
/// Routes gamepad sticks/buttons (with customizable remapping, CoreHaptics rumble, and GCMotion/CoreMotion gyro),
/// physical mouse deltas/buttons/scroll (with iPadOS pointer lock), and hardware keyboard keys/text
/// directly into the active QuartzControlsOverlay (supporting Java Edition, SDL3, Horizon, and Sunrise).
@interface QuartzGameControllerManager : NSObject

+ (instancetype)shared;

/// Attach to the currently active game overlay (weak reference).
- (void)attachOverlay:(QuartzControlsOverlay *)overlay;

/// Detach if the given overlay is currently active.
- (void)detachOverlay:(QuartzControlsOverlay *)overlay;

/// Returns YES if at least one physical gamepad, mouse, or keyboard is currently connected.
- (BOOL)hasConnectedGamepad;
- (BOOL)hasConnectedMouse;
- (BOOL)hasConnectedKeyboard;

/// Returns YES when the active game overlay wants iPadOS hardware pointer lock
/// so GCMouse delivers raw relative deltas and right/middle clicks.
- (BOOL)shouldLockPointer;

/// Returns YES when touch controls should be automatically hidden because an enabled
/// physical keyboard, mouse, or gamepad is connected and autoHideTouchControls is enabled.
- (BOOL)shouldAutoHideTouchControls;

/// Reload user input preferences from quartz-input-settings.json.
- (void)reloadInputSettings;

/// Request UIKit to re-query prefersPointerLocked on active window root view controllers.
- (void)updatePointerLock;

/// Returns YES if native pointer capture is enabled in user input settings.
- (BOOL)isPointerCaptureEnabled;

/// Returns YES if SDL3 direct input passthrough is enabled in user input settings.
- (BOOL)isSdlDirectInputEnabled;

/// Trigger controller rumble via CoreHaptics (low/high intensity in [0, 1], duration in ms).
- (void)triggerRumbleLow:(float)low high:(float)high durationMs:(uint32_t)durationMs;

/// Override a gamepad button binding at runtime (>0: GLFW key, -1/-2/-3: LMB/RMB/MMB, -10/-11: scroll up/down).
- (void)setGamepadBinding:(NSString *)buttonName targetCode:(int)targetCode;

/// Reset all custom gamepad button bindings back to defaults.
- (void)resetGamepadBindings;

/// Enable or disable gyroscope camera aiming (uses DualSense/controller GCMotion or device CoreMotion).
- (void)setGyroEnabled:(BOOL)enabled sensitivity:(float)sensitivity;

@end

#ifdef __cplusplus
extern "C" {
#endif
BOOL quartz_ios_has_hardware_mouse(void);
BOOL quartz_ios_is_pointer_capture_enabled(void);
BOOL quartz_ios_is_sdl_direct_input_enabled(void);
void quartz_ios_controller_rumble(float low, float high, uint32_t duration_ms);
void quartz_ios_controller_set_binding(const char * _Nullable button_name, int target_code);
void quartz_ios_controller_reset_bindings(void);
void quartz_ios_gyro_set_enabled(BOOL enabled, float sensitivity);
#ifdef __cplusplus
}
#endif

NS_ASSUME_NONNULL_END
