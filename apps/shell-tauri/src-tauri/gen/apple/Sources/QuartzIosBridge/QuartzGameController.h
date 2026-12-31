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

/// Request UIKit to re-query prefersPointerLocked on active window root view controllers.
- (void)updatePointerLock;

@end

NS_ASSUME_NONNULL_END
