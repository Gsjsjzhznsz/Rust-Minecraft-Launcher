#import "QuartzGameController.h"
#import "QuartzControlsOverlay.h"
#import "QuartzLifecycle.h"
#import <GameController/GameController.h>
#import <QuartzCore/QuartzCore.h>
#import <objc/runtime.h>
#include <math.h>

// Shared input dispatch helpers exported from QuartzControlsOverlay.m
extern void quartz_ios_input_send_key(BOOL sunriseMode, int glfwKey, int action);
extern void quartz_ios_input_send_key_mods(BOOL sunriseMode, int glfwKey, int action, int mods);
extern void quartz_ios_input_send_text(BOOL sunriseMode, NSString *text);
extern void quartz_ios_input_send_mouse(BOOL sunriseMode, int glfwButton, int action);
extern void quartz_ios_input_send_scroll(BOOL sunriseMode, double dx, double dy);

// GLFW modifier flags
enum {
    Q_MOD_SHIFT   = 0x0001,
    Q_MOD_CONTROL = 0x0002,
    Q_MOD_ALT     = 0x0004,
    Q_MOD_SUPER   = 0x0008,
};

// GLFW key codes
enum {
    Q_KEY_SPACE         = 32,
    Q_KEY_APOSTROPHE    = 39,
    Q_KEY_COMMA         = 44,
    Q_KEY_MINUS         = 45,
    Q_KEY_PERIOD        = 46,
    Q_KEY_SLASH         = 47,
    Q_KEY_0             = 48,
    Q_KEY_SEMICOLON     = 59,
    Q_KEY_EQUAL         = 61,
    Q_KEY_A             = 65,
    Q_KEY_D             = 68,
    Q_KEY_E             = 69,
    Q_KEY_Q             = 81,
    Q_KEY_S             = 83,
    Q_KEY_T             = 84,
    Q_KEY_W             = 87,
    Q_KEY_LBRACKET      = 91,
    Q_KEY_BACKSLASH     = 92,
    Q_KEY_RBRACKET      = 93,
    Q_KEY_GRAVE_ACCENT  = 96,
    Q_KEY_ESC           = 256,
    Q_KEY_ENTER         = 257,
    Q_KEY_TAB           = 258,
    Q_KEY_BACKSPACE     = 259,
    Q_KEY_INSERT        = 260,
    Q_KEY_DELETE        = 261,
    Q_KEY_RIGHT         = 262,
    Q_KEY_LEFT          = 263,
    Q_KEY_DOWN          = 264,
    Q_KEY_UP            = 265,
    Q_KEY_PAGE_UP       = 266,
    Q_KEY_PAGE_DOWN     = 267,
    Q_KEY_HOME          = 268,
    Q_KEY_END           = 269,
    Q_KEY_CAPS_LOCK     = 280,
    Q_KEY_SCROLL_LOCK   = 281,
    Q_KEY_NUM_LOCK      = 282,
    Q_KEY_PRINT_SCREEN  = 283,
    Q_KEY_PAUSE         = 284,
    Q_KEY_F1            = 290,
    Q_KEY_F3            = 292,
    Q_KEY_F5            = 294,
    Q_KEY_KP_0          = 320,
    Q_KEY_KP_DECIMAL    = 330,
    Q_KEY_KP_DIVIDE     = 331,
    Q_KEY_KP_MULTIPLY   = 332,
    Q_KEY_KP_SUBTRACT   = 333,
    Q_KEY_KP_ADD        = 334,
    Q_KEY_KP_ENTER      = 335,
    Q_KEY_KP_EQUAL      = 336,
    Q_KEY_LSHIFT        = 340,
    Q_KEY_LCTRL         = 341,
    Q_KEY_LALT          = 342,
    Q_KEY_LSUPER        = 343,
    Q_KEY_RSHIFT        = 344,
    Q_KEY_RCTRL         = 345,
    Q_KEY_RALT          = 346,
    Q_KEY_RSUPER        = 347,
};

typedef struct {
    BOOL w, a, s, d;
    BOOL jump, aMenuClick, sneak, bMenuEsc, inv, drop;
    BOOL lmb, rmb, sprint;
    BOOL pause, perspective;
    BOOL lb, rb;
    BOOL dUp, dDown, dLeft, dRight;
} QuartzPadState;

// Swizzle UIViewController.prefersPointerLocked so iPadOS 14+ delivers raw GCMouse deltas
// and right/middle clicks while a game surface is active with a connected physical mouse.
static BOOL (*gOrigPrefersPointerLocked)(id, SEL) = NULL;

BOOL quartz_ios_has_hardware_mouse(void) {
    if (@available(iOS 14.0, *)) {
        return [GCMouse mice].count > 0;
    }
    return NO;
}

static BOOL quartz_vc_prefersPointerLocked(UIViewController *self, SEL _cmd) {
    if ([[QuartzGameControllerManager shared] shouldLockPointer]) {
        return YES;
    }
    if (gOrigPrefersPointerLocked) {
        return gOrigPrefersPointerLocked(self, _cmd);
    }
    return NO;
}

static void quartz_install_pointer_lock_swizzle(void) {
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        if (@available(iOS 14.0, *)) {
            SEL sel = @selector(prefersPointerLocked);
            Method m = class_getInstanceMethod([UIViewController class], sel);
            if (m) {
                gOrigPrefersPointerLocked = (BOOL (*)(id, SEL))method_getImplementation(m);
                method_setImplementation(m, (IMP)quartz_vc_prefersPointerLocked);
            }
        }
    });
}

// Map Apple GCKeyCode (USB HID Usage Page 0x07) to GLFW key code.
static int q_hid_to_glfw(GCKeyCode code) API_AVAILABLE(ios(14.0)) {
    // Letters A (0x04) .. Z (0x1D)
    if (code >= GCKeyCodeKeyA && code <= GCKeyCodeKeyZ) {
        return Q_KEY_A + (int)(code - GCKeyCodeKeyA);
    }
    // Digits 1..9 (0x1E..0x26), 0 (0x27)
    if (code >= GCKeyCodeOne && code <= GCKeyCodeNine) {
        return (Q_KEY_0 + 1) + (int)(code - GCKeyCodeOne);
    }
    if (code == GCKeyCodeZero) return Q_KEY_0;
    // F1..F12 (0x3A..0x45)
    if (code >= GCKeyCodeF1 && code <= GCKeyCodeF12) {
        return Q_KEY_F1 + (int)(code - GCKeyCodeF1);
    }
    // Keypad 1..9, 0
    if (code >= GCKeyCodeKeypad1 && code <= GCKeyCodeKeypad9) {
        return (Q_KEY_KP_0 + 1) + (int)(code - GCKeyCodeKeypad1);
    }
    if (code == GCKeyCodeKeypad0) return Q_KEY_KP_0;

    static NSDictionary<NSNumber *, NSNumber *> *map = nil;
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        map = @{
            @(GCKeyCodeReturnOrEnter):      @(Q_KEY_ENTER),
            @(GCKeyCodeEscape):             @(Q_KEY_ESC),
            @(GCKeyCodeDeleteOrBackspace):  @(Q_KEY_BACKSPACE),
            @(GCKeyCodeTab):                @(Q_KEY_TAB),
            @(GCKeyCodeSpacebar):           @(Q_KEY_SPACE),
            @(GCKeyCodeHyphen):             @(Q_KEY_MINUS),
            @(GCKeyCodeEqualSign):          @(Q_KEY_EQUAL),
            @(GCKeyCodeOpenBracket):        @(Q_KEY_LBRACKET),
            @(GCKeyCodeCloseBracket):       @(Q_KEY_RBRACKET),
            @(GCKeyCodeBackslash):          @(Q_KEY_BACKSLASH),
            @(GCKeyCodeSemicolon):          @(Q_KEY_SEMICOLON),
            @(GCKeyCodeQuote):              @(Q_KEY_APOSTROPHE),
            @(GCKeyCodeGraveAccentAndTilde):@(Q_KEY_GRAVE_ACCENT),
            @(GCKeyCodeComma):              @(Q_KEY_COMMA),
            @(GCKeyCodePeriod):             @(Q_KEY_PERIOD),
            @(GCKeyCodeSlash):              @(Q_KEY_SLASH),
            @(GCKeyCodeCapsLock):           @(Q_KEY_CAPS_LOCK),
            @(GCKeyCodePrintScreen):        @(Q_KEY_PRINT_SCREEN),
            @(GCKeyCodeScrollLock):         @(Q_KEY_SCROLL_LOCK),
            @(GCKeyCodePause):              @(Q_KEY_PAUSE),
            @(GCKeyCodeInsert):             @(Q_KEY_INSERT),
            @(GCKeyCodeHome):               @(Q_KEY_HOME),
            @(GCKeyCodePageUp):             @(Q_KEY_PAGE_UP),
            @(GCKeyCodeDeleteForward):      @(Q_KEY_DELETE),
            @(GCKeyCodeEnd):                @(Q_KEY_END),
            @(GCKeyCodePageDown):           @(Q_KEY_PAGE_DOWN),
            @(GCKeyCodeRightArrow):         @(Q_KEY_RIGHT),
            @(GCKeyCodeLeftArrow):          @(Q_KEY_LEFT),
            @(GCKeyCodeDownArrow):          @(Q_KEY_DOWN),
            @(GCKeyCodeUpArrow):            @(Q_KEY_UP),
            @(GCKeyCodeKeypadNumLock):      @(Q_KEY_NUM_LOCK),
            @(GCKeyCodeKeypadSlash):        @(Q_KEY_KP_DIVIDE),
            @(GCKeyCodeKeypadAsterisk):     @(Q_KEY_KP_MULTIPLY),
            @(GCKeyCodeKeypadHyphen):       @(Q_KEY_KP_SUBTRACT),
            @(GCKeyCodeKeypadPlus):         @(Q_KEY_KP_ADD),
            @(GCKeyCodeKeypadEnter):        @(Q_KEY_KP_ENTER),
            @(GCKeyCodeKeypadPeriod):       @(Q_KEY_KP_DECIMAL),
            @(GCKeyCodeKeypadEqualSign):    @(Q_KEY_KP_EQUAL),
            @(GCKeyCodeLeftControl):        @(Q_KEY_LCTRL),
            @(GCKeyCodeLeftShift):          @(Q_KEY_LSHIFT),
            @(GCKeyCodeLeftAlt):            @(Q_KEY_LALT),
            @(GCKeyCodeLeftGUI):            @(Q_KEY_LSUPER),
            @(GCKeyCodeRightControl):       @(Q_KEY_RCTRL),
            @(GCKeyCodeRightShift):         @(Q_KEY_RSHIFT),
            @(GCKeyCodeRightAlt):           @(Q_KEY_RALT),
            @(GCKeyCodeRightGUI):           @(Q_KEY_RSUPER),
        };
    });
    NSNumber *v = map[@(code)];
    return v ? v.intValue : 0;
}

// Convert GLFW key + shift state to printable US-QWERTY character for text fields/chat.
static unichar q_glfw_to_char(int glfwKey, BOOL shift) {
    if (glfwKey >= Q_KEY_A && glfwKey <= Q_KEY_A + 25) {
        return (unichar)((shift ? 'A' : 'a') + (glfwKey - Q_KEY_A));
    }
    if (glfwKey >= Q_KEY_0 && glfwKey <= Q_KEY_0 + 9) {
        static const char shiftedDigits[10] = {')','!','@','#','$','%','^','&','*','('};
        int d = glfwKey - Q_KEY_0;
        return (unichar)(shift ? shiftedDigits[d] : ('0' + d));
    }
    if (glfwKey >= Q_KEY_KP_0 && glfwKey <= Q_KEY_KP_0 + 9) {
        return (unichar)('0' + (glfwKey - Q_KEY_KP_0));
    }
    switch (glfwKey) {
        case Q_KEY_SPACE:       return ' ';
        case Q_KEY_MINUS:       return shift ? '_' : '-';
        case Q_KEY_EQUAL:       return shift ? '+' : '=';
        case Q_KEY_LBRACKET:    return shift ? '{' : '[';
        case Q_KEY_RBRACKET:    return shift ? '}' : ']';
        case Q_KEY_BACKSLASH:   return shift ? '|' : '\\';
        case Q_KEY_SEMICOLON:   return shift ? ':' : ';';
        case Q_KEY_APOSTROPHE:  return shift ? '"' : '\'';
        case Q_KEY_GRAVE_ACCENT:return shift ? '~' : '`';
        case Q_KEY_COMMA:       return shift ? '<' : ',';
        case Q_KEY_PERIOD:      return shift ? '>' : '.';
        case Q_KEY_SLASH:       return shift ? '?' : '/';
        case Q_KEY_KP_DECIMAL:  return '.';
        case Q_KEY_KP_DIVIDE:   return '/';
        case Q_KEY_KP_MULTIPLY: return '*';
        case Q_KEY_KP_SUBTRACT: return '-';
        case Q_KEY_KP_ADD:      return '+';
        case Q_KEY_KP_EQUAL:    return '=';
        default:                return 0;
    }
}

@implementation QuartzGameControllerManager {
    __weak QuartzControlsOverlay *_overlay;
    CADisplayLink *_pollLink;
    QuartzPadState _padState;
    BOOL _observersInstalled;
    int _kbMods;
    NSMutableSet<NSNumber *> *_heldKbKeys;
}

+ (void)load {
    quartz_install_pointer_lock_swizzle();
    dispatch_async(dispatch_get_main_queue(), ^{
        [[self shared] installObserversIfNeeded];
    });
}

+ (instancetype)shared {
    static QuartzGameControllerManager *inst = nil;
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        inst = [[QuartzGameControllerManager alloc] init];
    });
    return inst;
}

- (instancetype)init {
    if (self = [super init]) {
        _heldKbKeys = [NSMutableSet set];
    }
    return self;
}

- (void)installObserversIfNeeded {
    if (_observersInstalled) return;
    _observersInstalled = YES;
    quartz_install_pointer_lock_swizzle();

    NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
    [nc addObserver:self
           selector:@selector(onControllerConnected:)
               name:GCControllerDidConnectNotification
             object:nil];
    [nc addObserver:self
           selector:@selector(onControllerDisconnected:)
               name:GCControllerDidDisconnectNotification
             object:nil];
    [nc addObserver:self
           selector:@selector(onForegroundReturn:)
               name:QuartzIosDidReturnToForegroundNotification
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
        [nc addObserver:self
               selector:@selector(onKeyboardConnected:)
                   name:GCKeyboardDidConnectNotification
                 object:nil];
        [nc addObserver:self
               selector:@selector(onKeyboardDisconnected:)
                   name:GCKeyboardDidDisconnectNotification
                 object:nil];
    }

    // Trigger asynchronous discovery so already-paired MFi/Xbox/DualSense controllers
    // populate [GCController controllers] before the user even enters a game.
    [GCController startWirelessControllerDiscoveryWithCompletionHandler:nil];
}

- (void)attachOverlay:(QuartzControlsOverlay *)overlay {
    if (!overlay) return;
    dispatch_async(dispatch_get_main_queue(), ^{
        [self installObserversIfNeeded];
        self->_overlay = overlay;
        memset(&self->_padState, 0, sizeof(self->_padState));
        self->_kbMods = 0;
        [self->_heldKbKeys removeAllObjects];
        [self bindExistingMice];
        [self bindExistingKeyboard];
        [self updatePollLoopState];
        [self updatePointerLock];

        NSUInteger padCount = [GCController controllers].count;
        NSUInteger mouseCount = 0;
        BOOL hasKb = NO;
        if (@available(iOS 14.0, *)) {
            mouseCount = [GCMouse mice].count;
            hasKb = ([GCKeyboard coalescedKeyboard] != nil);
        }
        NSLog(@"[QuartzGameController] Attached overlay (sunrise=%d pads=%lu mice=%lu kb=%d)",
              overlay.sunriseMode ? 1 : 0,
              (unsigned long)padCount,
              (unsigned long)mouseCount,
              hasKb ? 1 : 0);

        // Re-check once after 400ms in case GameController.framework finishes
        // enumerating Bluetooth peripherals right after game view presentation.
        __weak typeof(self) weakSelf = self;
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(400 * NSEC_PER_MSEC)),
                       dispatch_get_main_queue(), ^{
            __strong typeof(weakSelf) strongSelf = weakSelf;
            if (!strongSelf || strongSelf->_overlay != overlay) return;
            [strongSelf bindExistingMice];
            [strongSelf bindExistingKeyboard];
            [strongSelf updatePollLoopState];
            [strongSelf updatePointerLock];
        });
    });
}

- (void)detachOverlay:(QuartzControlsOverlay *)overlay {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (self->_overlay == overlay) {
            [self releaseAllHeldKeys];
            self->_overlay = nil;
            [self stopPollLoop];
            [self updatePointerLock];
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

- (BOOL)hasConnectedKeyboard {
    if (@available(iOS 14.0, *)) {
        return [GCKeyboard coalescedKeyboard] != nil;
    }
    return NO;
}

- (BOOL)shouldLockPointer {
    QuartzControlsOverlay *ov = _overlay;
    if (!ov || !ov.window || ov.hidden) return NO;
    return [self hasConnectedMouse];
}

- (void)updatePointerLock {
    if (@available(iOS 14.0, *)) {
        dispatch_block_t work = ^{
            for (UIScene *scene in [UIApplication sharedApplication].connectedScenes) {
                if (![scene isKindOfClass:[UIWindowScene class]]) continue;
                UIWindowScene *ws = (UIWindowScene *)scene;
                for (UIWindow *w in ws.windows) {
                    UIViewController *vc = w.rootViewController;
                    while (vc) {
                        [vc setNeedsUpdateOfPrefersPointerLocked];
                        vc = vc.presentedViewController;
                    }
                }
            }
        };
        if ([NSThread isMainThread]) {
            work();
        } else {
            dispatch_async(dispatch_get_main_queue(), work);
        }
    }
}

- (void)onForegroundReturn:(NSNotification *)note {
    (void)note;
    dispatch_async(dispatch_get_main_queue(), ^{
        if (self->_overlay) {
            [self bindExistingMice];
            [self bindExistingKeyboard];
            [self updatePollLoopState];
            [self updatePointerLock];
        }
    });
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
    if (_padState.aMenuClick) quartz_ios_input_send_mouse(sr, 0, 0);
    if (_padState.sneak) quartz_ios_input_send_key(sr, Q_KEY_LSHIFT, 0);
    if (_padState.bMenuEsc) quartz_ios_input_send_key(sr, Q_KEY_ESC, 0);
    if (_padState.sprint) quartz_ios_input_send_key(sr, Q_KEY_LCTRL, 0);
    if (_padState.lmb) quartz_ios_input_send_mouse(sr, 0, 0);
    if (_padState.rmb) quartz_ios_input_send_mouse(sr, 1, 0);
    memset(&_padState, 0, sizeof(_padState));

    for (NSNumber *k in [_heldKbKeys copy]) {
        quartz_ios_input_send_key_mods(sr, k.intValue, 0, 0);
    }
    [_heldKbKeys removeAllObjects];
    _kbMods = 0;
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

    // Left stick -> WASD in-game, or cursor movement in menus when right stick is idle
    const float moveDead = 0.22f;
    float lx = gp.leftThumbstick.xAxis.value;
    float ly = gp.leftThumbstick.yAxis.value;
    if (grabbed) {
        q_sync_key(sr, &_padState.w, ly >  moveDead, Q_KEY_W);
        q_sync_key(sr, &_padState.s, ly < -moveDead, Q_KEY_S);
        q_sync_key(sr, &_padState.d, lx >  moveDead, Q_KEY_D);
        q_sync_key(sr, &_padState.a, lx < -moveDead, Q_KEY_A);
    } else {
        q_sync_key(sr, &_padState.w, NO, Q_KEY_W);
        q_sync_key(sr, &_padState.s, NO, Q_KEY_S);
        q_sync_key(sr, &_padState.d, NO, Q_KEY_D);
        q_sync_key(sr, &_padState.a, NO, Q_KEY_A);
    }

    // Right stick (or left stick in menus) -> Camera look or virtual cursor delta
    const float lookDead = 0.18f;
    float rx = gp.rightThumbstick.xAxis.value;
    float ry = gp.rightThumbstick.yAxis.value;
    float rMag = hypotf(rx, ry);
    if (!grabbed && rMag <= lookDead) {
        rx = lx;
        ry = ly;
        rMag = hypotf(rx, ry);
    }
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

    // Face buttons: in menus A clicks left mouse and B presses ESC; in-game A jumps and B sneaks.
    if (grabbed) {
        q_sync_mouse(sr, &_padState.aMenuClick, NO, 0);
        q_sync_key(sr, &_padState.bMenuEsc, NO, Q_KEY_ESC);
        q_sync_key(sr, &_padState.jump, gp.buttonA.isPressed, Q_KEY_SPACE);
        q_sync_key(sr, &_padState.sneak, gp.buttonB.isPressed, Q_KEY_LSHIFT);
    } else {
        q_sync_key(sr, &_padState.jump, NO, Q_KEY_SPACE);
        q_sync_key(sr, &_padState.sneak, NO, Q_KEY_LSHIFT);
        q_sync_mouse(sr, &_padState.aMenuClick, gp.buttonA.isPressed, 0);
        q_sync_key(sr, &_padState.bMenuEsc, gp.buttonB.isPressed, Q_KEY_ESC);
    }
    q_sync_key(sr, &_padState.inv, gp.buttonX.isPressed, Q_KEY_E);
    q_sync_key(sr, &_padState.drop, gp.buttonY.isPressed, Q_KEY_Q);

    // Triggers -> Attack (RT) / Use (LT)
    if (grabbed) {
        q_sync_mouse(sr, &_padState.lmb, gp.rightTrigger.value > 0.35f, 0);
    } else {
        q_sync_mouse(sr, &_padState.lmb, NO, 0);
    }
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

#pragma mark - GCKeyboard (Physical Keyboard, iOS 14+)

- (void)bindExistingKeyboard {
    if (@available(iOS 14.0, *)) {
        GCKeyboard *kb = [GCKeyboard coalescedKeyboard];
        if (kb) {
            [self bindKeyboard:kb];
        }
    }
}

- (void)onKeyboardConnected:(NSNotification *)note API_AVAILABLE(ios(14.0)) {
    GCKeyboard *kb = note.object ?: [GCKeyboard coalescedKeyboard];
    NSLog(@"[QuartzGameController] Physical keyboard connected: %@", kb.vendorName ?: @"Keyboard");
    dispatch_async(dispatch_get_main_queue(), ^{
        if (kb) [self bindKeyboard:kb];
    });
}

- (void)onKeyboardDisconnected:(NSNotification *)note API_AVAILABLE(ios(14.0)) {
    (void)note;
    NSLog(@"[QuartzGameController] Physical keyboard disconnected");
    dispatch_async(dispatch_get_main_queue(), ^{
        [self releaseAllHeldKeys];
    });
}

- (void)bindKeyboard:(GCKeyboard *)keyboard API_AVAILABLE(ios(14.0)) {
    GCKeyboardInput *ki = keyboard.keyboardInput;
    if (!ki) return;

    __weak typeof(self) weakSelf = self;
    ki.keyChangedHandler = ^(GCKeyboardInput * _Nonnull input, GCControllerButtonInput * _Nonnull key, GCKeyCode keyCode, BOOL pressed) {
        (void)input; (void)key;
        if (quartz_ios_is_in_background()) return;
        int glfwKey = q_hid_to_glfw(keyCode);
        if (glfwKey == 0) return;

        dispatch_async(dispatch_get_main_queue(), ^{
            __strong typeof(weakSelf) strongSelf = weakSelf;
            QuartzControlsOverlay *ov = strongSelf ? strongSelf->_overlay : nil;
            if (!ov || !ov.window || ov.hidden) return;

            // Update modifier mask
            int modBit = 0;
            if (glfwKey == Q_KEY_LSHIFT || glfwKey == Q_KEY_RSHIFT) modBit = Q_MOD_SHIFT;
            else if (glfwKey == Q_KEY_LCTRL || glfwKey == Q_KEY_RCTRL) modBit = Q_MOD_CONTROL;
            else if (glfwKey == Q_KEY_LALT || glfwKey == Q_KEY_RALT) modBit = Q_MOD_ALT;
            else if (glfwKey == Q_KEY_LSUPER || glfwKey == Q_KEY_RSUPER) modBit = Q_MOD_SUPER;
            if (modBit) {
                if (pressed) strongSelf->_kbMods |= modBit;
                else strongSelf->_kbMods &= ~modBit;
            }

            NSNumber *keyObj = @(glfwKey);
            if (pressed) [strongSelf->_heldKbKeys addObject:keyObj];
            else [strongSelf->_heldKbKeys removeObject:keyObj];

            BOOL sr = ov.sunriseMode;
            int mods = strongSelf->_kbMods;
            quartz_ios_input_send_key_mods(sr, glfwKey, pressed ? 1 : 0, mods);

            // In menus/chat (ungrabbed), also emit printable character events for text inputs.
            if (pressed && !ov.isGrabbed && !(mods & (Q_MOD_CONTROL | Q_MOD_SUPER))) {
                unichar ch = q_glfw_to_char(glfwKey, (mods & Q_MOD_SHIFT) != 0);
                if (ch != 0) {
                    NSString *str = [NSString stringWithCharacters:&ch length:1];
                    quartz_ios_input_send_text(sr, str);
                }
            }
        });
    };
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
        [self updatePointerLock];
    });
}

- (void)onMouseDisconnected:(NSNotification *)note API_AVAILABLE(ios(14.0)) {
    (void)note;
    NSLog(@"[QuartzGameController] Physical mouse disconnected");
    dispatch_async(dispatch_get_main_queue(), ^{
        [self updatePointerLock];
    });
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
