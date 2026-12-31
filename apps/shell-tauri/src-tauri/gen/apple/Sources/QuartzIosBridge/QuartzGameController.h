#import <UIKit/UIKit.h>

@class QuartzControlsOverlay;

NS_ASSUME_NONNULL_BEGIN

/// Unified iOS physical peripheral manager (MFi/Xbox/DualSense GCController + GCMouse + GCKeyboard).
/// Routes gamepad sticks/buttons, physical mouse deltas/buttons/scroll (with iPadOS pointer lock),
/// and hardware keyboard keys/text directly into the active QuartzControlsOverlay
/// (supporting Java Edition, SDL3, Horizon, and Sunrise).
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

@end

#ifdef __cplusplus
extern "C" {
#endif
BOOL quartz_ios_has_hardware_mouse(void);
BOOL quartz_ios_is_pointer_capture_enabled(void);
BOOL quartz_ios_is_sdl_direct_input_enabled(void);
#ifdef __cplusplus
}
#endif

NS_ASSUME_NONNULL_END
