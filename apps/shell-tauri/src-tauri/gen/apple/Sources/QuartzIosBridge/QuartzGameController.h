#import <UIKit/UIKit.h>

@class QuartzControlsOverlay;

NS_ASSUME_NONNULL_BEGIN

/// Unified iOS physical peripheral manager (MFi/Xbox/DualSense GCController + GCMouse).
/// Routes gamepad sticks/buttons and physical mouse deltas/buttons/scroll directly
/// into the active QuartzControlsOverlay (supporting Java Edition, SDL3, Horizon, and Sunrise).
@interface QuartzGameControllerManager : NSObject

+ (instancetype)shared;

/// Attach to the currently active game overlay (weak reference).
- (void)attachOverlay:(QuartzControlsOverlay *)overlay;

/// Detach if the given overlay is currently active.
- (void)detachOverlay:(QuartzControlsOverlay *)overlay;

/// Returns YES if at least one physical gamepad or mouse is currently connected.
- (BOOL)hasConnectedGamepad;
- (BOOL)hasConnectedMouse;

@end

NS_ASSUME_NONNULL_END
