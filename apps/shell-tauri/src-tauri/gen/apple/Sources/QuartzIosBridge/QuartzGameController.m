#import "QuartzGameController.h"
#import "QuartzControlsOverlay.h"
#import "QuartzLifecycle.h"
#import <GameController/GameController.h>
#import <QuartzCore/QuartzCore.h>
#include <math.h>

// Shared input dispatch helpers exported from QuartzControlsOverlay.m
extern void quartz_ios_input_send_key(BOOL sunriseMode, int glfwKey, int action);
extern void quartz_ios_input_send_mouse(BOOL sunriseMode, int glfwButton, int action);
extern void quartz_ios_input_send_scroll(BOOL sunriseMode, double dx, double dy);

// GLFW key codes
enum {
    Q_KEY_SPACE = 32,
    Q_KEY_A     = 65,
    Q_KEY_D     = 68,
    Q_KEY_E     = 69,
    Q_KEY_Q     = 81,
    Q_KEY_S     = 83,
    Q_KEY_T     = 84,
    Q_KEY_W     = 87,
    Q_KEY_ESC   = 256,
    Q_KEY_TAB   = 258,
    Q_KEY_F1    = 290,
    Q_KEY_F3    = 292,
    Q_KEY_F5    = 294,
    Q_KEY_LSHIFT = 340,
    Q_KEY_LCTRL  = 341,
};

typedef struct {
    BOOL w, a, s, d;
    BOOL jump, sneak, inv, drop;
    BOOL lmb, rmb, sprint;
    BOOL pause, perspective;
    BOOL lb, rb;
    BOOL dUp, dDown, dLeft, dRight;
} QuartzPadState;

@implementation QuartzGameControllerManager {
    __weak QuartzControlsOverlay *_overlay;
    CADisplayLink *_pollLink;
    QuartzPadState _padState;
    BOOL _observersInstalled;
}

+ (instancetype)shared {
    static QuartzGameControllerManager *inst = nil;
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        inst = [[QuartzGameControllerManager alloc] init];
    });
    return inst;
}

- (void)installObserversIfNeeded {
    if (_observersInstalled) return;
    _observersInstalled = YES;

    NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
    [nc addObserver:self
           selector:@selector(onControllerConnected:)
               name:GCControllerDidConnectNotification
             object:nil];
    [nc addObserver:self
           selector:@selector(onControllerDisconnected:)
               name:GCControllerDidDisconnectNotification
             object:nil];

    if (@available(iOS 14.0, *)) {
        [nc addObserver:self
               selector:@selector(onMouseConnected:)
                   name:GCMouseDidConnectNotification
                 object:nil];
        [nc addObserver:self
               selector:@selector(onMouseDisconnected:)
                   name:GCMouseDidDisconnectNotification
                 object:nil];
    }
}

- (void)attachOverlay:(QuartzControlsOverlay *)overlay {
    if (!overlay) return;
    dispatch_async(dispatch_get_main_queue(), ^{
        [self installObserversIfNeeded];
        self->_overlay = overlay;
        memset(&self->_padState, 0, sizeof(self->_padState));
        [self bindExistingMice];
        [self updatePollLoopState];
    });
}

- (void)detachOverlay:(QuartzControlsOverlay *)overlay {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (self->_overlay == overlay) {
            [self releaseAllHeldKeys];
            self->_overlay = nil;
            [self stopPollLoop];
        }
    });
}

- (BOOL)hasConnectedGamepad {
    return [GCController controllers].count > 0;
}

- (BOOL)hasConnectedMouse {
    if (@available(iOS 14.0, *)) {
        return [GCMouse mice].count > 0;
    }
    return NO;
}

#pragma mark - Poll Loop

- (void)updatePollLoopState {
    BOOL shouldRun = (_overlay != nil) && ([GCController controllers].count > 0);
    if (shouldRun) {
        if (!_pollLink) {
            _pollLink = [CADisplayLink displayLinkWithTarget:self selector:@selector(onPadTick:)];
            if (@available(iOS 10.0, *)) {
                _pollLink.preferredFramesPerSecond = 60;
            }
            [_pollLink addToRunLoop:[NSRunLoop mainRunLoop] forMode:NSRunLoopCommonModes];
        }
    } else {
        [self stopPollLoop];
    }
}

- (void)stopPollLoop {
    if (_pollLink) {
        [_pollLink invalidate];
        _pollLink = nil;
    }
}

- (void)releaseAllHeldKeys {
    QuartzControlsOverlay *ov = _overlay;
    if (!ov) return;
    BOOL sr = ov.sunriseMode;
    if (_padState.w) quartz_ios_input_send_key(sr, Q_KEY_W, 0);
    if (_padState.a) quartz_ios_input_send_key(sr, Q_KEY_A, 0);
    if (_padState.s) quartz_ios_input_send_key(sr, Q_KEY_S, 0);
    if (_padState.d) quartz_ios_input_send_key(sr, Q_KEY_D, 0);
    if (_padState.jump) quartz_ios_input_send_key(sr, Q_KEY_SPACE, 0);
    if (_padState.sneak) quartz_ios_input_send_key(sr, Q_KEY_LSHIFT, 0);
    if (_padState.sprint) quartz_ios_input_send_key(sr, Q_KEY_LCTRL, 0);
    if (_padState.lmb) quartz_ios_input_send_mouse(sr, 0, 0);
    if (_padState.rmb) quartz_ios_input_send_mouse(sr, 1, 0);
    memset(&_padState, 0, sizeof(_padState));
}

#pragma mark - GCController Notifications & Polling

- (void)onControllerConnected:(NSNotification *)note {
    GCController *ctrl = note.object;
    NSLog(@"[QuartzGameController] Gamepad connected: %@", ctrl.vendorName ?: @"MFi");
    dispatch_async(dispatch_get_main_queue(), ^{
        [self updatePollLoopState];
    });
}

- (void)onControllerDisconnected:(NSNotification *)note {
    (void)note;
    NSLog(@"[QuartzGameController] Gamepad disconnected");
    dispatch_async(dispatch_get_main_queue(), ^{
        [self releaseAllHeldKeys];
        [self updatePollLoopState];
    });
}

static inline void q_sync_key(BOOL sunriseMode, BOOL *state, BOOL now, int glfwKey) {
    if (*state != now) {
        *state = now;
        quartz_ios_input_send_key(sunriseMode, glfwKey, now ? 1 : 0);
    }
}

static inline void q_sync_mouse(BOOL sunriseMode, BOOL *state, BOOL now, int glfwBtn) {
    if (*state != now) {
        *state = now;
        quartz_ios_input_send_mouse(sunriseMode, glfwBtn, now ? 1 : 0);
    }
}

- (void)onPadTick:(CADisplayLink *)link {
    (void)link;
    if (quartz_ios_is_in_background()) return;
    QuartzControlsOverlay *ov = _overlay;
    if (!ov) {
        [self stopPollLoop];
        return;
    }

    GCController *ctrl = nil;
    if (@available(iOS 14.0, *)) {
        ctrl = GCController.current ?: [GCController controllers].firstObject;
    } else {
        ctrl = [GCController controllers].firstObject;
    }
    GCExtendedGamepad *gp = ctrl.extendedGamepad;
    if (!gp) return;

    BOOL sr = ov.sunriseMode;
    BOOL grabbed = ov.isGrabbed;

    // Left stick -> WASD (0.22 deadzone)
    const float moveDead = 0.22f;
    float lx = gp.leftThumbstick.xAxis.value;
    float ly = gp.leftThumbstick.yAxis.value;
    q_sync_key(sr, &_padState.w, ly >  moveDead, Q_KEY_W);
    q_sync_key(sr, &_padState.s, ly < -moveDead, Q_KEY_S);
    q_sync_key(sr, &_padState.d, lx >  moveDead, Q_KEY_D);
    q_sync_key(sr, &_padState.a, lx < -moveDead, Q_KEY_A);

    // Right stick -> Camera look or virtual cursor delta (quadratic curve + 0.18 deadzone)
    const float lookDead = 0.18f;
    float rx = gp.rightThumbstick.xAxis.value;
    float ry = gp.rightThumbstick.yAxis.value;
    float rMag = hypotf(rx, ry);
    if (rMag > lookDead) {
        float norm = (rMag - lookDead) / (1.0f - lookDead);
        float curved = norm * norm;
        float sens = 11.0f;
        if (ov.surfaceDelegate) {
            sens *= grabbed ? [ov.surfaceDelegate quartzLookSensitivity]
                            : [ov.surfaceDelegate quartzCursorSensitivity];
        }
        CGFloat dx = (CGFloat)((rx / rMag) * curved * sens);
        CGFloat dy = (CGFloat)((-ry / rMag) * curved * sens);
        [ov.surfaceDelegate quartzDispatchPassThroughDeltaX:dx deltaY:dy];
    }

    // Face buttons
    q_sync_key(sr, &_padState.jump, gp.buttonA.isPressed, Q_KEY_SPACE);
    q_sync_key(sr, &_padState.sneak, gp.buttonB.isPressed, grabbed ? Q_KEY_LSHIFT : Q_KEY_ESC);
    q_sync_key(sr, &_padState.inv, gp.buttonX.isPressed, Q_KEY_E);
    q_sync_key(sr, &_padState.drop, gp.buttonY.isPressed, Q_KEY_Q);

    // Triggers -> Attack (RT) / Use (LT)
    q_sync_mouse(sr, &_padState.lmb, gp.rightTrigger.value > 0.35f, 0);
    q_sync_mouse(sr, &_padState.rmb, gp.leftTrigger.value > 0.35f, 1);

    // Bumpers -> Hotbar scroll (edge-triggered)
    BOOL lbNow = gp.leftShoulder.isPressed;
    if (!_padState.lb && lbNow) {
        quartz_ios_input_send_scroll(sr, 0.0, 1.0);
    }
    _padState.lb = lbNow;

    BOOL rbNow = gp.rightShoulder.isPressed;
    if (!_padState.rb && rbNow) {
        quartz_ios_input_send_scroll(sr, 0.0, -1.0);
    }
    _padState.rb = rbNow;

    // L3 -> Sprint, Menu -> ESC, Options -> F5
    if (@available(iOS 12.1, *)) {
        q_sync_key(sr, &_padState.sprint, gp.leftThumbstickButton.isPressed, Q_KEY_LCTRL);
    }
    if (@available(iOS 13.0, *)) {
        q_sync_key(sr, &_padState.pause, gp.buttonMenu.isPressed, Q_KEY_ESC);
        q_sync_key(sr, &_padState.perspective, gp.buttonOptions.isPressed, Q_KEY_F5);
    }

    // D-pad -> F3 / F1 / T / Tab
    q_sync_key(sr, &_padState.dUp,    gp.dpad.up.isPressed,    Q_KEY_F3);
    q_sync_key(sr, &_padState.dDown,  gp.dpad.down.isPressed,  Q_KEY_F1);
    q_sync_key(sr, &_padState.dLeft,  gp.dpad.left.isPressed,  Q_KEY_T);
    q_sync_key(sr, &_padState.dRight, gp.dpad.right.isPressed, Q_KEY_TAB);
}

#pragma mark - GCMouse (Physical Mouse, iOS 14+)

- (void)bindExistingMice {
    if (@available(iOS 14.0, *)) {
        for (GCMouse *m in [GCMouse mice]) {
            [self bindMouse:m];
        }
    }
}

- (void)onMouseConnected:(NSNotification *)note API_AVAILABLE(ios(14.0)) {
    GCMouse *mouse = note.object;
    NSLog(@"[QuartzGameController] Physical mouse connected: %@", mouse.vendorName ?: @"Mouse");
    dispatch_async(dispatch_get_main_queue(), ^{
        [self bindMouse:mouse];
    });
}

- (void)onMouseDisconnected:(NSNotification *)note API_AVAILABLE(ios(14.0)) {
    (void)note;
    NSLog(@"[QuartzGameController] Physical mouse disconnected");
}

- (void)bindMouse:(GCMouse *)mouse API_AVAILABLE(ios(14.0)) {
    GCMouseInput *mi = mouse.mouseInput;
    if (!mi) return;

    __weak typeof(self) weakSelf = self;
    mi.mouseMovedHandler = ^(GCMouseInput * _Nonnull input, float deltaX, float deltaY) {
        (void)input;
        if (quartz_ios_is_in_background()) return;
        dispatch_async(dispatch_get_main_queue(), ^{
            __strong typeof(weakSelf) strongSelf = weakSelf;
            QuartzControlsOverlay *ov = strongSelf ? strongSelf->_overlay : nil;
            if (!ov || !ov.surfaceDelegate) return;
            // GCMouse deltaY is upward-positive; UIKit/GLFW deltaY is downward-positive.
            [ov.surfaceDelegate quartzDispatchPassThroughDeltaX:(CGFloat)deltaX deltaY:(CGFloat)(-deltaY)];
        });
    };

    mi.leftButton.pressedChangedHandler = ^(GCControllerButtonInput * _Nonnull btn, float value, BOOL pressed) {
        (void)btn; (void)value;
        if (quartz_ios_is_in_background()) return;
        dispatch_async(dispatch_get_main_queue(), ^{
            __strong typeof(weakSelf) strongSelf = weakSelf;
            QuartzControlsOverlay *ov = strongSelf ? strongSelf->_overlay : nil;
            if (!ov) return;
            quartz_ios_input_send_mouse(ov.sunriseMode, 0, pressed ? 1 : 0);
        });
    };

    mi.rightButton.pressedChangedHandler = ^(GCControllerButtonInput * _Nonnull btn, float value, BOOL pressed) {
        (void)btn; (void)value;
        if (quartz_ios_is_in_background()) return;
        dispatch_async(dispatch_get_main_queue(), ^{
            __strong typeof(weakSelf) strongSelf = weakSelf;
            QuartzControlsOverlay *ov = strongSelf ? strongSelf->_overlay : nil;
            if (!ov) return;
            quartz_ios_input_send_mouse(ov.sunriseMode, 1, pressed ? 1 : 0);
        });
    };

    if (mi.middleButton) {
        mi.middleButton.pressedChangedHandler = ^(GCControllerButtonInput * _Nonnull btn, float value, BOOL pressed) {
            (void)btn; (void)value;
            if (quartz_ios_is_in_background()) return;
            dispatch_async(dispatch_get_main_queue(), ^{
                __strong typeof(weakSelf) strongSelf = weakSelf;
            QuartzControlsOverlay *ov = strongSelf ? strongSelf->_overlay : nil;
                if (!ov) return;
                quartz_ios_input_send_mouse(ov.sunriseMode, 2, pressed ? 1 : 0);
            });
        };
    }

    mi.scroll.valueChangedHandler = ^(GCControllerDirectionPad * _Nonnull dpad, float xValue, float yValue) {
        (void)dpad;
        if (quartz_ios_is_in_background()) return;
        if (fabsf(xValue) < 0.01f && fabsf(yValue) < 0.01f) return;
        dispatch_async(dispatch_get_main_queue(), ^{
            __strong typeof(weakSelf) strongSelf = weakSelf;
            QuartzControlsOverlay *ov = strongSelf ? strongSelf->_overlay : nil;
            if (!ov) return;
            quartz_ios_input_send_scroll(ov.sunriseMode, (double)xValue, (double)yValue);
        });
    };
}

@end
