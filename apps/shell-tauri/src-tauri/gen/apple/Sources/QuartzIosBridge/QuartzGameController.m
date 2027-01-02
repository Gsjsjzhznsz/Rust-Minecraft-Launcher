#import "QuartzGameController.h"
#import "QuartzControlsOverlay.h"
#import "QuartzLifecycle.h"
#import <GameController/GameController.h>
#import <CoreHaptics/CoreHaptics.h>
#import <CoreMotion/CoreMotion.h>
#import <QuartzCore/QuartzCore.h>
#import <os/lock.h>
#import <objc/runtime.h>
#include <math.h>
#include <stdlib.h>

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

extern BOOL quartz_ios_is_sdl_relative_mouse_mode(void);
extern void quartz_ios_reset_native_pointer_hover(void);

// Swizzle UIViewController.prefersPointerLocked AND any subclass overriding it
// (such as SDL_uikitviewcontroller loaded dynamically via dlopen) so iPadOS 14+
// reliably locks the hardware pointer in both proxy and SDL direct modes.
typedef struct {
    Class cls;
    BOOL (*orig)(id, SEL);
} QuartzPointerLockHookEntry;

static QuartzPointerLockHookEntry gPointerLockHooks[12];
static int gPointerLockHookCount = 0;
static BOOL (*gOrigPrefersPointerLocked)(id, SEL) = NULL;

static CFTimeInterval gQuartzLastGCMouseScrollTs = 0.0;
static float gQuartzScrollSpeedCache = 1.0f;
static BOOL gQuartzInvertScrollCache = NO;

CFTimeInterval quartz_ios_last_gcmouse_scroll_ts(void) {
    return gQuartzLastGCMouseScrollTs;
}

void quartz_ios_get_scroll_config(float *outSpeed, BOOL *outInvert) {
    if (outSpeed) *outSpeed = (gQuartzScrollSpeedCache > 0.1f) ? gQuartzScrollSpeedCache : 1.0f;
    if (outInvert) *outInvert = gQuartzInvertScrollCache;
}

BOOL quartz_ios_has_hardware_mouse(void) {
    if (@available(iOS 14.0, *)) {
        return [GCMouse mice].count > 0;
    }
    return NO;
}

BOOL quartz_ios_is_pointer_capture_enabled(void) {
    return [[QuartzGameControllerManager shared] isPointerCaptureEnabled];
}

BOOL quartz_ios_is_sdl_direct_input_enabled(void) {
    return [[QuartzGameControllerManager shared] isSdlDirectInputEnabled];
}

static BOOL quartz_vc_prefersPointerLocked(UIViewController *self, SEL _cmd) {
    if ([[QuartzGameControllerManager shared] shouldLockPointer]) {
        return YES;
    }
    Class c = object_getClass(self);
    for (int i = 0; i < gPointerLockHookCount; i++) {
        if (gPointerLockHooks[i].cls == c && gPointerLockHooks[i].orig) {
            return gPointerLockHooks[i].orig(self, _cmd);
        }
    }
    if (gOrigPrefersPointerLocked) {
        return gOrigPrefersPointerLocked(self, _cmd);
    }
    return NO;
}

static void quartz_ensure_vc_class_pointer_lock_swizzle(Class cls) {
    if (!cls) return;
    if (@available(iOS 14.0, *)) {
        SEL sel = @selector(prefersPointerLocked);
        Method m = class_getInstanceMethod(cls, sel);
        if (!m) return;
        IMP cur = method_getImplementation(m);
        if (cur == (IMP)quartz_vc_prefersPointerLocked) return;

        // Only patch if `cls` itself declares prefersPointerLocked (not inherited from UIViewController).
        unsigned int count = 0;
        Method *methods = class_copyMethodList(cls, &count);
        BOOL declaredOnClass = NO;
        for (unsigned int i = 0; i < count; i++) {
            if (method_getName(methods[i]) == sel) {
                declaredOnClass = YES;
                break;
            }
        }
        if (methods) free(methods);
        if (!declaredOnClass) return;

        if (gPointerLockHookCount < 12) {
            gPointerLockHooks[gPointerLockHookCount].cls = cls;
            gPointerLockHooks[gPointerLockHookCount].orig = (BOOL (*)(id, SEL))cur;
            gPointerLockHookCount++;
            method_setImplementation(m, (IMP)quartz_vc_prefersPointerLocked);
            NSLog(@"[QuartzGameController] swizzled prefersPointerLocked on %@", NSStringFromClass(cls));
        }
    }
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

static NSDictionary *q_gc_read_input_settings(void) {
    NSArray<NSString *> *paths = NSSearchPathForDirectoriesInDomains(NSDocumentDirectory, NSUserDomainMask, YES);
    NSString *docs = paths.firstObject ?: NSTemporaryDirectory();
    NSString *cfgPath = [[[[docs stringByAppendingPathComponent:@"quartz-game"]
        stringByAppendingPathComponent:@"minecraft"]
        stringByAppendingPathComponent:@"config"]
        stringByAppendingPathComponent:@"quartz-input-settings.json"];
    NSData *data = [NSData dataWithContentsOfFile:cfgPath];
    if (!data) return nil;
    id obj = [NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
    return [obj isKindOfClass:[NSDictionary class]] ? (NSDictionary *)obj : nil;
}

static void quartz_request_pointer_lock_vc(UIViewController *vc) API_AVAILABLE(ios(14.0)) {
    if (!vc) return;
    quartz_ensure_vc_class_pointer_lock_swizzle(object_getClass(vc));
    [vc setNeedsUpdateOfPrefersPointerLocked];
    for (UIViewController *child in vc.childViewControllers) {
        quartz_request_pointer_lock_vc(child);
    }
    if (vc.presentedViewController) {
        quartz_request_pointer_lock_vc(vc.presentedViewController);
    }
}

@implementation QuartzGameControllerManager {
    __weak QuartzControlsOverlay *_overlay;
    CADisplayLink *_pollLink;
    NSTimer *_rebindTimer;
    QuartzPadState _padState;
    BOOL _observersInstalled;
    int _kbMods;
    NSMutableSet<NSNumber *> *_heldKbKeys;
    // User input preferences loaded from quartz-input-settings.json
    BOOL _keyboardMouseEnabled;
    BOOL _autoHideTouchControls;
    BOOL _pointerCapture;
    float _mouseSensitivity;
    float _scrollSpeed;
    BOOL _invertScroll;
    BOOL _swapCmdCtrl;
    BOOL _gamepadEnabled;
    BOOL _sdlDirectInput;
    BOOL _lastAutoHideState;
    // Track installed handlers so the watchdog can detect if SDL3 / UIKit overwrote them.
    id _installedKbHandler;
    id _installedMouseMovedHandler;
    id _installedScrollHandler;
    os_unfair_lock _mouseDeltaLock;
    float _pendingMouseDx;
    float _pendingMouseDy;
    BOOL _mouseDrainScheduled;
    // Haptics (CoreHaptics on GCController.haptics), custom bindings, and gyroscope aim
    BOOL _gamepadHapticsEnabled;
    id _hapticEngine;
    __weak GCController *_hapticController;
    NSMutableDictionary<NSString *, NSNumber *> *_gamepadBindings;
    BOOL _gyroEnabled;
    float _gyroSensitivity;
    BOOL _gyroInvertX;
    BOOL _gyroInvertY;
    CMMotionManager *_motionManager;
    BOOL _r3Pressed;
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
        _mouseDeltaLock = OS_UNFAIR_LOCK_INIT;
        _keyboardMouseEnabled = YES;
        _autoHideTouchControls = YES;
        _pointerCapture = YES;
        _mouseSensitivity = 1.0f;
        _scrollSpeed = 1.0f;
        _invertScroll = NO;
        _swapCmdCtrl = YES;
        _gamepadEnabled = YES;
        _sdlDirectInput = NO;
        _gamepadHapticsEnabled = YES;
        _gamepadBindings = [NSMutableDictionary dictionary];
        _gyroEnabled = NO;
        _gyroSensitivity = 1.0f;
        _gyroInvertX = NO;
        _gyroInvertY = NO;
        [self reloadInputSettings];
    }
    return self;
}

- (void)reloadInputSettings {
    NSDictionary *cfg = q_gc_read_input_settings();
    if (!cfg) return;
    if (cfg[@"keyboardMouseEnabled"])  _keyboardMouseEnabled  = [cfg[@"keyboardMouseEnabled"] boolValue];
    if (cfg[@"autoHideTouchControls"]) _autoHideTouchControls = [cfg[@"autoHideTouchControls"] boolValue];
    if (cfg[@"pointerCapture"])        _pointerCapture        = [cfg[@"pointerCapture"] boolValue];
    if (cfg[@"mouseSensitivity"]) {
        float v = [cfg[@"mouseSensitivity"] floatValue];
        _mouseSensitivity = fminf(fmaxf(v, 0.1f), 5.0f);
    }
    if (cfg[@"scrollSpeed"]) {
        float v = [cfg[@"scrollSpeed"] floatValue];
        _scrollSpeed = fminf(fmaxf(v, 0.2f), 4.0f);
    }
    if (cfg[@"invertScroll"])          _invertScroll          = [cfg[@"invertScroll"] boolValue];
    gQuartzScrollSpeedCache = _scrollSpeed;
    gQuartzInvertScrollCache = _invertScroll;
    if (cfg[@"swapCmdCtrl"])           _swapCmdCtrl           = [cfg[@"swapCmdCtrl"] boolValue];
    if (cfg[@"gamepadEnabled"])        _gamepadEnabled        = [cfg[@"gamepadEnabled"] boolValue];
    if (cfg[@"sdlDirectInput"])        _sdlDirectInput        = [cfg[@"sdlDirectInput"] boolValue];
    if (cfg[@"gamepadHaptics"])        _gamepadHapticsEnabled = [cfg[@"gamepadHaptics"] boolValue];
    if (cfg[@"gyroEnabled"])           _gyroEnabled           = [cfg[@"gyroEnabled"] boolValue];
    if (cfg[@"gyroSensitivity"]) {
        float gv = [cfg[@"gyroSensitivity"] floatValue];
        _gyroSensitivity = fminf(fmaxf(gv, 0.1f), 5.0f);
    }
    if (cfg[@"gyroInvertX"])           _gyroInvertX           = [cfg[@"gyroInvertX"] boolValue];
    if (cfg[@"gyroInvertY"])           _gyroInvertY           = [cfg[@"gyroInvertY"] boolValue];
    if ([cfg[@"gamepadBindings"] isKindOfClass:[NSDictionary class]]) {
        NSDictionary *rawMap = (NSDictionary *)cfg[@"gamepadBindings"];
        [_gamepadBindings removeAllObjects];
        for (id k in rawMap) {
            id v = rawMap[k];
            if ([k isKindOfClass:[NSString class]] && [v isKindOfClass:[NSNumber class]]) {
                _gamepadBindings[(NSString *)k] = (NSNumber *)v;
            }
        }
    }
    [self syncGyroMotionManager];
}

- (BOOL)isPointerCaptureEnabled {
    return _pointerCapture;
}

- (BOOL)isSdlDirectInputEnabled {
    return _sdlDirectInput;
}

- (BOOL)isSdlDirectPassthroughActive {
    return _sdlDirectInput && quartz_ios_is_sdl3_expected();
}

- (void)unbindPeripheralsForDirectPassthrough {
    if (@available(iOS 14.0, *)) {
        GCKeyboard *kb = [GCKeyboard coalescedKeyboard];
        if (kb && kb.keyboardInput && _installedKbHandler &&
            (id)kb.keyboardInput.keyChangedHandler == _installedKbHandler) {
            kb.keyboardInput.keyChangedHandler = nil;
        }
        _installedKbHandler = nil;
        for (GCMouse *m in [GCMouse mice]) {
            GCMouseInput *mi = m.mouseInput;
            if (mi && _installedMouseMovedHandler &&
                (id)mi.mouseMovedHandler == _installedMouseMovedHandler) {
                mi.mouseMovedHandler = nil;
                mi.leftButton.pressedChangedHandler = nil;
                mi.rightButton.pressedChangedHandler = nil;
                if (mi.middleButton) mi.middleButton.pressedChangedHandler = nil;
                mi.scroll.valueChangedHandler = nil;
            }
        }
        _installedMouseMovedHandler = nil;
        _installedScrollHandler = nil;
    }
}

- (BOOL)shouldAutoHideTouchControls {
    if (!_autoHideTouchControls) return NO;
    BOOL hasKm = _keyboardMouseEnabled && ([self hasConnectedMouse] || [self hasConnectedKeyboard]);
    BOOL hasPad = _gamepadEnabled && [self hasConnectedGamepad];
    return hasKm || hasPad;
}

- (void)notifyOverlayVisibilityIfNeeded {
    QuartzControlsOverlay *ov = _overlay;
    if (!ov) return;
    _lastAutoHideState = [self shouldAutoHideTouchControls];
    [ov refreshVisibility];
}

- (void)installObserversIfNeeded {
    if (_observersInstalled) return;
    _observersInstalled = YES;
    quartz_install_pointer_lock_swizzle();

    NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
    [nc addObserver:self
           selector:@selector(onAppDidEnterBackground:)
               name:UIApplicationDidEnterBackgroundNotification
             object:nil];
    [nc addObserver:self
           selector:@selector(onAppWillEnterForeground:)
               name:UIApplicationWillEnterForegroundNotification
             object:nil];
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
    [nc addObserver:self
           selector:@selector(onAppDidBecomeActive:)
               name:UIApplicationDidBecomeActiveNotification
             object:nil];
    [nc addObserver:self
           selector:@selector(onWindowDidBecomeKey:)
               name:UIWindowDidBecomeKeyNotification
             object:nil];

    if (@available(iOS 14.0, *)) {
        [nc addObserver:self
               selector:@selector(onMouseConnected:)
                   name:GCMouseDidConnectNotification
                 object:nil];
        [nc addObserver:self
               selector:@selector(onMouseConnected:)
                   name:GCMouseDidBecomeCurrentNotification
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

- (void)resyncAllPeripheralsForOverlay:(QuartzControlsOverlay *)overlay {
    if (!overlay || _overlay != overlay) return;
    [self reloadInputSettings];
    if ([self isSdlDirectPassthroughActive]) {
        [self unbindPeripheralsForDirectPassthrough];
        [self stopPollLoop];
        [self updatePointerLock];
        [self notifyOverlayVisibilityIfNeeded];
        return;
    }
    if (_keyboardMouseEnabled) {
        [self bindExistingMice];
        [self bindExistingKeyboard];
    }
    [self updatePollLoopState];
    [self updatePointerLock];
    [self notifyOverlayVisibilityIfNeeded];
}

- (void)startRebindWatchdog {
    if (_rebindTimer) return;
    __weak typeof(self) weakSelf = self;
    _rebindTimer = [NSTimer scheduledTimerWithTimeInterval:2.0 repeats:YES block:^(NSTimer * _Nonnull timer) {
        __strong typeof(weakSelf) strongSelf = weakSelf;
        if (!strongSelf || !strongSelf->_overlay) {
            [timer invalidate];
            if (strongSelf) strongSelf->_rebindTimer = nil;
            return;
        }
        if (quartz_ios_is_in_background()) return;
        BOOL needsRebind = NO;
        if (![strongSelf isSdlDirectPassthroughActive]) {
            if (@available(iOS 14.0, *)) {
                if (strongSelf->_keyboardMouseEnabled) {
                GCKeyboard *kb = [GCKeyboard coalescedKeyboard];
                if (kb && kb.keyboardInput && (id)kb.keyboardInput.keyChangedHandler != strongSelf->_installedKbHandler) {
                    needsRebind = YES;
                }
                for (GCMouse *m in [GCMouse mice]) {
                    if (m.mouseInput &&
                        ((id)m.mouseInput.mouseMovedHandler != strongSelf->_installedMouseMovedHandler ||
                         (id)m.mouseInput.scroll.valueChangedHandler != strongSelf->_installedScrollHandler)) {
                        needsRebind = YES;
                        break;
                    }
                }
                }
            }
        }
        BOOL curAutoHide = [strongSelf shouldAutoHideTouchControls];
        if (needsRebind) {
            [strongSelf bindExistingMice];
            [strongSelf bindExistingKeyboard];
            [strongSelf updatePointerLock];
        }
        if (curAutoHide != strongSelf->_lastAutoHideState || needsRebind) {
            [strongSelf notifyOverlayVisibilityIfNeeded];
        }
    }];
}

- (void)stopRebindWatchdog {
    if (_rebindTimer) {
        [_rebindTimer invalidate];
        _rebindTimer = nil;
    }
}

- (void)attachOverlay:(QuartzControlsOverlay *)overlay {
    if (!overlay) return;
    dispatch_async(dispatch_get_main_queue(), ^{
        [self installObserversIfNeeded];
        [self reloadInputSettings];
        self->_overlay = overlay;
        memset(&self->_padState, 0, sizeof(self->_padState));
        self->_kbMods = 0;
        [self->_heldKbKeys removeAllObjects];

        // Relinquish WKWebView first responder so iPadOS immediately routes physical
        // keyboard and pointer lock to the game surface without background/foreground cycling.
        [overlay.window endEditing:YES];

        [self syncGyroMotionManager];
        [self resyncAllPeripheralsForOverlay:overlay];
        [self startRebindWatchdog];

        NSUInteger padCount = [GCController controllers].count;
        NSUInteger mouseCount = 0;
        BOOL hasKb = NO;
        if (@available(iOS 14.0, *)) {
            mouseCount = [GCMouse mice].count;
            hasKb = ([GCKeyboard coalescedKeyboard] != nil);
        }
        NSLog(@"[QuartzGameController] Attached overlay (sunrise=%d pads=%lu mice=%lu kb=%d autoHide=%d)",
              overlay.sunriseMode ? 1 : 0,
              (unsigned long)padCount,
              (unsigned long)mouseCount,
              hasKb ? 1 : 0,
              self->_autoHideTouchControls ? 1 : 0);

        // Staged re-sync: handles Bluetooth enumeration delay, scene transition completion,
        // and SDL3/engine late initialization overwriting GCKeyboard/GCMouse handlers.
        const int64_t delaysMs[] = { 250, 800, 2000, 4000 };
        __weak typeof(self) weakSelf = self;
        for (size_t i = 0; i < sizeof(delaysMs) / sizeof(delaysMs[0]); i++) {
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, delaysMs[i] * NSEC_PER_MSEC),
                           dispatch_get_main_queue(), ^{
                __strong typeof(weakSelf) strongSelf = weakSelf;
                if (!strongSelf || strongSelf->_overlay != overlay) return;
                [strongSelf resyncAllPeripheralsForOverlay:overlay];
            });
        }
    });
}

- (void)detachOverlay:(QuartzControlsOverlay *)overlay {
    dispatch_async(dispatch_get_main_queue(), ^{
        if (self->_overlay == overlay) {
            [self releaseAllHeldKeys];
            self->_overlay = nil;
            [self stopPollLoop];
            [self stopRebindWatchdog];
            [self syncGyroMotionManager];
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
    if (![self hasConnectedMouse]) return NO;
    BOOL sdlRel = quartz_ios_is_sdl_relative_mouse_mode();
    if ([self isSdlDirectPassthroughActive]) {
        return sdlRel;
    }
    if (!_keyboardMouseEnabled) return NO;
    QuartzControlsOverlay *ov = _overlay;
    if (!ov || !ov.window || ov.hidden) return NO;
    return _pointerCapture || ov.isGrabbed || sdlRel;
}

- (void)updatePointerLock {
    if (@available(iOS 14.0, *)) {
        dispatch_block_t work = ^{
            if ([self shouldLockPointer]) {
                // Pointer lock suppresses UIHoverGestureRecognizer; clear stale hover timestamp
                // so GCMouse relative deltas immediately drive the cursor without freezing.
                quartz_ios_reset_native_pointer_hover();
            }
            for (UIScene *scene in [UIApplication sharedApplication].connectedScenes) {
                if (![scene isKindOfClass:[UIWindowScene class]]) continue;
                UIWindowScene *ws = (UIWindowScene *)scene;
                for (UIWindow *w in ws.windows) {
                    quartz_request_pointer_lock_vc(w.rootViewController);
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
            [self resyncAllPeripheralsForOverlay:self->_overlay];
        }
    });
}

- (void)onAppDidBecomeActive:(NSNotification *)note {
    (void)note;
    dispatch_async(dispatch_get_main_queue(), ^{
        if (self->_overlay) {
            [self->_overlay.window endEditing:YES];
            [self resyncAllPeripheralsForOverlay:self->_overlay];
        }
    });
}

- (void)onWindowDidBecomeKey:(NSNotification *)note {
    (void)note;
    dispatch_async(dispatch_get_main_queue(), ^{
        if (self->_overlay) {
            [self resyncAllPeripheralsForOverlay:self->_overlay];
        }
    });
}

#pragma mark - Poll Loop

- (void)updatePollLoopState {
    BOOL shouldRun = (_overlay != nil) && _gamepadEnabled && ![self isSdlDirectPassthroughActive] && ([GCController controllers].count > 0);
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
        [self reloadInputSettings];
        [self updatePollLoopState];
        [self notifyOverlayVisibilityIfNeeded];
    });
}

- (void)onControllerDisconnected:(NSNotification *)note {
    (void)note;
    NSLog(@"[QuartzGameController] Gamepad disconnected");
    dispatch_async(dispatch_get_main_queue(), ^{
        [self releaseAllHeldKeys];
        [self updatePollLoopState];
        [self notifyOverlayVisibilityIfNeeded];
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

static inline void q_sync_binding(BOOL sunriseMode, BOOL *state, BOOL now, int targetCode) {
    if (targetCode == 0) return;
    if (targetCode == -10) {
        if (!(*state) && now) quartz_ios_input_send_scroll(sunriseMode, 0.0, 1.0);
        *state = now;
        return;
    }
    if (targetCode == -11) {
        if (!(*state) && now) quartz_ios_input_send_scroll(sunriseMode, 0.0, -1.0);
        *state = now;
        return;
    }
    if (targetCode < 0) {
        int mouseBtn = (-targetCode) - 1; // -1 -> 0 (LMB), -2 -> 1 (RMB), -3 -> 2 (MMB)
        q_sync_mouse(sunriseMode, state, now, mouseBtn);
    } else {
        q_sync_key(sunriseMode, state, now, targetCode);
    }
}

- (int)bindingForButton:(NSString *)buttonName defaultCode:(int)defaultCode {
    NSNumber *custom = _gamepadBindings[buttonName];
    return custom ? custom.intValue : defaultCode;
}

- (void)setGamepadBinding:(NSString *)buttonName targetCode:(int)targetCode {
    if (!buttonName.length) return;
    dispatch_async(dispatch_get_main_queue(), ^{
        if (targetCode == 0) {
            [self->_gamepadBindings removeObjectForKey:buttonName];
        } else {
            self->_gamepadBindings[buttonName] = @(targetCode);
        }
    });
}

- (void)resetGamepadBindings {
    dispatch_async(dispatch_get_main_queue(), ^{
        [self->_gamepadBindings removeAllObjects];
    });
}

- (void)onAppDidEnterBackground:(NSNotification *)note {
    (void)note;
    dispatch_async(dispatch_get_main_queue(), ^{
        if (self->_motionManager && self->_motionManager.isGyroActive) {
            [self->_motionManager stopGyroUpdates];
        }
        if (@available(iOS 13.0, *)) {
            CHHapticEngine *engine = (CHHapticEngine *)self->_hapticEngine;
            if (engine) {
                [engine stopWithCompletionHandler:nil];
                self->_hapticEngine = nil;
                self->_hapticController = nil;
            }
        }
    });
}

- (void)onAppWillEnterForeground:(NSNotification *)note {
    (void)note;
    dispatch_async(dispatch_get_main_queue(), ^{
        [self syncGyroMotionManager];
        [self updatePollLoopState];
    });
}

- (void)syncGyroMotionManager {
    if (_gyroEnabled && _overlay != nil) {
        if (!_motionManager) {
            _motionManager = [[CMMotionManager alloc] init];
        }
        if (_motionManager.isGyroAvailable && !_motionManager.isGyroActive) {
            _motionManager.gyroUpdateInterval = 1.0 / 60.0;
            [_motionManager startGyroUpdates];
        }
    } else if (_motionManager && _motionManager.isGyroActive) {
        [_motionManager stopGyroUpdates];
    }
}

- (void)setGyroEnabled:(BOOL)enabled sensitivity:(float)sensitivity {
    dispatch_async(dispatch_get_main_queue(), ^{
        self->_gyroEnabled = enabled;
        if (sensitivity > 0.0f) {
            self->_gyroSensitivity = fminf(fmaxf(sensitivity, 0.1f), 5.0f);
        }
        [self syncGyroMotionManager];
        [self updatePollLoopState];
    });
}

- (void)triggerRumbleLow:(float)low high:(float)high durationMs:(uint32_t)durationMs {
    if (!_gamepadHapticsEnabled) return;
    if (@available(iOS 14.0, *)) {
        float clampedLow = fminf(fmaxf(low, 0.0f), 1.0f);
        float clampedHigh = fminf(fmaxf(high, 0.0f), 1.0f);
        float intensity = fmaxf(clampedLow, clampedHigh);
        if (intensity < 0.01f || durationMs == 0) return;
        float sharpness = (clampedLow + clampedHigh > 0.01f)
            ? (clampedHigh / (clampedLow + clampedHigh))
            : 0.5f;
        NSTimeInterval dur = fmin((double)durationMs / 1000.0, 2.0);

        dispatch_async(dispatch_get_main_queue(), ^{
            GCController *ctrl = GCController.current ?: [GCController controllers].firstObject;
            if (!ctrl || !ctrl.haptics) return;
            CHHapticEngine *engine = (CHHapticEngine *)self->_hapticEngine;
            if (!engine || self->_hapticController != ctrl) {
                engine = [ctrl.haptics createEngineWithLocality:GCHapticsLocalityDefault];
                if (!engine) {
                    engine = [ctrl.haptics createEngineWithLocality:GCHapticsLocalityHandles];
                }
                if (!engine) return;
                __weak typeof(self) weakSelf = self;
                __weak CHHapticEngine *weakEngine = engine;
                engine.stoppedHandler = ^(CHHapticEngineStoppedReason reason) {
                    (void)reason;
                    dispatch_async(dispatch_get_main_queue(), ^{
                        __strong typeof(weakSelf) ss = weakSelf;
                        if (ss && ss->_hapticEngine == weakEngine) {
                            ss->_hapticEngine = nil;
                            ss->_hapticController = nil;
                        }
                    });
                };
                engine.resetHandler = ^{
                    dispatch_async(dispatch_get_main_queue(), ^{
                        __strong CHHapticEngine *se = weakEngine;
                        if (se && !quartz_ios_is_in_background()) {
                            [se startAndReturnError:nil];
                        }
                    });
                };
                self->_hapticEngine = engine;
                self->_hapticController = ctrl;
                [engine startAndReturnError:nil];
            } else {
                [engine startAndReturnError:nil];
            }

            CHHapticEventParameter *pInt = [[CHHapticEventParameter alloc]
                initWithParameterID:CHHapticEventParameterIDHapticIntensity value:intensity];
            CHHapticEventParameter *pSharp = [[CHHapticEventParameter alloc]
                initWithParameterID:CHHapticEventParameterIDHapticSharpness value:sharpness];
            CHHapticEvent *ev = [[CHHapticEvent alloc]
                initWithEventType:CHHapticEventTypeHapticContinuous
                parameters:@[pInt, pSharp]
                relativeTime:0.0
                duration:dur];
            NSError *err = nil;
            CHHapticPattern *pat = [[CHHapticPattern alloc] initWithEvents:@[ev] parameters:@[] error:&err];
            if (!pat || err) return;
            id<CHHapticPatternPlayer> player = [engine createPlayerWithPattern:pat error:&err];
            if (player && !err) {
                [player startAtTime:CHHapticTimeImmediate error:nil];
            }
        });
    }
}

- (void)pollGyroForOverlay:(QuartzControlsOverlay *)ov controller:(GCController * _Nullable)ctrl {
    if (!_gyroEnabled || !ov || !ov.isGrabbed || !ov.surfaceDelegate) return;
    double gx = 0.0, gy = 0.0;
    BOOL hasSample = NO;

    // Prefer DualSense / controller built-in GCMotion gyro when available
    if (ctrl && ctrl.motion && ctrl.motion.hasRotationRate) {
        GCRotationRate rr = ctrl.motion.rotationRate;
        gx = -rr.y;
        gy = -rr.x;
        hasSample = YES;
    } else if (_motionManager && _motionManager.isGyroActive && _motionManager.gyroData) {
        CMRotationRate rr = _motionManager.gyroData.rotationRate;
        gx = -rr.y;
        gy = -rr.x;
        hasSample = YES;
    }
    if (!hasSample) return;

    // Deadzone to suppress sensor drift
    if (fabs(gx) < 0.035) gx = 0.0;
    if (fabs(gy) < 0.035) gy = 0.0;
    if (gx == 0.0 && gy == 0.0) return;

    float sens = 7.5f * (_gyroSensitivity > 0.05f ? _gyroSensitivity : 1.0f);
    sens *= [ov.surfaceDelegate quartzLookSensitivity];
    CGFloat dx = (CGFloat)(gx * sens * (_gyroInvertX ? -1.0 : 1.0));
    CGFloat dy = (CGFloat)(gy * sens * (_gyroInvertY ? -1.0 : 1.0));
    [ov.surfaceDelegate quartzDispatchPassThroughDeltaX:dx deltaY:dy];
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
    [self pollGyroForOverlay:ov controller:ctrl];
    GCExtendedGamepad *gp = ctrl.extendedGamepad;
    if (!gp || !_gamepadEnabled || [self isSdlDirectPassthroughActive]) return;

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

    // Face buttons (customizable via gamepadBindings; in menus A clicks left mouse and B presses ESC)
    int bindA = [self bindingForButton:@"buttonA" defaultCode:Q_KEY_SPACE];
    int bindB = [self bindingForButton:@"buttonB" defaultCode:Q_KEY_LSHIFT];
    int bindX = [self bindingForButton:@"buttonX" defaultCode:Q_KEY_E];
    int bindY = [self bindingForButton:@"buttonY" defaultCode:Q_KEY_Q];
    if (grabbed) {
        q_sync_mouse(sr, &_padState.aMenuClick, NO, 0);
        q_sync_key(sr, &_padState.bMenuEsc, NO, Q_KEY_ESC);
        q_sync_binding(sr, &_padState.jump, gp.buttonA.isPressed, bindA);
        q_sync_binding(sr, &_padState.sneak, gp.buttonB.isPressed, bindB);
    } else {
        q_sync_binding(sr, &_padState.jump, NO, bindA);
        q_sync_binding(sr, &_padState.sneak, NO, bindB);
        q_sync_mouse(sr, &_padState.aMenuClick, gp.buttonA.isPressed, 0);
        q_sync_key(sr, &_padState.bMenuEsc, gp.buttonB.isPressed, Q_KEY_ESC);
    }
    q_sync_binding(sr, &_padState.inv, gp.buttonX.isPressed, bindX);
    q_sync_binding(sr, &_padState.drop, gp.buttonY.isPressed, bindY);

    // Triggers -> Attack (RT) / Use (LT), with optional subtle CoreHaptics feedback on press edge
    int bindRT = [self bindingForButton:@"rightTrigger" defaultCode:-1];
    int bindLT = [self bindingForButton:@"leftTrigger" defaultCode:-2];
    BOOL rtNow = grabbed && (gp.rightTrigger.value > 0.35f);
    BOOL ltNow = gp.leftTrigger.value > 0.35f;
    if (!_padState.lmb && rtNow && _gamepadHapticsEnabled) {
        [self triggerRumbleLow:0.25f high:0.45f durationMs:35];
    }
    if (!_padState.rmb && ltNow && grabbed && _gamepadHapticsEnabled) {
        [self triggerRumbleLow:0.18f high:0.30f durationMs:25];
    }
    q_sync_binding(sr, &_padState.lmb, rtNow, bindRT);
    q_sync_binding(sr, &_padState.rmb, ltNow, bindLT);

    // Bumpers -> Hotbar scroll (or custom binding)
    int bindLB = [self bindingForButton:@"leftShoulder" defaultCode:-10];
    int bindRB = [self bindingForButton:@"rightShoulder" defaultCode:-11];
    q_sync_binding(sr, &_padState.lb, gp.leftShoulder.isPressed, bindLB);
    q_sync_binding(sr, &_padState.rb, gp.rightShoulder.isPressed, bindRB);

    // L3 -> Sprint, R3 -> customizable (default 0 / unbound), Menu -> ESC, Options -> F5
    if (@available(iOS 12.1, *)) {
        int bindL3 = [self bindingForButton:@"leftThumbstickButton" defaultCode:Q_KEY_LCTRL];
        int bindR3 = [self bindingForButton:@"rightThumbstickButton" defaultCode:0];
        q_sync_binding(sr, &_padState.sprint, gp.leftThumbstickButton.isPressed, bindL3);
        q_sync_binding(sr, &_r3Pressed, gp.rightThumbstickButton.isPressed, bindR3);
    }
    if (@available(iOS 13.0, *)) {
        int bindMenu = [self bindingForButton:@"buttonMenu" defaultCode:Q_KEY_ESC];
        int bindOpt  = [self bindingForButton:@"buttonOptions" defaultCode:Q_KEY_F5];
        q_sync_binding(sr, &_padState.pause, gp.buttonMenu.isPressed, bindMenu);
        q_sync_binding(sr, &_padState.perspective, gp.buttonOptions.isPressed, bindOpt);
    }

    // D-pad -> F3 / F1 / T / Tab (customizable)
    q_sync_binding(sr, &_padState.dUp,    gp.dpad.up.isPressed,    [self bindingForButton:@"dpadUp" defaultCode:Q_KEY_F3]);
    q_sync_binding(sr, &_padState.dDown,  gp.dpad.down.isPressed,  [self bindingForButton:@"dpadDown" defaultCode:Q_KEY_F1]);
    q_sync_binding(sr, &_padState.dLeft,  gp.dpad.left.isPressed,  [self bindingForButton:@"dpadLeft" defaultCode:Q_KEY_T]);
    q_sync_binding(sr, &_padState.dRight, gp.dpad.right.isPressed, [self bindingForButton:@"dpadRight" defaultCode:Q_KEY_TAB]);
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
        [self reloadInputSettings];
        if (kb && self->_keyboardMouseEnabled && ![self isSdlDirectPassthroughActive]) {
            [self bindKeyboard:kb];
        }
        [self notifyOverlayVisibilityIfNeeded];
    });
}

- (void)onKeyboardDisconnected:(NSNotification *)note API_AVAILABLE(ios(14.0)) {
    (void)note;
    NSLog(@"[QuartzGameController] Physical keyboard disconnected");
    dispatch_async(dispatch_get_main_queue(), ^{
        [self releaseAllHeldKeys];
        [self notifyOverlayVisibilityIfNeeded];
    });
}

- (void)bindKeyboard:(GCKeyboard *)keyboard API_AVAILABLE(ios(14.0)) {
    GCKeyboardInput *ki = keyboard.keyboardInput;
    if (!ki) return;

    __weak typeof(self) weakSelf = self;
    GCKeyboardValueChangedHandler handler = ^(GCKeyboardInput * _Nonnull input, GCControllerButtonInput * _Nonnull key, GCKeyCode keyCode, BOOL pressed) {
        (void)input; (void)key;
        if (quartz_ios_is_in_background()) return;
        int glfwKey = q_hid_to_glfw(keyCode);
        if (glfwKey == 0) return;

        dispatch_async(dispatch_get_main_queue(), ^{
            __strong typeof(weakSelf) strongSelf = weakSelf;
            QuartzControlsOverlay *ov = strongSelf ? strongSelf->_overlay : nil;
            if (!ov || !ov.window || ov.hidden || !strongSelf->_keyboardMouseEnabled) return;

            int mappedKey = glfwKey;
            if (strongSelf->_swapCmdCtrl) {
                if (mappedKey == Q_KEY_LSUPER) mappedKey = Q_KEY_LCTRL;
                else if (mappedKey == Q_KEY_RSUPER) mappedKey = Q_KEY_RCTRL;
            }

            // Update modifier mask
            int modBit = 0;
            if (mappedKey == Q_KEY_LSHIFT || mappedKey == Q_KEY_RSHIFT) modBit = Q_MOD_SHIFT;
            else if (mappedKey == Q_KEY_LCTRL || mappedKey == Q_KEY_RCTRL) modBit = Q_MOD_CONTROL;
            else if (mappedKey == Q_KEY_LALT || mappedKey == Q_KEY_RALT) modBit = Q_MOD_ALT;
            else if (mappedKey == Q_KEY_LSUPER || mappedKey == Q_KEY_RSUPER) modBit = Q_MOD_SUPER;
            if (modBit) {
                if (pressed) strongSelf->_kbMods |= modBit;
                else strongSelf->_kbMods &= ~modBit;
            }

            NSNumber *keyObj = @(mappedKey);
            if (pressed) [strongSelf->_heldKbKeys addObject:keyObj];
            else [strongSelf->_heldKbKeys removeObject:keyObj];

            BOOL sr = ov.sunriseMode;
            int mods = strongSelf->_kbMods;
            quartz_ios_input_send_key_mods(sr, mappedKey, pressed ? 1 : 0, mods);

            // In menus/chat (ungrabbed), also emit printable character events for text inputs.
            if (pressed && !ov.isGrabbed && !(mods & (Q_MOD_CONTROL | Q_MOD_SUPER))) {
                unichar ch = q_glfw_to_char(mappedKey, (mods & Q_MOD_SHIFT) != 0);
                if (ch != 0) {
                    NSString *str = [NSString stringWithCharacters:&ch length:1];
                    quartz_ios_input_send_text(sr, str);
                }
            }
        });
    };
    _installedKbHandler = [handler copy];
    ki.keyChangedHandler = _installedKbHandler;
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
    GCMouse *mouse = [note.object isKindOfClass:[GCMouse class]] ? (GCMouse *)note.object : [GCMouse current];
    NSLog(@"[QuartzGameController] Physical mouse connected/current: %@", mouse.vendorName ?: @"Mouse");
    dispatch_async(dispatch_get_main_queue(), ^{
        [self reloadInputSettings];
        if (mouse && self->_keyboardMouseEnabled && ![self isSdlDirectPassthroughActive]) {
            [self bindMouse:mouse];
        }
        [self updatePointerLock];
        [self notifyOverlayVisibilityIfNeeded];
    });
}

- (void)onMouseDisconnected:(NSNotification *)note API_AVAILABLE(ios(14.0)) {
    (void)note;
    NSLog(@"[QuartzGameController] Physical mouse disconnected");
    dispatch_async(dispatch_get_main_queue(), ^{
        [self updatePointerLock];
        [self notifyOverlayVisibilityIfNeeded];
    });
}

- (void)bindMouse:(GCMouse *)mouse API_AVAILABLE(ios(14.0)) {
    GCMouseInput *mi = mouse.mouseInput;
    if (!mi) return;

    __weak typeof(self) weakSelf = self;
    GCMouseMoved moveHandler = ^(GCMouseInput * _Nonnull input, float deltaX, float deltaY) {
        (void)input;
        if (quartz_ios_is_in_background()) return;
        __strong typeof(weakSelf) s = weakSelf;
        if (!s) return;
        BOOL shouldDispatch = NO;
        os_unfair_lock_lock(&s->_mouseDeltaLock);
        s->_pendingMouseDx += deltaX;
        s->_pendingMouseDy += deltaY;
        if (!s->_mouseDrainScheduled) {
            s->_mouseDrainScheduled = YES;
            shouldDispatch = YES;
        }
        os_unfair_lock_unlock(&s->_mouseDeltaLock);
        if (!shouldDispatch) return;
        dispatch_async(dispatch_get_main_queue(), ^{
            __strong typeof(weakSelf) strongSelf = weakSelf;
            if (!strongSelf) return;
            os_unfair_lock_lock(&strongSelf->_mouseDeltaLock);
            float dx = strongSelf->_pendingMouseDx;
            float dy = strongSelf->_pendingMouseDy;
            strongSelf->_pendingMouseDx = 0.0f;
            strongSelf->_pendingMouseDy = 0.0f;
            strongSelf->_mouseDrainScheduled = NO;
            os_unfair_lock_unlock(&strongSelf->_mouseDeltaLock);

            if (dx == 0.0f && dy == 0.0f) return;
            QuartzControlsOverlay *ov = strongSelf->_overlay;
            if (!ov || !ov.surfaceDelegate || !strongSelf->_keyboardMouseEnabled) return;
            if ([strongSelf isSdlDirectPassthroughActive]) return;
            // 处于菜单界面且（未开指针捕获 或 系统原生光标仍在悬停未锁定）时，
            // 由 UIHoverGestureRecognizer 1:1 同步系统原生光标，不再叠加 GCMouse 相对增量以免出现双光标和点击错位；
            // 3D 视角锁定态仍使用相对增量。
            if (!ov.isGrabbed && !quartz_ios_is_sdl_relative_mouse_mode() && (!strongSelf->_pointerCapture || quartz_ios_is_native_pointer_hovering())) return;
            float sens = strongSelf->_mouseSensitivity > 0.05f ? strongSelf->_mouseSensitivity : 1.0f;
            // GCMouse deltaY is upward-positive; UIKit/GLFW deltaY is downward-positive.
            [ov.surfaceDelegate quartzDispatchPassThroughDeltaX:(CGFloat)(dx * sens)
                                                         deltaY:(CGFloat)(-dy * sens)];
        });
    };
    _installedMouseMovedHandler = [moveHandler copy];
    mi.mouseMovedHandler = _installedMouseMovedHandler;

    mi.leftButton.pressedChangedHandler = ^(GCControllerButtonInput * _Nonnull btn, float value, BOOL pressed) {
        (void)btn; (void)value;
        if (quartz_ios_is_in_background()) return;
        dispatch_async(dispatch_get_main_queue(), ^{
            __strong typeof(weakSelf) strongSelf = weakSelf;
            QuartzControlsOverlay *ov = strongSelf ? strongSelf->_overlay : nil;
            if (!ov || [strongSelf isSdlDirectPassthroughActive]) return;
            quartz_ios_input_send_mouse(ov.sunriseMode, 0, pressed ? 1 : 0);
        });
    };

    mi.rightButton.pressedChangedHandler = ^(GCControllerButtonInput * _Nonnull btn, float value, BOOL pressed) {
        (void)btn; (void)value;
        if (quartz_ios_is_in_background()) return;
        dispatch_async(dispatch_get_main_queue(), ^{
            __strong typeof(weakSelf) strongSelf = weakSelf;
            QuartzControlsOverlay *ov = strongSelf ? strongSelf->_overlay : nil;
            if (!ov || [strongSelf isSdlDirectPassthroughActive]) return;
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
                if (!ov || [strongSelf isSdlDirectPassthroughActive]) return;
                quartz_ios_input_send_mouse(ov.sunriseMode, 2, pressed ? 1 : 0);
            });
        };
    }

    GCControllerDirectionPadValueChangedHandler scrollHandler = ^(GCControllerDirectionPad * _Nonnull dpad, float xValue, float yValue) {
        (void)dpad;
        if (quartz_ios_is_in_background()) return;
        if (fabsf(xValue) < 0.005f && fabsf(yValue) < 0.005f) return;
        dispatch_async(dispatch_get_main_queue(), ^{
            __strong typeof(weakSelf) strongSelf = weakSelf;
            QuartzControlsOverlay *ov = strongSelf ? strongSelf->_overlay : nil;
            if (!ov || !strongSelf->_keyboardMouseEnabled || [strongSelf isSdlDirectPassthroughActive]) return;
            gQuartzLastGCMouseScrollTs = CACurrentMediaTime();
            double mult = (double)(strongSelf->_scrollSpeed > 0.1f ? strongSelf->_scrollSpeed : 1.0f);
            if (strongSelf->_invertScroll) mult = -mult;
            // iPadOS GCMouse.scroll 常返回 [-0.5, 0.5] 小浮点；放大到至少 ±1.0 离散滚轮刻度，避免被 MC/SDL 截断为 0。
            double sx = (double)xValue;
            double sy = (double)yValue;
            if (fabs(sx) >= 0.005 && fabs(sx) < 1.0) sx = (sx > 0.0) ? 1.0 : -1.0;
            if (fabs(sy) >= 0.005 && fabs(sy) < 1.0) sy = (sy > 0.0) ? 1.0 : -1.0;
            static BOOL sLoggedGCMouseScroll = NO;
            if (!sLoggedGCMouseScroll) {
                sLoggedGCMouseScroll = YES;
                NSLog(@"[QuartzGameController] First GCMouse scroll dispatched (raw=%.3f,%.3f sent=%.2f,%.2f sdl=%d)",
                      xValue, yValue, sx * mult, sy * mult, quartz_ios_sdl3_is_active());
            }
            quartz_ios_input_send_scroll(ov.sunriseMode, sx * mult, sy * mult);
        });
    };
    _installedScrollHandler = [scrollHandler copy];
    mi.scroll.valueChangedHandler = _installedScrollHandler;
}

@end

void quartz_ios_controller_rumble(float low, float high, uint32_t duration_ms) {
    [[QuartzGameControllerManager shared] triggerRumbleLow:low high:high durationMs:duration_ms];
}

void quartz_ios_controller_set_binding(const char *button_name, int target_code) {
    if (!button_name) return;
    NSString *name = [NSString stringWithUTF8String:button_name];
    if (name.length > 0) {
        [[QuartzGameControllerManager shared] setGamepadBinding:name targetCode:target_code];
    }
}

void quartz_ios_controller_reset_bindings(void) {
    [[QuartzGameControllerManager shared] resetGamepadBindings];
}

void quartz_ios_gyro_set_enabled(BOOL enabled, float sensitivity) {
    [[QuartzGameControllerManager shared] setGyroEnabled:enabled sensitivity:sensitivity];
}
