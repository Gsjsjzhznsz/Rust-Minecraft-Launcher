// QuartzIosBridgeJvm.m — 独立编译单元：SDL3 事件/输入桥接、dlsym/MetalFX 钩子与窗口查找

#import "QuartzIosBridgeInternal.h"
#import "QuartzDyldLVBypass.h"
#include <dlfcn.h>
#include <mach/mach.h>
#include <mach/vm_map.h>
#include <mach-o/dyld.h>
#include <mach-o/loader.h>
#include <mach-o/nlist.h>
#include <math.h>
#include <objc/runtime.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>


static BOOL quartz_is_sdl_window(UIWindow * _Nullable w) {
    if (!w || w.hidden) return NO;
    if ([NSStringFromClass([w class]) hasPrefix:@"SDL_"]) return YES;
    UIViewController *vc = w.rootViewController;
    if (vc) {
        if ([NSStringFromClass([vc class]) hasPrefix:@"SDL_"]) return YES;
        if (vc.isViewLoaded && [NSStringFromClass([vc.view class]) hasPrefix:@"SDL_"]) return YES;
    }
    return NO;
}

UIWindow * _Nullable quartz_find_sdl_window(void) {
    for (UIScene *scene in [UIApplication sharedApplication].connectedScenes) {
        if (![scene isKindOfClass:[UIWindowScene class]]) continue;
        UIWindowScene *ws = (UIWindowScene *)scene;
        for (UIWindow *w in ws.windows.reverseObjectEnumerator) {
            if (quartz_is_sdl_window(w)) {
                return w;
            }
        }
    }
    return nil;
}

__weak UIWindow *gQuartzMinimizedSdlWindow = nil;

// ============================================================================
// SDL3 iOS 输入桥（参考 Prisma input_bridge_v3.m Task 53/66/82）：
//   1. 通过 _dyld_image_count + dlopen(RTLD_NOLOAD) 定位 libSDL3.dylib，避免
//      LWJGL 以 RTLD_LOCAL 加载或过早探测导致 dlsym(RTLD_DEFAULT) 永久返回 NULL。
//   2. 键盘事件同步写入 SDL_GetKeyboardState() 内部数组 + SDL_SetModState()
//      修饰键态（Prisma Task 66），并按纯函数表补齐 SDL_Keycode（Task 53）。
//   3. 鼠标移动/点击/滚轮统一按 SDL_GetWindowSize() 换算到 SDL 窗口坐标系，
//      同时维护按钮掩码，支持虚拟鼠标与第一人称相对视角。
//   4. 文本输入走静态环形缓冲区 + SDL_EVENT_TEXT_INPUT(0x303)（Task 82）。
// ============================================================================

typedef struct {
    uint32_t type;
    uint32_t reserved;
    uint64_t timestamp;
    uint32_t windowID;
    uint32_t which;
    uint32_t scancode;
    uint32_t key;
    uint16_t mod;
    uint16_t raw;
    bool down;
    bool repeat;
} QzSdlKeyboardEvent;

typedef struct {
    uint32_t type;
    uint32_t reserved;
    uint64_t timestamp;
    uint32_t windowID;
    uint32_t which;
    uint32_t state;
    float x;
    float y;
    float xrel;
    float yrel;
} QzSdlMouseMotionEvent;

typedef struct {
    uint32_t type;
    uint32_t reserved;
    uint64_t timestamp;
    uint32_t windowID;
    uint32_t which;
    uint8_t button;
    bool down;
    uint8_t clicks;
    uint8_t padding;
    float x;
    float y;
} QzSdlMouseButtonEvent;

typedef struct {
    uint32_t type;
    uint32_t reserved;
    uint64_t timestamp;
    uint32_t windowID;
    uint32_t which;
    float x;
    float y;
    uint32_t direction;
    float mouse_x;
    float mouse_y;
    int32_t integer_x;
    int32_t integer_y;
} QzSdlMouseWheelEvent;

typedef struct {
    uint32_t type;
    uint32_t reserved;
    uint64_t timestamp;
    uint32_t windowID;
    const char *text;
} QzSdlTextInputEvent;

typedef struct {
    uint32_t type;
    uint32_t reserved;
    uint64_t timestamp;
    uint32_t windowID;
    int32_t data1;
    int32_t data2;
} QzSdlWindowEvent;

typedef union {
    uint32_t type;
    QzSdlWindowEvent window;
    QzSdlKeyboardEvent key;
    QzSdlMouseMotionEvent motion;
    QzSdlMouseButtonEvent button;
    QzSdlMouseWheelEvent wheel;
    QzSdlTextInputEvent text;
    uint8_t padding[128];
} QzSdlEvent;

typedef bool (*qz_fn_SDL_PushEvent)(QzSdlEvent *);
typedef uint64_t (*qz_fn_SDL_GetTicksNS)(void);
typedef void *(*qz_fn_SDL_GetFocus)(void);
typedef void **(*qz_fn_SDL_GetWindows)(int *);
typedef uint32_t (*qz_fn_SDL_GetWindowID)(void *);
typedef bool (*qz_fn_SDL_GetWindowSize)(void *, int *, int *);
typedef bool (*qz_fn_SDL_GetWindowRelativeMouseMode)(void *);
typedef const bool *(*qz_fn_SDL_GetKeyboardState)(int *);
typedef uint16_t (*qz_fn_SDL_GetModState)(void);
typedef void (*qz_fn_SDL_SetModState)(uint16_t);
typedef void (*qz_fn_SDL_free)(void *);

static void *gQzSdlHandle = NULL;
static qz_fn_SDL_PushEvent gQzSdlPushEvent = NULL;
static qz_fn_SDL_GetTicksNS gQzSdlGetTicksNS = NULL;
static qz_fn_SDL_GetFocus gQzSdlGetKbFocus = NULL;
static qz_fn_SDL_GetFocus gQzSdlGetMsFocus = NULL;
static qz_fn_SDL_GetWindows gQzSdlGetWindows = NULL;
static qz_fn_SDL_GetWindowID gQzSdlGetWindowID = NULL;
static qz_fn_SDL_GetWindowSize gQzSdlGetWindowSize = NULL;
static qz_fn_SDL_GetWindowRelativeMouseMode gQzSdlGetRelMode = NULL;
static qz_fn_SDL_GetKeyboardState gQzSdlGetKbState = NULL;
static qz_fn_SDL_GetModState gQzSdlGetModState = NULL;
static qz_fn_SDL_SetModState gQzSdlSetModState = NULL;
static qz_fn_SDL_free gQzSdlFree = NULL;

static bool *gQzSdlKbState = NULL;
static int gQzSdlKbNumKeys = 0;
static uint16_t gQzSdlVirtualMods = 0;
static uint32_t gQzSdlMouseButtonMask = 0;

static void *(*gQzOrigDlsym)(void *, const char *) = dlsym;

static void *quartz_sdl3_dlsym(void *handle, const char *name) {
    void *sym = handle ? gQzOrigDlsym(handle, name) : NULL;
    if (!sym) sym = gQzOrigDlsym(RTLD_DEFAULT, name);
    return sym;
}

BOOL quartz_sdl3_ensure_symbols(void) {
    if (gQzSdlPushEvent != NULL) return YES;

    void *handle = gQzSdlHandle;
    if (!handle) {
        uint32_t count = _dyld_image_count();
        for (uint32_t i = 0; i < count; i++) {
            const char *img = _dyld_get_image_name(i);
            if (!img) continue;
            if (strstr(img, "libSDL3") != NULL) {
                handle = dlopen(img, RTLD_NOLOAD | RTLD_LAZY);
                if (handle) {
                    gQzSdlHandle = handle;
                    break;
                }
            }
        }
    }

    qz_fn_SDL_PushEvent push = (qz_fn_SDL_PushEvent)quartz_sdl3_dlsym(handle, "SDL_PushEvent");
    if (!push) return NO;

    gQzSdlPushEvent = push;
    gQzSdlGetTicksNS = (qz_fn_SDL_GetTicksNS)quartz_sdl3_dlsym(handle, "SDL_GetTicksNS");
    gQzSdlGetKbFocus = (qz_fn_SDL_GetFocus)quartz_sdl3_dlsym(handle, "SDL_GetKeyboardFocus");
    gQzSdlGetMsFocus = (qz_fn_SDL_GetFocus)quartz_sdl3_dlsym(handle, "SDL_GetMouseFocus");
    gQzSdlGetWindows = (qz_fn_SDL_GetWindows)quartz_sdl3_dlsym(handle, "SDL_GetWindows");
    gQzSdlGetWindowID = (qz_fn_SDL_GetWindowID)quartz_sdl3_dlsym(handle, "SDL_GetWindowID");
    gQzSdlGetWindowSize = (qz_fn_SDL_GetWindowSize)quartz_sdl3_dlsym(handle, "SDL_GetWindowSize");
    gQzSdlGetRelMode = (qz_fn_SDL_GetWindowRelativeMouseMode)quartz_sdl3_dlsym(handle, "SDL_GetWindowRelativeMouseMode");
    gQzSdlGetKbState = (qz_fn_SDL_GetKeyboardState)quartz_sdl3_dlsym(handle, "SDL_GetKeyboardState");
    gQzSdlGetModState = (qz_fn_SDL_GetModState)quartz_sdl3_dlsym(handle, "SDL_GetModState");
    gQzSdlSetModState = (qz_fn_SDL_SetModState)quartz_sdl3_dlsym(handle, "SDL_SetModState");
    gQzSdlFree = (qz_fn_SDL_free)quartz_sdl3_dlsym(handle, "SDL_free");

    QLOG(@"[QuartzIosBridge] SDL3 input symbols resolved (handle=%p push=%p rel=%p kb=%p winSize=%p)",
         handle, (void *)gQzSdlPushEvent, (void *)gQzSdlGetRelMode,
         (void *)gQzSdlGetKbState, (void *)gQzSdlGetWindowSize);
    return YES;
}

// ---------------------------------------------------------------------------
// SDL3 dlsym 兼容钩子（移植自 Prisma sdl3_hook.m Task 65/50/110/114）
//
// 解决 MC 26.3 / 26.4 在 iOS SDL3 下“所有按键和虚拟鼠标完全无响应”的根因：
//   1. Task 65：MC SDLEventHandler.handleKeyEvent 在 minecraft.execute(lambda)
//      内延迟调用 SDL_GetWindowFromEvent(event)，此时 pollEvents 已复用缓冲区
//      → 返回 NULL → KeyboardHandler.keyPress 首行 handle==0L 直接丢弃全部按键。
//      钩住 SDL_GetWindowFromEvent，真实返回 NULL 时回落已捕获主窗口句柄。
//   2. Task 50/110：SDL_GetWindowFlags 在前台强制置 SDL_WINDOW_INPUT_FOCUS(0x200)
//      并剥离 MINIMIZED(0x40)/HIDDEN(0x4)，防止 MC 判定失焦忽略输入。
//   3. 钩住 SDL_CreateWindow / SDL_CreateWindowWithProperties 精确捕获主窗口指针，
//      并主动补发 WINDOW_FOCUS_GAINED(0x20E) + WINDOW_MOUSE_ENTER(0x20C)。
//   4. 钩住 SDL_SetWindowRelativeMouseMode 实时同步 gQzSdlRelativeMouseMode。
//   5. Task 114：SDL_StartTextInput* / SDL_StopTextInput 主线程化；SDL_InitSubSystem
//      前置禁 SDL_TOUCH_MOUSE_EVENTS=0 / SDL_MOUSE_TOUCH_EVENTS=0 防原生触摸抢占。
// ---------------------------------------------------------------------------

typedef void *(*qz_fn_SDL_CreateWindow)(const char *, int, int, uint64_t);
typedef void *(*qz_fn_SDL_CreateWindowWithProperties)(uint32_t);
typedef bool (*qz_fn_SDL_GL_SetAttribute)(int, int);
typedef void *(*qz_fn_SDL_GL_CreateContext)(void *);
typedef bool (*qz_fn_SDL_GL_MakeCurrent)(void *, void *);
typedef bool (*qz_fn_SDL_GL_DestroyContext)(void *);
typedef const char *(*qz_fn_SDL_GetError)(void);
typedef void (*qz_fn_SDL_DestroyWindow)(void *);
typedef void *(*qz_fn_SDL_GetWindowFromEvent)(const void *);
typedef uint64_t (*qz_fn_SDL_GetWindowFlags)(void *);
typedef bool (*qz_fn_SDL_SetWindowRelativeMouseMode)(void *, bool);
typedef bool (*qz_fn_SDL_GetWindowRelativeMouseMode)(void *);
typedef bool (*qz_fn_SDL_SetWindowMouseGrab)(void *, bool);
typedef bool (*qz_fn_SDL_GetWindowMouseGrab)(void *);
typedef bool (*qz_fn_SDL_SetWindowKeyboardGrab)(void *, bool);
typedef bool (*qz_fn_SDL_GetWindowKeyboardGrab)(void *);
typedef bool (*qz_fn_SDL_HideCursor)(void);
typedef bool (*qz_fn_SDL_ShowCursor)(void);
typedef bool (*qz_fn_SDL_CursorVisible)(void);
typedef uint32_t (*qz_fn_SDL_GetMouseState)(float *, float *);
typedef void (*qz_fn_SDL_WarpMouseInWindow)(void *, float, float);
typedef bool (*qz_fn_SDL_StartTextInput)(void *);

extern BOOL quartz_ios_has_hardware_mouse(void);
extern BOOL quartz_ios_is_pointer_capture_enabled(void);
extern BOOL quartz_ios_is_sdl_direct_input_enabled(void);
typedef bool (*qz_fn_SDL_StartTextInputWithProperties)(void *, uint32_t);
typedef bool (*qz_fn_SDL_StopTextInput)(void *);
typedef bool (*qz_fn_SDL_SetTextInputArea)(void *, const void *, int);
typedef bool (*qz_fn_SDL_ClearComposition)(void *);
typedef bool (*qz_fn_SDL_TextInputActive)(void *);
typedef bool (*qz_fn_SDL_InitSubSystem)(uint32_t);
typedef void (*qz_fn_SDL_LogOutputFunction)(void *userdata, int category, int priority, const char *message);
typedef void (*qz_fn_SDL_SetLogOutputFunction)(qz_fn_SDL_LogOutputFunction callback, void *userdata);
typedef void (*qz_fn_SDL_GetLogOutputFunction)(qz_fn_SDL_LogOutputFunction *callback, void **userdata);
typedef int (*qz_fn_SDL_AssertionHandler)(const void *data, void *userdata);
typedef void (*qz_fn_SDL_SetAssertionHandler)(qz_fn_SDL_AssertionHandler handler, void *userdata);
typedef bool (*qz_fn_SDL_SetHint)(const char *, const char *);
typedef void *(*qz_fn_SDL_LoadFunction)(void *, const char *);
typedef bool (*qz_fn_SDL_GetWindowSizeInPixels)(void *, int *, int *);
typedef float (*qz_fn_SDL_GetWindowPixelDensity)(void *);
typedef bool (*qz_fn_SDL_PollEvent)(QzSdlEvent *);
typedef bool (*qz_fn_SDL_WaitEvent)(QzSdlEvent *);

void *gQzSdlCapturedWindow = NULL;
static BOOL gQzSdlSubSystemInited = NO;
static volatile BOOL gQzSdlRelativeMouseMode = NO;
static volatile BOOL gQzSdlMouseGrab = NO;
static volatile BOOL gQzSdlKeyboardGrab = NO;
static volatile BOOL gQzSdlCursorVisible = YES;
volatile BOOL gQzAppBackgrounded = NO;
static volatile BOOL gQzSdlTextInputActive = NO;
static void *gQzSdlSyncedWindow = NULL;
static int gQzSdlSyncedWinW = 0;
static int gQzSdlSyncedWinH = 0;
static BOOL gQzSdlSyncedAfterTouch = NO;

static qz_fn_SDL_CreateWindow gQzRealSdlCreateWindow = NULL;
static qz_fn_SDL_CreateWindowWithProperties gQzRealSdlCreateWindowWithProps = NULL;
static qz_fn_SDL_GL_SetAttribute gQzRealSdlGLSetAttribute = NULL;
static qz_fn_SDL_GL_CreateContext gQzRealSdlGLCreateContext = NULL;
static qz_fn_SDL_GL_MakeCurrent gQzRealSdlGLMakeCurrent = NULL;
static qz_fn_SDL_GL_DestroyContext gQzRealSdlGLDestroyContext = NULL;
static qz_fn_SDL_GetError gQzRealSdlGetError = NULL;
static int gQzSdlGlMajor = 0;
static int gQzSdlGlMinor = 0;
static int gQzSdlGlProfile = 0;
static qz_fn_SDL_DestroyWindow gQzRealSdlDestroyWindow = NULL;
static qz_fn_SDL_GetWindowFromEvent gQzRealSdlGetWindowFromEvent = NULL;
static qz_fn_SDL_GetWindowFlags gQzRealSdlGetWindowFlags = NULL;
static qz_fn_SDL_SetWindowRelativeMouseMode gQzRealSdlSetRelMode = NULL;
static qz_fn_SDL_GetWindowRelativeMouseMode gQzRealSdlGetRelMode = NULL;
static qz_fn_SDL_SetWindowMouseGrab gQzRealSdlSetMouseGrab = NULL;
static qz_fn_SDL_GetWindowMouseGrab gQzRealSdlGetMouseGrab = NULL;
static qz_fn_SDL_SetWindowKeyboardGrab gQzRealSdlSetKbGrab = NULL;
static qz_fn_SDL_GetWindowKeyboardGrab gQzRealSdlGetKbGrab = NULL;
static qz_fn_SDL_HideCursor gQzRealSdlHideCursor = NULL;
static qz_fn_SDL_ShowCursor gQzRealSdlShowCursor = NULL;
static qz_fn_SDL_CursorVisible gQzRealSdlCursorVisible = NULL;
static qz_fn_SDL_GetMouseState gQzRealSdlGetMouseState = NULL;
static qz_fn_SDL_WarpMouseInWindow gQzRealSdlWarpMouseInWindow = NULL;
static qz_fn_SDL_StartTextInput gQzRealSdlStartTextInput = NULL;
static qz_fn_SDL_StartTextInputWithProperties gQzRealSdlStartTextInputWithProps = NULL;
static qz_fn_SDL_StopTextInput gQzRealSdlStopTextInput = NULL;
static qz_fn_SDL_InitSubSystem gQzRealSdlInitSubSystem = NULL;
static qz_fn_SDL_SetLogOutputFunction gQzRealSdlSetLogOutputFunction = NULL;
static qz_fn_SDL_GetLogOutputFunction gQzRealSdlGetLogOutputFunction = NULL;
static qz_fn_SDL_SetAssertionHandler gQzRealSdlSetAssertionHandler = NULL;
static qz_fn_SDL_LogOutputFunction gQzJavaSdlLogCallback = NULL;
static void *gQzJavaSdlLogUserdata = NULL;
static qz_fn_SDL_LoadFunction gQzRealSdlLoadFunction = NULL;
static qz_fn_SDL_GetWindowSizeInPixels gQzRealSdlGetWindowSizeInPixels = NULL;
static qz_fn_SDL_GetWindowSize gQzRealSdlGetWindowSize = NULL;
static qz_fn_SDL_GetWindowPixelDensity gQzRealSdlGetWindowPixelDensity = NULL;
static qz_fn_SDL_GetWindowPixelDensity gQzRealSdlGetWindowDisplayScale = NULL;
static qz_fn_SDL_PollEvent gQzRealSdlPollEvent = NULL;
static qz_fn_SDL_WaitEvent gQzRealSdlWaitEvent = NULL;
static BOOL gQzSdlLoggedPixelSize = NO;

static void *quartz_sdl3_primary_window(void) {
    if (gQzSdlCapturedWindow != NULL) return gQzSdlCapturedWindow;
    if (!quartz_sdl3_ensure_symbols()) return NULL;
    void *win = gQzSdlGetKbFocus ? gQzSdlGetKbFocus() : NULL;
    if (!win && gQzSdlGetMsFocus) win = gQzSdlGetMsFocus();
    if (!win && gQzSdlGetWindows) {
        int count = 0;
        void **wins = gQzSdlGetWindows(&count);
        if (wins && count > 0) win = wins[0];
        if (wins && gQzSdlFree) gQzSdlFree(wins);
    }
    return win;
}

static const uint32_t kQzSdlSynthMouseID = 0x515A0001u; // "QZ01" — distinguishes Quartz proxy events from SDL3 native UIKit/GCMouse events

static double quartz_sdl3_upscale_scale(void) {
    static double sCachedScale = -1.0;
    static uint32_t sRefreshTick = 0;
    if (sCachedScale > 0.0 && ((++sRefreshTick) & 0xFFu) != 0) {
        return sCachedScale;
    }
    const char *backend = getenv("QUARTZ_UPSCALE_BACKEND");
    BOOL active = (backend != NULL && (strcmp(backend, "metalfx") == 0 || strcmp(backend, "auto") == 0));
    if (!active) {
        sCachedScale = 1.0;
        return 1.0;
    }
    const char *scaleStr = getenv("QUARTZ_UPSCALE_SCALE");
    double scale = (scaleStr && scaleStr[0]) ? strtod(scaleStr, NULL) : 0.67;
    if (scale < 0.50) scale = 0.50;
    if (scale > 1.00) scale = 1.00;
    sCachedScale = scale;
    return scale;
}

static void quartz_sdl3_scale_dim(int *w, int *h, BOOL evenAlign) {
    double scale = quartz_sdl3_upscale_scale();
    if (scale >= 0.999) return;
    if (w && *w >= 64) {
        int sw = (int)llround((double)(*w) * scale);
        if (evenAlign) sw &= ~1;
        *w = sw >= 64 ? sw : 64;
    }
    if (h && *h >= 64) {
        int sh = (int)llround((double)(*h) * scale);
        if (evenAlign) sh &= ~1;
        *h = sh >= 64 ? sh : 64;
    }
}

// 同步 SDL3 逻辑窗口尺寸到 MC 的 Window.width / Window.height。
// MC 26.x Window.<init> 把 width/height 初始化为默认 854x480 后仅调用 SDL_GetWindowSizeInPixels
// 更新 framebufferWidth/Height，从不主动调用 SDL_GetWindowSize；除非收到 SDL_EVENT_WINDOW_RESIZED(0x206)，
// 否则 MouseHandler.getScaledXPos 会用 854x480 缩放实际按 SDL_GetWindowSize(如 1180x820) 发送的坐标，导致严重偏移。
void quartz_sdl3_sync_window_size(BOOL force) {
    if (!quartz_sdl3_ensure_symbols() || !gQzSdlPushEvent || !gQzSdlGetWindowSize) return;
    void *win = quartz_sdl3_primary_window();
    if (!win) return;
    uint32_t wid = gQzSdlGetWindowID ? gQzSdlGetWindowID(win) : 0;
    if (wid == 0) return;
    int ww = 0, wh = 0;
    if (!gQzSdlGetWindowSize(win, &ww, &wh) || ww <= 0 || wh <= 0) return;
    quartz_sdl3_scale_dim(&ww, &wh, NO);
    if (!force && win == gQzSdlSyncedWindow && ww == gQzSdlSyncedWinW && wh == gQzSdlSyncedWinH) {
        return;
    }
    int rawW = 0, rawH = 0;
    gQzSdlGetWindowSize(win, &rawW, &rawH);
    CGFloat screenScale = [UIScreen mainScreen].scale;
    if (screenScale < 1.0) screenScale = 2.0;
    int pxW = (int)llround((double)rawW * (double)screenScale);
    int pxH = (int)llround((double)rawH * (double)screenScale);
    quartz_sdl3_scale_dim(&pxW, &pxH, YES);

    QzSdlEvent ev;
    memset(&ev, 0, sizeof(ev));
    ev.type = 0x206u; // SDL_EVENT_WINDOW_RESIZED
    ev.window.timestamp = gQzSdlGetTicksNS ? gQzSdlGetTicksNS() : 0;
    ev.window.windowID = wid;
    ev.window.data1 = (int32_t)ww;
    ev.window.data2 = (int32_t)wh;
    if (gQzSdlPushEvent(&ev)) {
        gQzSdlSyncedWindow = win;
        gQzSdlSyncedWinW = ww;
        gQzSdlSyncedWinH = wh;
        QLOG(@"[QuartzSdlHook] pushed SDL_EVENT_WINDOW_RESIZED(%dx%d, px=%dx%d, wid=%u, force=%d)",
             ww, wh, pxW, pxH, wid, force ? 1 : 0);
    }
    if (pxW >= 64 && pxH >= 64) {
        QzSdlEvent pev;
        memset(&pev, 0, sizeof(pev));
        pev.type = 0x207u; // SDL_EVENT_WINDOW_PIXEL_SIZE_CHANGED
        pev.window.timestamp = gQzSdlGetTicksNS ? gQzSdlGetTicksNS() : 0;
        pev.window.windowID = wid;
        pev.window.data1 = (int32_t)pxW;
        pev.window.data2 = (int32_t)pxH;
        gQzSdlPushEvent(&pev);
    }
}

void quartz_sdl3_push_focus_events(void) {
    if (!quartz_sdl3_ensure_symbols() || !gQzSdlPushEvent) return;
    void *win = quartz_sdl3_primary_window();
    uint32_t wid = (win && gQzSdlGetWindowID) ? gQzSdlGetWindowID(win) : 0;
    if (wid == 0) return;
    uint32_t types[2] = { 0x20Cu, 0x20Eu }; // SDL_EVENT_WINDOW_MOUSE_ENTER, SDL_EVENT_WINDOW_FOCUS_GAINED
    for (int i = 0; i < 2; i++) {
        QzSdlEvent ev;
        memset(&ev, 0, sizeof(ev));
        ev.type = types[i];
        ev.window.timestamp = gQzSdlGetTicksNS ? gQzSdlGetTicksNS() : 0;
        ev.window.windowID = wid;
        gQzSdlPushEvent(&ev);
    }
    quartz_sdl3_sync_window_size(NO);
}

static bool qz_hook_SDL_GL_SetAttribute(int attr, int value) {
    // SDL3 constants: MAJOR=17, MINOR=18, PROFILE_MASK=21 (CORE=1, COMPAT=2, ES=4)
    if (attr == 17) gQzSdlGlMajor = value;
    else if (attr == 18) gQzSdlGlMinor = value;
    else if (attr == 21) gQzSdlGlProfile = value;

    // OpenGL ES has no 3.3 version (max is 3.2). MC 26.2+ RenderPearl asks SDL3 for
    // OpenGL 3.3, and on iOS SDL3 defaults to ES profile -> "OpenGL ES 3.3 context could not be created"
    // -> silent fallback to Vulkan (MoltenVK). Clamp ES 3.3+ -> ES 3.2 (or try Core 3.3 if requested).
    if (attr == 18 && value >= 3 && gQzSdlGlMajor == 3 &&
        (gQzSdlGlProfile == 0 || gQzSdlGlProfile == 4)) {
        QLOG(@"[QuartzSdlHook] clamping impossible OpenGL ES %d.%d -> 3.2 (profile=%d)",
             gQzSdlGlMajor, value, gQzSdlGlProfile);
        value = 2;
        gQzSdlGlMinor = 2;
    } else if (attr == 21 && value == 4 && gQzSdlGlMajor == 3 && gQzSdlGlMinor >= 3) {
        QLOG(@"[QuartzSdlHook] clamping minor %d -> 2 for OpenGL ES profile", gQzSdlGlMinor);
        gQzSdlGlMinor = 2;
        if (gQzRealSdlGLSetAttribute) {
            gQzRealSdlGLSetAttribute(18, 2);
        }
    }
    return gQzRealSdlGLSetAttribute ? gQzRealSdlGLSetAttribute(attr, value) : false;
}

static void *qz_sdl_gl_create_context_try(void *window) {
    @try {
        return gQzRealSdlGLCreateContext(window);
    } @catch (NSException *ex) {
        QLOG(@"[QuartzSdlHook] SDL_GL_CreateContext NSException: %@ - %@", ex.name, ex.reason);
        return NULL;
    }
}

static void *qz_hook_SDL_GL_CreateContext(void *window) {
    if (!gQzRealSdlGLCreateContext) return NULL;
    if (!gQzRealSdlGetError) {
        void *h = gQzSdlHandle ? gQzSdlHandle : RTLD_DEFAULT;
        gQzRealSdlGetError = (qz_fn_SDL_GetError)dlsym(h, "SDL_GetError");
    }
    if (!gQzRealSdlGLMakeCurrent) {
        void *h = gQzSdlHandle ? gQzSdlHandle : RTLD_DEFAULT;
        gQzRealSdlGLMakeCurrent = (qz_fn_SDL_GL_MakeCurrent)dlsym(h, "SDL_GL_MakeCurrent");
    }

    // SDL3 UIKit_GL_CreateContext creates/attaches SDL_uikitopenglview (UIView/CAEAGLLayer),
    // which throws NSInternalInconsistencyException ("Call must be made on main thread")
    // when invoked from Java's Render thread on iOS 26/27. Run creation on main thread,
    // unbind from main thread, and bind to the calling Render thread immediately after.
    BOOL callerIsMain = [NSThread isMainThread];
    __block void *ctx = NULL;
    void (^createBlock)(void) = ^{
        ctx = qz_sdl_gl_create_context_try(window);
        if (!ctx && gQzRealSdlGLSetAttribute) {
            const char *err = gQzRealSdlGetError ? gQzRealSdlGetError() : "unknown";
            QLOG(@"[QuartzSdlHook] SDL_GL_CreateContext failed (%d.%d profile=%d): %s; retrying ES 3.2 -> ES 3.0",
                 gQzSdlGlMajor, gQzSdlGlMinor, gQzSdlGlProfile, err ? err : "unknown");
            // Retry ES 3.2
            gQzRealSdlGLSetAttribute(21, 4);
            gQzRealSdlGLSetAttribute(17, 3);
            gQzRealSdlGLSetAttribute(18, 2);
            ctx = qz_sdl_gl_create_context_try(window);
            if (!ctx) {
                // Retry ES 3.0 (native iOS EAGL3 max minor is 0)
                gQzRealSdlGLSetAttribute(18, 0);
                ctx = qz_sdl_gl_create_context_try(window);
            }
            if (ctx) {
                QLOG(@"[QuartzSdlHook] SDL_GL_CreateContext retry SUCCEEDED (ctx=%p)", ctx);
            } else {
                const char *err2 = gQzRealSdlGetError ? gQzRealSdlGetError() : "unknown";
                QLOG(@"[QuartzSdlHook] SDL_GL_CreateContext retry FAILED: %s", err2 ? err2 : "unknown");
            }
        } else if (ctx) {
            QLOG(@"[QuartzSdlHook] SDL_GL_CreateContext OK (ctx=%p, %d.%d profile=%d)",
                 ctx, gQzSdlGlMajor, gQzSdlGlMinor, gQzSdlGlProfile);
        }
        if (ctx && !callerIsMain && gQzRealSdlGLMakeCurrent) {
            gQzRealSdlGLMakeCurrent(window, NULL);
        }
    };

    if (callerIsMain) {
        createBlock();
    } else {
        dispatch_sync(dispatch_get_main_queue(), createBlock);
        if (ctx && gQzRealSdlGLMakeCurrent) {
            bool ok = gQzRealSdlGLMakeCurrent(window, ctx);
            QLOG(@"[QuartzSdlHook] SDL_GL_MakeCurrent(caller thread) -> %s", ok ? "OK" : "FAILED");
        }
    }
    return ctx;
}

static bool qz_hook_SDL_GL_DestroyContext(void *context) {
    if (!gQzRealSdlGLDestroyContext) return false;
    __block bool ok = false;
    void (^destroyBlock)(void) = ^{
        @try {
            ok = gQzRealSdlGLDestroyContext(context);
        } @catch (NSException *ex) {
            QLOG(@"[QuartzSdlHook] SDL_GL_DestroyContext NSException: %@ - %@", ex.name, ex.reason);
            ok = false;
        }
    };
    if ([NSThread isMainThread]) {
        destroyBlock();
    } else {
        dispatch_sync(dispatch_get_main_queue(), destroyBlock);
    }
    return ok;
}

static void *qz_hook_SDL_CreateWindow(const char *title, int w, int h, uint64_t flags) {
    quartz_install_sdl_metalfx_layer_hook();
    void *win = gQzRealSdlCreateWindow ? gQzRealSdlCreateWindow(title, w, h, flags) : NULL;
    if (win) {
        gQzSdlCapturedWindow = win;
        QLOG(@"[QuartzSdlHook] captured SDL_CreateWindow=%p (%dx%d)", win, w, h);
        quartz_sdl3_push_focus_events();
    }
    return win;
}

static void *qz_hook_SDL_CreateWindowWithProperties(uint32_t props) {
    quartz_install_sdl_metalfx_layer_hook();
    void *win = gQzRealSdlCreateWindowWithProps ? gQzRealSdlCreateWindowWithProps(props) : NULL;
    if (win) {
        gQzSdlCapturedWindow = win;
        QLOG(@"[QuartzSdlHook] captured SDL_CreateWindowWithProperties=%p", win);
        quartz_sdl3_push_focus_events();
    }
    return win;
}

static void qz_hook_SDL_DestroyWindow(void *window) {
    if (window && window == gQzSdlCapturedWindow) {
        gQzSdlCapturedWindow = NULL;
    }
    if (window && window == gQzSdlSyncedWindow) {
        gQzSdlSyncedWindow = NULL;
        gQzSdlSyncedWinW = 0;
        gQzSdlSyncedWinH = 0;
        gQzSdlSyncedAfterTouch = NO;
    }
    if (gQzRealSdlDestroyWindow) gQzRealSdlDestroyWindow(window);
}

static void *qz_hook_SDL_GetWindowFromEvent(const void *event) {
    void *w = gQzRealSdlGetWindowFromEvent ? gQzRealSdlGetWindowFromEvent(event) : NULL;
    if (w == NULL) {
        w = quartz_sdl3_primary_window();
    }
    return w;
}

static uint64_t qz_hook_SDL_GetWindowFlags(void *window) {
    uint64_t f = gQzRealSdlGetWindowFlags ? gQzRealSdlGetWindowFlags(window) : 0;
    if (gQzAppBackgrounded) {
        return f & ~0x40ull & ~0x4ull;
    }
    return (f | 0x200ull) & ~0x40ull & ~0x4ull;
}

BOOL quartz_ios_is_sdl_relative_mouse_mode(void) {
    return gQzSdlRelativeMouseMode;
}

// iOS UIKit 的原生 SDL_SetWindowRelativeMouseMode 在未锁指针时会返回 false ("That operation is not supported")，
// 导致 MC 26.4 MouseHandler 反复报错且视角抓取异常；同步更新 iPadOS prefersPointerLocked。
extern void quartz_ios_reset_native_pointer_hover(void);

static bool qz_hook_SDL_SetWindowRelativeMouseMode(void *window, bool enabled) {
    gQzSdlRelativeMouseMode = enabled ? YES : NO;
    if (enabled) {
        quartz_ios_reset_native_pointer_hover();
    }
    dispatch_async(dispatch_get_main_queue(), ^{
        if (gQuartzSurfaceView) {
            gQuartzGrabbed = enabled ? YES : NO;
            [gQuartzSurfaceView.controlsOverlay setGrabbed:gQuartzGrabbed];
            [gQuartzSurfaceView quartzUpdateCursorVisual];
        }
        [[QuartzGameControllerManager shared] updatePointerLock];
    });
    if (quartz_ios_is_sdl_direct_input_enabled() && gQzRealSdlSetRelMode) {
        bool ok = gQzRealSdlSetRelMode(window, enabled);
        return ok || !enabled || quartz_ios_has_hardware_mouse();
    }
    return true;
}

static bool qz_hook_SDL_GetWindowRelativeMouseMode(void *window) {
    if (quartz_ios_is_sdl_direct_input_enabled() && gQzRealSdlGetRelMode) {
        return gQzRealSdlGetRelMode(window) || gQzSdlRelativeMouseMode;
    }
    return gQzSdlRelativeMouseMode ? true : false;
}

static bool qz_hook_SDL_SetWindowMouseGrab(void *window, bool grabbed) {
    gQzSdlMouseGrab = grabbed ? YES : NO;
    [[QuartzGameControllerManager shared] updatePointerLock];
    if (quartz_ios_is_sdl_direct_input_enabled() && gQzRealSdlSetMouseGrab) {
        bool ok = gQzRealSdlSetMouseGrab(window, grabbed);
        return ok || !grabbed || quartz_ios_has_hardware_mouse();
    }
    return true;
}

static bool qz_hook_SDL_GetWindowMouseGrab(void *window) {
    if (quartz_ios_is_sdl_direct_input_enabled() && gQzRealSdlGetMouseGrab) {
        return gQzRealSdlGetMouseGrab(window);
    }
    return gQzSdlMouseGrab ? true : false;
}

static bool qz_hook_SDL_SetWindowKeyboardGrab(void *window, bool grabbed) {
    gQzSdlKeyboardGrab = grabbed ? YES : NO;
    if (quartz_ios_is_sdl_direct_input_enabled() && gQzRealSdlSetKbGrab) {
        return gQzRealSdlSetKbGrab(window, grabbed);
    }
    return true;
}

static bool qz_hook_SDL_GetWindowKeyboardGrab(void *window) {
    if (quartz_ios_is_sdl_direct_input_enabled() && gQzRealSdlGetKbGrab) {
        return gQzRealSdlGetKbGrab(window);
    }
    return gQzSdlKeyboardGrab ? true : false;
}

static bool qz_hook_SDL_HideCursor(void) {
    gQzSdlCursorVisible = NO;
    if (quartz_ios_is_sdl_direct_input_enabled() && gQzRealSdlHideCursor) {
        return gQzRealSdlHideCursor();
    }
    return true;
}

static bool qz_hook_SDL_ShowCursor(void) {
    gQzSdlCursorVisible = YES;
    if (quartz_ios_is_sdl_direct_input_enabled() && gQzRealSdlShowCursor) {
        return gQzRealSdlShowCursor();
    }
    return true;
}

static bool qz_hook_SDL_CursorVisible(void) {
    if (quartz_ios_is_sdl_direct_input_enabled() && gQzRealSdlCursorVisible) {
        return gQzRealSdlCursorVisible();
    }
    return gQzSdlCursorVisible ? true : false;
}

static void quartz_sdl3_point_to_sdl_coords(CGPoint pt, CGSize viewBounds, float *outX, float *outY, float *outScaleX, float *outScaleY);
static CGSize quartz_active_overlay_bounds_size(void);


static uint32_t qz_hook_SDL_GetMouseState(float *x, float *y) {
    if (quartz_ios_is_sdl_direct_input_enabled() && gQzRealSdlGetMouseState) {
        uint32_t mask = gQzRealSdlGetMouseState(x, y);
        double scale = quartz_sdl3_upscale_scale();
        if (scale < 0.999) {
            if (x) *x = (float)((double)(*x) * scale);
            if (y) *y = (float)((double)(*y) * scale);
        }
        return mask;
    }
    float sx = 0.0f, sy = 0.0f;
    quartz_sdl3_point_to_sdl_coords(gQuartzCursorPt, quartz_active_overlay_bounds_size(), &sx, &sy, NULL, NULL);
    if (x) *x = sx;
    if (y) *y = sy;
    return gQzSdlMouseButtonMask;
}

static void qz_hook_SDL_WarpMouseInWindow(void *window, float x, float y) {
    if (quartz_ios_is_sdl_direct_input_enabled() && gQzRealSdlWarpMouseInWindow) {
        double scale = quartz_sdl3_upscale_scale();
        if (scale < 0.999 && scale > 0.01) {
            x = (float)((double)x / scale);
            y = (float)((double)y / scale);
        }
        gQzRealSdlWarpMouseInWindow(window, x, y);
        return;
    }
    CGSize bsz = quartz_active_overlay_bounds_size();
    int ww = 0, wh = 0;
    void *win = window ? window : quartz_sdl3_primary_window();
    if (win && gQzSdlGetWindowSize && gQzSdlGetWindowSize(win, &ww, &wh) && ww > 0 && wh > 0) {
        quartz_sdl3_scale_dim(&ww, &wh, NO);
        CGFloat ptX = (CGFloat)x * (bsz.width / (CGFloat)ww);
        CGFloat ptY = (CGFloat)y * (bsz.height / (CGFloat)wh);
        gQuartzCursorPt = CGPointMake(MIN(MAX(0.0, ptX), MAX(1.0, bsz.width)),
                                      MIN(MAX(0.0, ptY), MAX(1.0, bsz.height)));
        gQuartzCursorInit = YES;
        if (!gQzSdlRelativeMouseMode) {
            quartz_sdl3_push_mouse_motion_pt(gQuartzCursorPt, 0.0, 0.0);
        }
    }
}

// iOS 文本输入由 QuartzControlsOverlay 的隐藏 UITextField + quartz_ios_sdl3_send_text 接管。
// 此前用 dispatch_sync(main) 调 SDL_StartTextInput* 会在 MC 26.4 LanguageSelectScreen.init()
// 聚焦搜索框时与主线程/UIKit 产生死锁（且 SDL_SetTextInputArea / SDL_ClearComposition 未拦截会直接在渲染线程碰 UIKit）。
// 改为纯非阻塞状态跟踪，彻底消除打开语言/搜索框界面时渲染线程卡死。
static bool qz_hook_SDL_StartTextInput(void *window) {
    (void)window;
    gQzSdlTextInputActive = YES;
    return true;
}

static bool qz_hook_SDL_StartTextInputWithProperties(void *window, uint32_t props) {
    (void)window;
    (void)props;
    gQzSdlTextInputActive = YES;
    return true;
}

static bool qz_hook_SDL_StopTextInput(void *window) {
    (void)window;
    gQzSdlTextInputActive = NO;
    return true;
}

static bool qz_hook_SDL_SetTextInputArea(void *window, const void *rect, int cursor) {
    (void)window;
    (void)rect;
    (void)cursor;
    return true;
}

static bool qz_hook_SDL_ClearComposition(void *window) {
    (void)window;
    return true;
}

static bool qz_hook_SDL_TextInputActive(void *window) {
    (void)window;
    return gQzSdlTextInputActive ? true : false;
}

// iOS 26/27 TXM（含 LiveContainer）：OpenJDK JIT 运行在 TXM 双映射区域，但 LWJGL 的
// libffi ffi_closure_alloc 分配的闭包跳板页不在 TXM RX 区域内，SDL_LogMessageV 一跳转
// 到 Java 回调即刻触发 SIGBUS (BUS_ADRALN)。拦截 SDL_SetLogOutputFunction 改为原生 C
// 日志函数输出到 stderr（保留 launch-*.log 诊断日志），彻底规避 libffi 闭包崩溃。
static void qz_safe_sdl_log_output(void *userdata, int category, int priority, const char *message) {
    (void)userdata;
    if (!message) return;
    fprintf(stderr, "[SDL3][cat=%d pri=%d] %s\n", category, priority, message);
    fflush(stderr);
}

static void qz_hook_SDL_SetLogOutputFunction(qz_fn_SDL_LogOutputFunction callback, void *userdata) {
    gQzJavaSdlLogCallback = callback;
    gQzJavaSdlLogUserdata = userdata;
    if (gQzRealSdlSetLogOutputFunction) {
        gQzRealSdlSetLogOutputFunction(callback ? qz_safe_sdl_log_output : NULL, NULL);
    }
    fprintf(stderr, "[QuartzSdlHook] intercepted SDL_SetLogOutputFunction(%p) -> native log shim (TXM SIGBUS guard)\n",
            (void *)callback);
    fflush(stderr);
}

static void qz_hook_SDL_GetLogOutputFunction(qz_fn_SDL_LogOutputFunction *callback, void **userdata) {
    if (gQzJavaSdlLogCallback) {
        if (callback) *callback = gQzJavaSdlLogCallback;
        if (userdata) *userdata = gQzJavaSdlLogUserdata;
        return;
    }
    if (gQzRealSdlGetLogOutputFunction) {
        gQzRealSdlGetLogOutputFunction(callback, userdata);
    }
}

static void qz_hook_SDL_SetAssertionHandler(qz_fn_SDL_AssertionHandler handler, void *userdata) {
    (void)handler;
    (void)userdata;
    if (gQzRealSdlSetAssertionHandler) {
        gQzRealSdlSetAssertionHandler(NULL, NULL);
    }
}

static bool qz_hook_SDL_InitSubSystem(uint32_t flags) {
    gQzSdlSubSystemInited = YES;
    if (!quartz_ios_is_sdl_direct_input_enabled()) {
        qz_fn_SDL_SetHint setHint = (qz_fn_SDL_SetHint)gQzOrigDlsym(RTLD_DEFAULT, "SDL_SetHint");
        if (setHint) {
            setHint("SDL_TOUCH_MOUSE_EVENTS", "0");
            setHint("SDL_MOUSE_TOUCH_EVENTS", "0");
        }
    }
    return gQzRealSdlInitSubSystem ? gQzRealSdlInitSubSystem(flags) : false;
}

static void *quartz_sdl3_wrap_symbol(const char *name, void *real);

// 与 QuartzMetalFXLayer.quartzScaledSizeForNative: 保持 1:1 一致，
// 防止 MC 26.x (SDL3+MoltenVK) 用原生像素尺寸建 swapchain 而 QuartzMetalFXLayer
// 返回缩放后代理纹理触发每帧 VK_ERROR_OUT_OF_DATE_KHR 无限重建黑屏。
static void quartz_sdl3_canonical_sizes(void *window, int *outWinW, int *outWinH, int *outPxW, int *outPxH) {
    int rawW = 0, rawH = 0;
    if (window && gQzSdlGetWindowSize) {
        gQzSdlGetWindowSize(window, &rawW, &rawH);
    }
    if (rawW < 64 || rawH < 64) {
        CGSize b = [UIScreen mainScreen].bounds.size;
        rawW = (int)llround(b.width);
        rawH = (int)llround(b.height);
    }
    CGFloat screenScale = [UIScreen mainScreen].scale;
    if (screenScale < 1.0) screenScale = 2.0;
    int winW = rawW, winH = rawH;
    int pxW = (int)llround((double)rawW * (double)screenScale);
    int pxH = (int)llround((double)rawH * (double)screenScale);
    quartz_sdl3_scale_dim(&winW, &winH, NO);
    quartz_sdl3_scale_dim(&pxW, &pxH, YES);
    if (outWinW) *outWinW = winW;
    if (outWinH) *outWinH = winH;
    if (outPxW) *outPxW = pxW;
    if (outPxH) *outPxH = pxH;
}

static void quartz_sdl3_rewrite_window_event(QzSdlEvent *ev) {
    if (!ev) return;
    double scale = quartz_sdl3_upscale_scale();
    if (scale >= 0.999) return;
    if (ev->type == 0x206u || ev->type == 0x207u) {
        void *win = quartz_sdl3_primary_window();
        int winW = 0, winH = 0, pxW = 0, pxH = 0;
        quartz_sdl3_canonical_sizes(win, &winW, &winH, &pxW, &pxH);
        if (ev->type == 0x206u && winW >= 64 && winH >= 64) {
            ev->window.data1 = (int32_t)winW;
            ev->window.data2 = (int32_t)winH;
        } else if (ev->type == 0x207u && pxW >= 64 && pxH >= 64) {
            ev->window.data1 = (int32_t)pxW;
            ev->window.data2 = (int32_t)pxH;
        }
    } else if (quartz_ios_is_sdl_direct_input_enabled()) {
        float sf = (float)scale;
        if (ev->type == 0x400u) { // SDL_EVENT_MOUSE_MOTION
            ev->motion.x *= sf;
            ev->motion.y *= sf;
            ev->motion.xrel *= sf;
            ev->motion.yrel *= sf;
        } else if (ev->type == 0x401u || ev->type == 0x402u) { // SDL_EVENT_MOUSE_BUTTON_DOWN / UP
            ev->button.x *= sf;
            ev->button.y *= sf;
        } else if (ev->type == 0x403u) { // SDL_EVENT_MOUSE_WHEEL
            ev->wheel.mouse_x *= sf;
            ev->wheel.mouse_y *= sf;
        }
    }
}

static bool qz_hook_SDL_GetWindowSizeInPixels(void *window, int *w, int *h) {
    bool ok = gQzRealSdlGetWindowSizeInPixels ? gQzRealSdlGetWindowSizeInPixels(window, w, h) : false;
    if (!ok) return false;
    int rawW = w ? *w : 0;
    int rawH = h ? *h : 0;
    double scale = quartz_sdl3_upscale_scale();
    if (scale < 0.999) {
        int pxW = 0, pxH = 0;
        quartz_sdl3_canonical_sizes(window, NULL, NULL, &pxW, &pxH);
        if (pxW >= 64 && pxH >= 64) {
            if (w) *w = pxW;
            if (h) *h = pxH;
        } else {
            quartz_sdl3_scale_dim(w, h, YES);
        }
    }
    if (!gQzSdlLoggedPixelSize) {
        gQzSdlLoggedPixelSize = YES;
        QLOG(@"[QuartzSdlHook] SDL_GetWindowSizeInPixels raw=%dx%d -> %dx%d",
             rawW, rawH, w ? *w : 0, h ? *h : 0);
    }
    return true;
}

// 同步缩放逻辑窗口尺寸与像素密度，避免 MC 26.x 用未缩放的 SDL_GetWindowSize(1180x820)
// 布局 UI 却绘制到 MetalFX 代理交换链(1580x1098)，导致画面放大 ~1.5x 并被裁切。
static bool qz_hook_SDL_GetWindowSize(void *window, int *w, int *h) {
    bool ok = gQzRealSdlGetWindowSize ? gQzRealSdlGetWindowSize(window, w, h) : false;
    if (!ok) return false;
    quartz_sdl3_scale_dim(w, h, NO);
    return true;
}

static float qz_hook_SDL_GetWindowPixelDensity(void *window) {
    CGFloat screenScale = [UIScreen mainScreen].scale;
    if (quartz_sdl3_upscale_scale() < 0.999 && screenScale >= 1.0) {
        return (float)screenScale;
    }
    float density = gQzRealSdlGetWindowPixelDensity ? gQzRealSdlGetWindowPixelDensity(window) : 1.0f;
    return density > 0.0f ? density : 1.0f;
}

static float qz_hook_SDL_GetWindowDisplayScale(void *window) {
    CGFloat screenScale = [UIScreen mainScreen].scale;
    if (quartz_sdl3_upscale_scale() < 0.999 && screenScale >= 1.0) {
        return (float)screenScale;
    }
    float ds = gQzRealSdlGetWindowDisplayScale ? gQzRealSdlGetWindowDisplayScale(window) : 1.0f;
    return ds > 0.0f ? ds : 1.0f;
}

static BOOL quartz_sdl3_should_drop_native_input(const QzSdlEvent *ev) {
    if (!ev || quartz_ios_is_sdl_direct_input_enabled()) return NO;
    uint32_t t = ev->type;
    // In launcher proxy mode, QuartzControlsOverlay / QuartzGameController owns all pointer & touch input
    // and tags synthetic SDL events with kQzSdlSynthMouseID. Drop SDL3's own UIKit/GCMouse mouse & finger
    // events so they never collide with Quartz deltas (eliminates SDL camera twitching/jitter).
    if (t == 0x400u) return ev->motion.which != kQzSdlSynthMouseID;
    if (t == 0x401u || t == 0x402u) return ev->button.which != kQzSdlSynthMouseID;
    if (t == 0x403u) return ev->wheel.which != kQzSdlSynthMouseID;
    if (t == 0x700u || t == 0x701u || t == 0x702u) return YES; // SDL_EVENT_FINGER_DOWN / UP / MOTION
    return NO;
}

static bool qz_hook_SDL_PollEvent(QzSdlEvent *event) {
    if (!gQzRealSdlPollEvent) return false;
    while (gQzRealSdlPollEvent(event)) {
        if (event && quartz_sdl3_should_drop_native_input(event)) {
            continue;
        }
        if (event) {
            quartz_sdl3_rewrite_window_event(event);
        }
        return true;
    }
    return false;
}

static bool qz_hook_SDL_WaitEvent(QzSdlEvent *event) {
    if (!gQzRealSdlWaitEvent) return false;
    while (gQzRealSdlWaitEvent(event)) {
        if (event && quartz_sdl3_should_drop_native_input(event)) {
            continue;
        }
        if (event) {
            quartz_sdl3_rewrite_window_event(event);
        }
        return true;
    }
    return false;
}

static void *qz_hook_SDL_LoadFunction(void *handle, const char *name) {
    void *real = gQzRealSdlLoadFunction ? gQzRealSdlLoadFunction(handle, name) : NULL;
    if (!real || !name) return real;
    return quartz_sdl3_wrap_symbol(name, real);
}

static void *quartz_sdl3_wrap_symbol(const char *name, void *real) {
    if (!name || !real) return real;
    if (strcmp(name, "SDL_GL_SetAttribute") == 0) {
        if (!gQzRealSdlGLSetAttribute) gQzRealSdlGLSetAttribute = (qz_fn_SDL_GL_SetAttribute)real;
        return (void *)qz_hook_SDL_GL_SetAttribute;
    }
    if (strcmp(name, "SDL_GL_CreateContext") == 0) {
        if (!gQzRealSdlGLCreateContext) gQzRealSdlGLCreateContext = (qz_fn_SDL_GL_CreateContext)real;
        if (!gQzRealSdlGetError && gQzSdlHandle) gQzRealSdlGetError = (qz_fn_SDL_GetError)dlsym(gQzSdlHandle, "SDL_GetError");
        if (!gQzRealSdlGLMakeCurrent && gQzSdlHandle) gQzRealSdlGLMakeCurrent = (qz_fn_SDL_GL_MakeCurrent)dlsym(gQzSdlHandle, "SDL_GL_MakeCurrent");
        return (void *)qz_hook_SDL_GL_CreateContext;
    }
    if (strcmp(name, "SDL_GL_DestroyContext") == 0) {
        if (!gQzRealSdlGLDestroyContext) gQzRealSdlGLDestroyContext = (qz_fn_SDL_GL_DestroyContext)real;
        return (void *)qz_hook_SDL_GL_DestroyContext;
    }
    if (strcmp(name, "SDL_CreateWindow") == 0) {
        if (!gQzRealSdlCreateWindow) gQzRealSdlCreateWindow = (qz_fn_SDL_CreateWindow)real;
        return (void *)qz_hook_SDL_CreateWindow;
    }
    if (strcmp(name, "SDL_CreateWindowWithProperties") == 0) {
        if (!gQzRealSdlCreateWindowWithProps) gQzRealSdlCreateWindowWithProps = (qz_fn_SDL_CreateWindowWithProperties)real;
        return (void *)qz_hook_SDL_CreateWindowWithProperties;
    }
    if (strcmp(name, "SDL_DestroyWindow") == 0) {
        if (!gQzRealSdlDestroyWindow) gQzRealSdlDestroyWindow = (qz_fn_SDL_DestroyWindow)real;
        return (void *)qz_hook_SDL_DestroyWindow;
    }
    if (strcmp(name, "SDL_GetWindowFromEvent") == 0) {
        if (!gQzRealSdlGetWindowFromEvent) gQzRealSdlGetWindowFromEvent = (qz_fn_SDL_GetWindowFromEvent)real;
        return (void *)qz_hook_SDL_GetWindowFromEvent;
    }
    if (strcmp(name, "SDL_GetWindowFlags") == 0) {
        if (!gQzRealSdlGetWindowFlags) gQzRealSdlGetWindowFlags = (qz_fn_SDL_GetWindowFlags)real;
        return (void *)qz_hook_SDL_GetWindowFlags;
    }
    if (strcmp(name, "SDL_SetWindowRelativeMouseMode") == 0) {
        if (!gQzRealSdlSetRelMode) gQzRealSdlSetRelMode = (qz_fn_SDL_SetWindowRelativeMouseMode)real;
        return (void *)qz_hook_SDL_SetWindowRelativeMouseMode;
    }
    if (strcmp(name, "SDL_GetWindowRelativeMouseMode") == 0) {
        if (!gQzRealSdlGetRelMode) gQzRealSdlGetRelMode = (qz_fn_SDL_GetWindowRelativeMouseMode)real;
        return (void *)qz_hook_SDL_GetWindowRelativeMouseMode;
    }
    if (strcmp(name, "SDL_SetWindowMouseGrab") == 0) {
        if (!gQzRealSdlSetMouseGrab) gQzRealSdlSetMouseGrab = (qz_fn_SDL_SetWindowMouseGrab)real;
        return (void *)qz_hook_SDL_SetWindowMouseGrab;
    }
    if (strcmp(name, "SDL_GetWindowMouseGrab") == 0) {
        if (!gQzRealSdlGetMouseGrab) gQzRealSdlGetMouseGrab = (qz_fn_SDL_GetWindowMouseGrab)real;
        return (void *)qz_hook_SDL_GetWindowMouseGrab;
    }
    if (strcmp(name, "SDL_SetWindowKeyboardGrab") == 0) {
        if (!gQzRealSdlSetKbGrab) gQzRealSdlSetKbGrab = (qz_fn_SDL_SetWindowKeyboardGrab)real;
        return (void *)qz_hook_SDL_SetWindowKeyboardGrab;
    }
    if (strcmp(name, "SDL_GetWindowKeyboardGrab") == 0) {
        if (!gQzRealSdlGetKbGrab) gQzRealSdlGetKbGrab = (qz_fn_SDL_GetWindowKeyboardGrab)real;
        return (void *)qz_hook_SDL_GetWindowKeyboardGrab;
    }
    if (strcmp(name, "SDL_HideCursor") == 0) {
        if (!gQzRealSdlHideCursor) gQzRealSdlHideCursor = (qz_fn_SDL_HideCursor)real;
        return (void *)qz_hook_SDL_HideCursor;
    }
    if (strcmp(name, "SDL_ShowCursor") == 0) {
        if (!gQzRealSdlShowCursor) gQzRealSdlShowCursor = (qz_fn_SDL_ShowCursor)real;
        return (void *)qz_hook_SDL_ShowCursor;
    }
    if (strcmp(name, "SDL_CursorVisible") == 0) {
        if (!gQzRealSdlCursorVisible) gQzRealSdlCursorVisible = (qz_fn_SDL_CursorVisible)real;
        return (void *)qz_hook_SDL_CursorVisible;
    }
    if (strcmp(name, "SDL_GetMouseState") == 0) {
        if (!gQzRealSdlGetMouseState) gQzRealSdlGetMouseState = (qz_fn_SDL_GetMouseState)real;
        return (void *)qz_hook_SDL_GetMouseState;
    }
    if (strcmp(name, "SDL_WarpMouseInWindow") == 0) {
        if (!gQzRealSdlWarpMouseInWindow) gQzRealSdlWarpMouseInWindow = (qz_fn_SDL_WarpMouseInWindow)real;
        return (void *)qz_hook_SDL_WarpMouseInWindow;
    }
    if (strcmp(name, "SDL_StartTextInput") == 0) {
        if (!gQzRealSdlStartTextInput) gQzRealSdlStartTextInput = (qz_fn_SDL_StartTextInput)real;
        return (void *)qz_hook_SDL_StartTextInput;
    }
    if (strcmp(name, "SDL_StartTextInputWithProperties") == 0) {
        if (!gQzRealSdlStartTextInputWithProps) gQzRealSdlStartTextInputWithProps = (qz_fn_SDL_StartTextInputWithProperties)real;
        return (void *)qz_hook_SDL_StartTextInputWithProperties;
    }
    if (strcmp(name, "SDL_StopTextInput") == 0) {
        if (!gQzRealSdlStopTextInput) gQzRealSdlStopTextInput = (qz_fn_SDL_StopTextInput)real;
        return (void *)qz_hook_SDL_StopTextInput;
    }
    if (strcmp(name, "SDL_SetTextInputArea") == 0) {
        return (void *)qz_hook_SDL_SetTextInputArea;
    }
    if (strcmp(name, "SDL_ClearComposition") == 0) {
        return (void *)qz_hook_SDL_ClearComposition;
    }
    if (strcmp(name, "SDL_TextInputActive") == 0) {
        return (void *)qz_hook_SDL_TextInputActive;
    }
    if (strcmp(name, "SDL_SetLogOutputFunction") == 0) {
        if (!gQzRealSdlSetLogOutputFunction) gQzRealSdlSetLogOutputFunction = (qz_fn_SDL_SetLogOutputFunction)real;
        return (void *)qz_hook_SDL_SetLogOutputFunction;
    }
    if (strcmp(name, "SDL_GetLogOutputFunction") == 0) {
        if (!gQzRealSdlGetLogOutputFunction) gQzRealSdlGetLogOutputFunction = (qz_fn_SDL_GetLogOutputFunction)real;
        return (void *)qz_hook_SDL_GetLogOutputFunction;
    }
    if (strcmp(name, "SDL_SetAssertionHandler") == 0) {
        if (!gQzRealSdlSetAssertionHandler) gQzRealSdlSetAssertionHandler = (qz_fn_SDL_SetAssertionHandler)real;
        return (void *)qz_hook_SDL_SetAssertionHandler;
    }
    if (strcmp(name, "SDL_InitSubSystem") == 0) {
        if (!gQzRealSdlInitSubSystem) gQzRealSdlInitSubSystem = (qz_fn_SDL_InitSubSystem)real;
        return (void *)qz_hook_SDL_InitSubSystem;
    }
    if (strcmp(name, "SDL_GetWindowSizeInPixels") == 0) {
        if (!gQzRealSdlGetWindowSizeInPixels) gQzRealSdlGetWindowSizeInPixels = (qz_fn_SDL_GetWindowSizeInPixels)real;
        return (void *)qz_hook_SDL_GetWindowSizeInPixels;
    }
    if (strcmp(name, "SDL_GetWindowSize") == 0) {
        if (!gQzRealSdlGetWindowSize) gQzRealSdlGetWindowSize = (qz_fn_SDL_GetWindowSize)real;
        return (void *)qz_hook_SDL_GetWindowSize;
    }
    if (strcmp(name, "SDL_GetWindowPixelDensity") == 0) {
        if (!gQzRealSdlGetWindowPixelDensity) gQzRealSdlGetWindowPixelDensity = (qz_fn_SDL_GetWindowPixelDensity)real;
        return (void *)qz_hook_SDL_GetWindowPixelDensity;
    }
    if (strcmp(name, "SDL_GetWindowDisplayScale") == 0) {
        if (!gQzRealSdlGetWindowDisplayScale) gQzRealSdlGetWindowDisplayScale = (qz_fn_SDL_GetWindowPixelDensity)real;
        return (void *)qz_hook_SDL_GetWindowDisplayScale;
    }
    if (strcmp(name, "SDL_PollEvent") == 0) {
        if (!gQzRealSdlPollEvent) gQzRealSdlPollEvent = (qz_fn_SDL_PollEvent)real;
        return (void *)qz_hook_SDL_PollEvent;
    }
    if (strcmp(name, "SDL_WaitEvent") == 0) {
        if (!gQzRealSdlWaitEvent) gQzRealSdlWaitEvent = (qz_fn_SDL_WaitEvent)real;
        return (void *)qz_hook_SDL_WaitEvent;
    }
    if (strcmp(name, "SDL_LoadFunction") == 0) {
        if (!gQzRealSdlLoadFunction) gQzRealSdlLoadFunction = (qz_fn_SDL_LoadFunction)real;
        return (void *)qz_hook_SDL_LoadFunction;
    }
    return real;
}

// ---------------------------------------------------------------------------
// 32MB 栈专用线程（glslang / spirv-cross 深度递归防 JVM 1MB 栈溢出）
// ---------------------------------------------------------------------------

typedef void *(*qz_fn_shaderc_compile)(
    const void *compiler,
    const char *source_text,
    size_t source_text_size,
    int shader_kind,
    const char *input_file_name,
    const char *entry_point_name,
    const void *additional_options);
typedef int (*qz_fn_spvc_context_parse_spirv)(
    void *context,
    const uint32_t *spirv,
    size_t word_count,
    void **parsed_ir);
typedef int (*qz_fn_spvc_compiler_compile)(
    void *compiler,
    const char **source);

static qz_fn_shaderc_compile gQzRealShadercSpv = NULL;
static qz_fn_shaderc_compile gQzRealShadercAsm = NULL;
static qz_fn_shaderc_compile gQzRealShadercPre = NULL;
static qz_fn_spvc_context_parse_spirv gQzRealSpvcParse = NULL;
static qz_fn_spvc_compiler_compile gQzRealSpvcCompile = NULL;

typedef struct {
    void (*fn)(void *ctx);
    void *ctx;
} QzBigStackJob;

static pthread_mutex_t gQzBigStackCallMu = PTHREAD_MUTEX_INITIALIZER;
static pthread_mutex_t gQzBigStackStateMu = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t gQzBigStackReqCond = PTHREAD_COND_INITIALIZER;
static pthread_cond_t gQzBigStackDoneCond = PTHREAD_COND_INITIALIZER;
static pthread_t gQzBigStackThread;
static BOOL gQzBigStackReady = NO;
static BOOL gQzBigStackHasJob = NO;
static BOOL gQzBigStackDone = NO;
static QzBigStackJob gQzBigStackJob = { NULL, NULL };

static void *quartz_big_stack_worker(void *arg) {
    (void)arg;
    pthread_setname_np("quartz-shader-32m");
    pthread_mutex_lock(&gQzBigStackStateMu);
    for (;;) {
        while (!gQzBigStackHasJob) {
            pthread_cond_wait(&gQzBigStackReqCond, &gQzBigStackStateMu);
        }
        QzBigStackJob job = gQzBigStackJob;
        gQzBigStackHasJob = NO;
        pthread_mutex_unlock(&gQzBigStackStateMu);

        if (job.fn) {
            job.fn(job.ctx);
        }

        pthread_mutex_lock(&gQzBigStackStateMu);
        gQzBigStackDone = YES;
        pthread_cond_signal(&gQzBigStackDoneCond);
    }
    return NULL;
}

static BOOL quartz_big_stack_ensure_worker(void) {
    if (gQzBigStackReady) return YES;
    pthread_attr_t attr;
    if (pthread_attr_init(&attr) != 0) return NO;
    (void)pthread_attr_setstacksize(&attr, 32u * 1024u * 1024u);
    int rc = pthread_create(&gQzBigStackThread, &attr, quartz_big_stack_worker, NULL);
    pthread_attr_destroy(&attr);
    if (rc == 0) {
        gQzBigStackReady = YES;
        QLOG(@"[QuartzStackHook] spawned 32MB-stack worker thread for shaderc/spvc");
        return YES;
    }
    QLOG(@"[QuartzStackHook] failed to spawn 32MB-stack worker thread (rc=%d)", rc);
    return NO;
}

static void quartz_run_on_32mb_stack(void (*fn)(void *), void *ctx) {
    if (!fn) return;
    if (gQzBigStackReady && pthread_equal(pthread_self(), gQzBigStackThread)) {
        fn(ctx);
        return;
    }
    pthread_mutex_lock(&gQzBigStackCallMu);
    if (!quartz_big_stack_ensure_worker()) {
        pthread_mutex_unlock(&gQzBigStackCallMu);
        fn(ctx);
        return;
    }
    pthread_mutex_lock(&gQzBigStackStateMu);
    gQzBigStackJob.fn = fn;
    gQzBigStackJob.ctx = ctx;
    gQzBigStackDone = NO;
    gQzBigStackHasJob = YES;
    pthread_cond_signal(&gQzBigStackReqCond);
    while (!gQzBigStackDone) {
        pthread_cond_wait(&gQzBigStackDoneCond, &gQzBigStackStateMu);
    }
    pthread_mutex_unlock(&gQzBigStackStateMu);
    pthread_mutex_unlock(&gQzBigStackCallMu);
}

typedef struct {
    qz_fn_shaderc_compile real;
    const void *compiler;
    const char *source_text;
    size_t source_text_size;
    int shader_kind;
    const char *input_file_name;
    const char *entry_point_name;
    const void *additional_options;
    void *result;
} QzShadercCallCtx;

static void quartz_shaderc_call_trampoline(void *p) {
    QzShadercCallCtx *c = (QzShadercCallCtx *)p;
    c->result = c->real ? c->real(
        c->compiler, c->source_text, c->source_text_size, c->shader_kind,
        c->input_file_name, c->entry_point_name, c->additional_options) : NULL;
}

static void *qz_hook_shaderc_compile_into_spv(
    const void *compiler, const char *source_text, size_t source_text_size,
    int shader_kind, const char *input_file_name, const char *entry_point_name,
    const void *additional_options) {
    QzShadercCallCtx ctx = {
        gQzRealShadercSpv, compiler, source_text, source_text_size,
        shader_kind, input_file_name, entry_point_name, additional_options, NULL
    };
    quartz_run_on_32mb_stack(quartz_shaderc_call_trampoline, &ctx);
    return ctx.result;
}

static void *qz_hook_shaderc_compile_into_spv_assembly(
    const void *compiler, const char *source_text, size_t source_text_size,
    int shader_kind, const char *input_file_name, const char *entry_point_name,
    const void *additional_options) {
    QzShadercCallCtx ctx = {
        gQzRealShadercAsm, compiler, source_text, source_text_size,
        shader_kind, input_file_name, entry_point_name, additional_options, NULL
    };
    quartz_run_on_32mb_stack(quartz_shaderc_call_trampoline, &ctx);
    return ctx.result;
}

static void *qz_hook_shaderc_compile_into_preprocessed_text(
    const void *compiler, const char *source_text, size_t source_text_size,
    int shader_kind, const char *input_file_name, const char *entry_point_name,
    const void *additional_options) {
    QzShadercCallCtx ctx = {
        gQzRealShadercPre, compiler, source_text, source_text_size,
        shader_kind, input_file_name, entry_point_name, additional_options, NULL
    };
    quartz_run_on_32mb_stack(quartz_shaderc_call_trampoline, &ctx);
    return ctx.result;
}

typedef struct {
    qz_fn_spvc_context_parse_spirv real;
    void *context;
    const uint32_t *spirv;
    size_t word_count;
    void **parsed_ir;
    int result;
} QzSpvcParseCtx;

static void quartz_spvc_parse_trampoline(void *p) {
    QzSpvcParseCtx *c = (QzSpvcParseCtx *)p;
    c->result = c->real ? c->real(c->context, c->spirv, c->word_count, c->parsed_ir) : -1;
}

static int qz_hook_spvc_context_parse_spirv(
    void *context, const uint32_t *spirv, size_t word_count, void **parsed_ir) {
    QzSpvcParseCtx ctx = { gQzRealSpvcParse, context, spirv, word_count, parsed_ir, -1 };
    quartz_run_on_32mb_stack(quartz_spvc_parse_trampoline, &ctx);
    return ctx.result;
}

typedef struct {
    qz_fn_spvc_compiler_compile real;
    void *compiler;
    const char **source;
    int result;
} QzSpvcCompileCtx;

static void quartz_spvc_compile_trampoline(void *p) {
    QzSpvcCompileCtx *c = (QzSpvcCompileCtx *)p;
    c->result = c->real ? c->real(c->compiler, c->source) : -1;
}

static int qz_hook_spvc_compiler_compile(void *compiler, const char **source) {
    QzSpvcCompileCtx ctx = { gQzRealSpvcCompile, compiler, source, -1 };
    quartz_run_on_32mb_stack(quartz_spvc_compile_trampoline, &ctx);
    return ctx.result;
}

static void *quartz_shader_wrap_symbol(const char *name, void *real) {
    if (!name || !real) return real;
    if (strcmp(name, "shaderc_compile_into_spv") == 0) {
        if (!gQzRealShadercSpv) {
            gQzRealShadercSpv = (qz_fn_shaderc_compile)real;
            QLOG(@"[QuartzStackHook] dlsym intercepted: shaderc_compile_into_spv -> 32MB-stack wrapper");
        }
        return (void *)qz_hook_shaderc_compile_into_spv;
    }
    if (strcmp(name, "shaderc_compile_into_spv_assembly") == 0) {
        if (!gQzRealShadercAsm) {
            gQzRealShadercAsm = (qz_fn_shaderc_compile)real;
            QLOG(@"[QuartzStackHook] dlsym intercepted: shaderc_compile_into_spv_assembly -> 32MB-stack wrapper");
        }
        return (void *)qz_hook_shaderc_compile_into_spv_assembly;
    }
    if (strcmp(name, "shaderc_compile_into_preprocessed_text") == 0) {
        if (!gQzRealShadercPre) {
            gQzRealShadercPre = (qz_fn_shaderc_compile)real;
            QLOG(@"[QuartzStackHook] dlsym intercepted: shaderc_compile_into_preprocessed_text -> 32MB-stack wrapper");
        }
        return (void *)qz_hook_shaderc_compile_into_preprocessed_text;
    }
    if (strcmp(name, "spvc_context_parse_spirv") == 0) {
        if (!gQzRealSpvcParse) {
            gQzRealSpvcParse = (qz_fn_spvc_context_parse_spirv)real;
            QLOG(@"[QuartzStackHook] dlsym intercepted: spvc_context_parse_spirv -> 32MB-stack wrapper");
        }
        return (void *)qz_hook_spvc_context_parse_spirv;
    }
    if (strcmp(name, "spvc_compiler_compile") == 0) {
        if (!gQzRealSpvcCompile) {
            gQzRealSpvcCompile = (qz_fn_spvc_compiler_compile)real;
            QLOG(@"[QuartzStackHook] dlsym intercepted: spvc_compiler_compile -> 32MB-stack wrapper");
        }
        return (void *)qz_hook_spvc_compiler_compile;
    }
    return real;
}

static void *quartz_hooked_dlsym(void *handle, const char *name) {
    void *real = gQzOrigDlsym(handle, name);
    if (!real || !name) return real;
    if (strncmp(name, "SDL_", 4) == 0) {
        return quartz_sdl3_wrap_symbol(name, real);
    }
    if (strncmp(name, "shaderc_", 8) == 0 || strncmp(name, "spvc_", 5) == 0) {
        return quartz_shader_wrap_symbol(name, real);
    }
    return real;
}

static BOOL quartz_patch_pointer_slot(void **slot, void *replacement) {
    if (!slot || *slot == replacement) return NO;
    vm_address_t page = (vm_address_t)((uintptr_t)slot & ~(vm_page_size - 1));
    kern_return_t kr = vm_protect(mach_task_self(), page, vm_page_size, FALSE,
                                  VM_PROT_READ | VM_PROT_WRITE);
    if (kr != KERN_SUCCESS) {
        kr = vm_protect(mach_task_self(), page, vm_page_size, FALSE,
                        VM_PROT_READ | VM_PROT_WRITE | VM_PROT_COPY);
    }
    if (kr == KERN_SUCCESS) {
        *slot = replacement;
        return YES;
    }
    return NO;
}

// iOS 26/27 TXM（含 LiveContainer）：从 Documents/ 经 DyldLVBypass 加载的 liblwjgl.dylib
// 内置 libffi 通过 vm_remap 克隆 ffi_closure_trampoline_table_page 到新 RX 页（如 0x124034000），
// 但新页未经 TXM prepare_memory_region 授权，一旦执行任何 LWJGL 回调（如 shaderc include
// resolver、SDL 事件/日志回调）立即触发 SIGBUS (BUS_ADRALN)。拦截 _vm_remap/_mach_vm_remap，
// 对所有带 VM_PROT_EXECUTE 的新映射页自动调用 quartz_dyld_prepare_rx_region_if_txm 完成 TXM 授权。
typedef kern_return_t (*qz_fn_vm_remap)(
    vm_map_t target_task,
    vm_address_t *target_address,
    vm_size_t size,
    vm_address_t mask,
    int flags,
    vm_map_t src_task,
    vm_address_t src_address,
    boolean_t copy,
    vm_prot_t *cur_protection,
    vm_prot_t *max_protection,
    vm_inherit_t inheritance);

typedef kern_return_t (*qz_fn_mach_vm_remap)(
    vm_map_t target_task,
    mach_vm_address_t *target_address,
    mach_vm_size_t size,
    mach_vm_offset_t mask,
    int flags,
    vm_map_t src_task,
    mach_vm_address_t src_address,
    boolean_t copy,
    vm_prot_t *cur_protection,
    vm_prot_t *max_protection,
    vm_inherit_t inheritance);

static qz_fn_vm_remap gQzOrigVmRemap = vm_remap;
static qz_fn_mach_vm_remap gQzOrigMachVmRemap = NULL;
static volatile int32_t gQzVmRemapTxmLogCount = 0;

static qz_fn_mach_vm_remap quartz_resolve_orig_mach_vm_remap(void) {
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        gQzOrigMachVmRemap = (qz_fn_mach_vm_remap)gQzOrigDlsym(RTLD_DEFAULT, "mach_vm_remap");
    });
    return gQzOrigMachVmRemap;
}

static kern_return_t quartz_hooked_vm_remap(
    vm_map_t target_task,
    vm_address_t *target_address,
    vm_size_t size,
    vm_address_t mask,
    int flags,
    vm_map_t src_task,
    vm_address_t src_address,
    boolean_t copy,
    vm_prot_t *cur_protection,
    vm_prot_t *max_protection,
    vm_inherit_t inheritance) {
    kern_return_t kr = gQzOrigVmRemap(
        target_task, target_address, size, mask, flags,
        src_task, src_address, copy, cur_protection, max_protection, inheritance);
    if (kr == KERN_SUCCESS && target_address && *target_address != 0 && size > 0 &&
        cur_protection && ((*cur_protection) & VM_PROT_EXECUTE) != 0) {
        if (quartz_dyld_prepare_rx_region_if_txm((void *)(uintptr_t)(*target_address), (size_t)size)) {
            int32_t n = __sync_add_and_fetch(&gQzVmRemapTxmLogCount, 1);
            if (n <= 12) {
                QLOG(@"[QuartzTxmHook] prepared vm_remap RX page %p (size=%zu, src=%p)",
                     (void *)(uintptr_t)(*target_address), (size_t)size, (void *)(uintptr_t)src_address);
            }
        }
    }
    return kr;
}

static kern_return_t quartz_hooked_mach_vm_remap(
    vm_map_t target_task,
    mach_vm_address_t *target_address,
    mach_vm_size_t size,
    mach_vm_offset_t mask,
    int flags,
    vm_map_t src_task,
    mach_vm_address_t src_address,
    boolean_t copy,
    vm_prot_t *cur_protection,
    vm_prot_t *max_protection,
    vm_inherit_t inheritance) {
    qz_fn_mach_vm_remap orig = quartz_resolve_orig_mach_vm_remap();
    if (!orig) return KERN_FAILURE;
    kern_return_t kr = orig(
        target_task, target_address, size, mask, flags,
        src_task, src_address, copy, cur_protection, max_protection, inheritance);
    if (kr == KERN_SUCCESS && target_address && *target_address != 0 && size > 0 &&
        cur_protection && ((*cur_protection) & VM_PROT_EXECUTE) != 0) {
        if (quartz_dyld_prepare_rx_region_if_txm((void *)(uintptr_t)(*target_address), (size_t)size)) {
            int32_t n = __sync_add_and_fetch(&gQzVmRemapTxmLogCount, 1);
            if (n <= 12) {
                QLOG(@"[QuartzTxmHook] prepared mach_vm_remap RX page %p (size=%zu, src=%p)",
                     (void *)(uintptr_t)(*target_address), (size_t)size, (void *)(uintptr_t)src_address);
            }
        }
    }
    return kr;
}

static uint32_t quartz_rebind_dlsym_direct_section(const struct section_64 *section,
                                                   intptr_t slide) {
    void **bindings = (void **)((uintptr_t)slide + section->addr);
    uint64_t count = section->size / sizeof(void *);
    void *targetDlsym = (void *)gQzOrigDlsym;
    void *targetVmRemap = (void *)gQzOrigVmRemap;
    void *targetMachVmRemap = (void *)quartz_resolve_orig_mach_vm_remap();
    uint32_t patched = 0;
    for (uint64_t i = 0; i < count; i++) {
        void *cur = bindings[i];
        if (cur == targetDlsym) {
            if (quartz_patch_pointer_slot(&bindings[i], (void *)quartz_hooked_dlsym)) {
                patched++;
            }
        } else if (cur == targetVmRemap) {
            if (quartz_patch_pointer_slot(&bindings[i], (void *)quartz_hooked_vm_remap)) {
                patched++;
            }
        } else if (targetMachVmRemap && cur == targetMachVmRemap) {
            if (quartz_patch_pointer_slot(&bindings[i], (void *)quartz_hooked_mach_vm_remap)) {
                patched++;
            }
        }
    }
    return patched;
}

static uint32_t quartz_rebind_dlsym_section(const struct section_64 *section,
                                            intptr_t slide,
                                            const struct nlist_64 *symtab,
                                            const char *strtab,
                                            const uint32_t *indirect_symtab) {
    uint32_t *indirect_symbol_indices = (uint32_t *)(indirect_symtab + section->reserved1);
    void **indirect_symbol_bindings = (void **)((uintptr_t)slide + section->addr);
    uint64_t count = section->size / sizeof(void *);
    uint32_t patched = 0;
    for (uint64_t i = 0; i < count; i++) {
        uint32_t symtab_index = indirect_symbol_indices[i];
        if (symtab_index == INDIRECT_SYMBOL_ABS ||
            symtab_index == INDIRECT_SYMBOL_LOCAL ||
            symtab_index == (INDIRECT_SYMBOL_LOCAL | INDIRECT_SYMBOL_ABS)) {
            continue;
        }
        uint32_t strtab_offset = symtab[symtab_index].n_un.n_strx;
        const char *symbol_name = strtab + strtab_offset;
        if (symbol_name[0] == '_') {
            if (strcmp(symbol_name + 1, "dlsym") == 0) {
                if (quartz_patch_pointer_slot(&indirect_symbol_bindings[i], (void *)quartz_hooked_dlsym)) {
                    patched++;
                }
            } else if (strcmp(symbol_name + 1, "vm_remap") == 0) {
                if (quartz_patch_pointer_slot(&indirect_symbol_bindings[i], (void *)quartz_hooked_vm_remap)) {
                    patched++;
                }
            } else if (strcmp(symbol_name + 1, "mach_vm_remap") == 0) {
                if (quartz_patch_pointer_slot(&indirect_symbol_bindings[i], (void *)quartz_hooked_mach_vm_remap)) {
                    patched++;
                }
            }
        }
    }
    return patched;
}

static void quartz_dyld_image_added_cb(const struct mach_header *header, intptr_t slide) {
    if (!header || header->magic != MH_MAGIC_64) return;
    Dl_info selfInfo;
    if (dladdr((const void *)&quartz_hooked_dlsym, &selfInfo) != 0 && selfInfo.dli_fbase == (const void *)header) {
        return;
    }
    Dl_info info;
    if (dladdr(header, &info) == 0 || !info.dli_fname) return;
    // 跳过系统库与 dyld shared cache，仅重绑定 JRE / LWJGL / SDL / shaderc / spvc 动态库
    if (strncmp(info.dli_fname, "/System/", 8) == 0 ||
        strncmp(info.dli_fname, "/usr/lib/", 9) == 0) {
        return;
    }
    const struct segment_command_64 *linkedit_seg = NULL;
    const struct symtab_command *symtab_cmd = NULL;
    const struct dysymtab_command *dysymtab_cmd = NULL;

    uintptr_t cur = (uintptr_t)header + sizeof(struct mach_header_64);
    for (uint32_t i = 0; i < header->ncmds; i++) {
        const struct load_command *cmd = (const struct load_command *)cur;
        if (cmd->cmd == LC_SEGMENT_64) {
            const struct segment_command_64 *seg = (const struct segment_command_64 *)cur;
            if (strcmp(seg->segname, SEG_LINKEDIT) == 0) {
                linkedit_seg = seg;
            }
        } else if (cmd->cmd == LC_SYMTAB) {
            symtab_cmd = (const struct symtab_command *)cur;
        } else if (cmd->cmd == LC_DYSYMTAB) {
            dysymtab_cmd = (const struct dysymtab_command *)cur;
        }
        cur += cmd->cmdsize;
    }

    BOOL hasIndirect = (linkedit_seg && symtab_cmd && dysymtab_cmd && dysymtab_cmd->nindirectsyms > 0);
    const struct nlist_64 *symtab = NULL;
    const char *strtab = NULL;
    const uint32_t *indirect_symtab = NULL;
    if (hasIndirect) {
        uintptr_t linkedit_base = (uintptr_t)slide + linkedit_seg->vmaddr - linkedit_seg->fileoff;
        symtab = (const struct nlist_64 *)(linkedit_base + symtab_cmd->symoff);
        strtab = (const char *)(linkedit_base + symtab_cmd->stroff);
        indirect_symtab = (const uint32_t *)(linkedit_base + dysymtab_cmd->indirectsymoff);
    }

    uint32_t totalPatched = 0;
    cur = (uintptr_t)header + sizeof(struct mach_header_64);
    for (uint32_t i = 0; i < header->ncmds; i++) {
        const struct load_command *cmd = (const struct load_command *)cur;
        if (cmd->cmd == LC_SEGMENT_64) {
            const struct segment_command_64 *seg = (const struct segment_command_64 *)cur;
            if (strcmp(seg->segname, SEG_DATA) == 0 ||
                strcmp(seg->segname, "__DATA_CONST") == 0) {
                const struct section_64 *sections =
                    (const struct section_64 *)(cur + sizeof(struct segment_command_64));
                for (uint32_t j = 0; j < seg->nsects; j++) {
                    uint32_t stype = sections[j].flags & SECTION_TYPE;
                    if (stype == S_LAZY_SYMBOL_POINTERS || stype == S_NON_LAZY_SYMBOL_POINTERS) {
                        // 1) 直接匹配已由 LC_DYLD_CHAINED_FIXUPS 解析的 __got 指针（现代 arm64 dylib nindirectsyms==0）
                        totalPatched += quartz_rebind_dlsym_direct_section(&sections[j], slide);
                        // 2) 兼容传统 indirect symbol table（未解析的 lazy stub）
                        if (hasIndirect) {
                            totalPatched += quartz_rebind_dlsym_section(
                                &sections[j], slide, symtab, strtab, indirect_symtab);
                        }
                    }
                }
            }
        }
        cur += cmd->cmdsize;
    }
    if (totalPatched > 0) {
        const char *slash = strrchr(info.dli_fname, '/');
        const char *base = slash ? (slash + 1) : info.dli_fname;
        QLOG(@"[QuartzSdlHook] rebound _dlsym/_vm_remap in %s (%u slot(s))", base, totalPatched);
    }
}

// 阻止 SDL_uikitview* / SDL_uikitwindow 层级内的隐藏 UITextField 抢占 iPadOS 27 异步键盘会话（Prisma Task254）
static BOOL (*gQzOrigTextFieldBecomeFirstResponder)(id, SEL) = NULL;
static uint32_t gQzBlockedSdlTextFieldCount = 0;

static BOOL quartz_swizzled_textField_becomeFirstResponder(id self, SEL _cmd) {
    if ([self isKindOfClass:[UIView class]]) {
        UIView *v = ((UIView *)self).superview;
        while (v) {
            const char *clsName = object_getClassName(v);
            if (clsName && strncmp(clsName, "SDL_uikit", 9) == 0) {
                gQzBlockedSdlTextFieldCount++;
                if (gQzBlockedSdlTextFieldCount <= 5) {
                    QLOG(@"[QuartzSdlHook] blocked SDL-internal UITextField.becomeFirstResponder #%u (parent=%s)",
                         gQzBlockedSdlTextFieldCount, clsName);
                }
                return NO;
            }
            v = v.superview;
        }
    }
    return gQzOrigTextFieldBecomeFirstResponder ? gQzOrigTextFieldBecomeFirstResponder(self, _cmd) : NO;
}

static void quartz_install_sdl_textfield_guard(void) {
    Method m = class_getInstanceMethod([UITextField class], @selector(becomeFirstResponder));
    if (!m) return;
    IMP orig = method_setImplementation(m, (IMP)quartz_swizzled_textField_becomeFirstResponder);
    gQzOrigTextFieldBecomeFirstResponder = (BOOL (*)(id, SEL))orig;
    QLOG(@"[QuartzSdlHook] UITextField.becomeFirstResponder guard installed for SDL_uikit* hierarchy");
}

// 让 SDL3 (MC 26.3 / 26.4+ MoltenVK) 的 SDL_uikitmetalview 使用 QuartzMetalFXLayer，
// 使 MetalFX 超分与帧生成覆盖所有渲染器（GL4ES/ANGLE + Sunrise wgpu + SDL3/MoltenVK）。
// 当超分关闭时 QuartzMetalFXLayer 自动直通原生 CAMetalLayer，零开销。
static Class quartz_swizzled_sdl_metal_layerClass(id self, SEL _cmd) {
    (void)self;
    (void)_cmd;
    return [QuartzMetalFXLayer class];
}

void quartz_install_sdl_metalfx_layer_hook(void) {
    static BOOL sInstalled = NO;
    if (sInstalled) return;
    Class sdlMetalCls = NSClassFromString(@"SDL_uikitmetalview");
    if (!sdlMetalCls) return;
    Class metaCls = object_getClass(sdlMetalCls);
    Method m = class_getClassMethod(sdlMetalCls, @selector(layerClass));
    if (m) {
        method_setImplementation(m, (IMP)quartz_swizzled_sdl_metal_layerClass);
        sInstalled = YES;
        QLOG(@"[QuartzMetalFX] swizzled +[SDL_uikitmetalview layerClass] -> QuartzMetalFXLayer");
    } else if (metaCls) {
        class_addMethod(metaCls, @selector(layerClass), (IMP)quartz_swizzled_sdl_metal_layerClass, "#@:");
        sInstalled = YES;
        QLOG(@"[QuartzMetalFX] added +[SDL_uikitmetalview layerClass] -> QuartzMetalFXLayer");
    }
}

void quartz_install_sdl3_dlsym_hooks(void) {
    static dispatch_once_t sHookOnce;
    dispatch_once(&sHookOnce, ^{
        quartz_install_sdl_textfield_guard();
        _dyld_register_func_for_add_image(quartz_dyld_image_added_cb);
        QLOG(@"[QuartzSdlHook] installed Mach-O dlsym hooks for SDL3 + shaderc/spvc 32MB-stack");
    });
}

static uint32_t quartz_sdl3_primary_window_id(void) {
    void *win = quartz_sdl3_primary_window();
    return (win && gQzSdlGetWindowID) ? gQzSdlGetWindowID(win) : 0;
}

static void quartz_sdl3_point_to_sdl_coords(CGPoint pt, CGSize viewBounds, float *outX, float *outY, float *outScaleX, float *outScaleY) {
    CGFloat bw = MAX(1.0, viewBounds.width);
    CGFloat bh = MAX(1.0, viewBounds.height);
    float sx = 1.0f;
    float sy = 1.0f;
    void *win = quartz_sdl3_primary_window();
    if (win && gQzSdlGetWindowSize) {
        if (!gQzSdlSyncedAfterTouch) {
            quartz_sdl3_sync_window_size(YES);
            gQzSdlSyncedAfterTouch = YES;
        } else {
            quartz_sdl3_sync_window_size(NO);
        }
        int ww = 0, wh = 0;
        if (gQzSdlGetWindowSize(win, &ww, &wh) && ww > 0 && wh > 0) {
            quartz_sdl3_scale_dim(&ww, &wh, NO);
            sx = (float)((double)ww / (double)bw);
            sy = (float)((double)wh / (double)bh);
        }
    }
    if (outX) *outX = (float)(pt.x * sx);
    if (outY) *outY = (float)(pt.y * sy);
    if (outScaleX) *outScaleX = sx;
    if (outScaleY) *outScaleY = sy;
}

static CGSize quartz_active_overlay_bounds_size(void) {
    UIWindow *sdlWin = quartz_find_sdl_window();
    if (sdlWin) return sdlWin.bounds.size;
    if (gQuartzSurfaceView) return gQuartzSurfaceView.bounds.size;
    return [UIScreen mainScreen].bounds.size;
}

static BOOL quartz_sdl3_push_event(QzSdlEvent *ev) {
    if (!quartz_sdl3_ensure_symbols() || !gQzSdlPushEvent) return NO;
    if (ev->key.timestamp == 0 && gQzSdlGetTicksNS) {
        ev->key.timestamp = gQzSdlGetTicksNS();
    }
    return gQzSdlPushEvent(ev) ? YES : NO;
}

CFTimeInterval gQuartzLastNativeHoverTs = 0.0;
BOOL gQuartzPrimaryTouchIsIndirect = NO;

void quartz_ios_reset_native_pointer_hover(void) {
    gQuartzLastNativeHoverTs = 0.0;
}

BOOL quartz_ios_sdl3_is_active(void) {
    return (gQzSdlCapturedWindow != NULL) || (quartz_find_sdl_window() != nil);
}

BOOL quartz_ios_is_sdl3_expected(void) {
    if (gQzSdlCapturedWindow != NULL || gQzSdlSubSystemInited || quartz_find_sdl_window() != nil) return YES;
    const char *env = getenv("QUARTZ_USE_SDL3");
    return (env != NULL && strcmp(env, "1") == 0);
}

BOOL quartz_ios_is_native_pointer_hovering(void) {
    if (gQuartzGrabbed || gQuartzLastNativeHoverTs <= 0.0) return NO;
    return (CACurrentMediaTime() - gQuartzLastNativeHoverTs) < 0.15;
}

BOOL quartz_sdl3_is_relative_mouse_mode(void) {
    if (gQzSdlRelativeMouseMode) return YES;
    void *win = quartz_sdl3_primary_window();
    return (win && gQzSdlGetRelMode) ? (gQzSdlGetRelMode(win) ? YES : NO) : NO;
}

static uint32_t quartz_glfw_to_sdl_scancode(int glfw) {
    if (glfw >= 65 && glfw <= 90) return (uint32_t)(4 + (glfw - 65));      // A-Z
    if (glfw >= 49 && glfw <= 57) return (uint32_t)(30 + (glfw - 49));     // 1-9
    if (glfw == 48) return 39;                                             // 0
    if (glfw >= 290 && glfw <= 301) return (uint32_t)(58 + (glfw - 290));  // F1-F12
    switch (glfw) {
        case 257: return 40;  // Enter
        case 256: return 41;  // Escape
        case 259: return 42;  // Backspace
        case 258: return 43;  // Tab
        case 32:  return 44;  // Space
        case 45:  return 45;  // Minus
        case 61:  return 46;  // Equal
        case 91:  return 47;  // Left Bracket
        case 93:  return 48;  // Right Bracket
        case 92:  return 49;  // Backslash
        case 59:  return 51;  // Semicolon
        case 39:  return 52;  // Apostrophe
        case 96:  return 53;  // Grave
        case 44:  return 54;  // Comma
        case 46:  return 55;  // Period
        case 47:  return 56;  // Slash
        case 260: return 73;  // Insert
        case 268: return 74;  // Home
        case 266: return 75;  // PageUp
        case 261: return 76;  // Delete
        case 269: return 77;  // End
        case 267: return 78;  // PageDown
        case 280: return 57;  // CapsLock
        case 281: return 71;  // ScrollLock
        case 282: return 83;  // NumLock
        case 283: return 70;  // PrintScreen
        case 284: return 72;  // Pause
        case 320: return 98;  // KP 0
        case 321: return 89;  // KP 1
        case 322: return 90;  // KP 2
        case 323: return 91;  // KP 3
        case 324: return 92;  // KP 4
        case 325: return 93;  // KP 5
        case 326: return 94;  // KP 6
        case 327: return 95;  // KP 7
        case 328: return 96;  // KP 8
        case 329: return 97;  // KP 9
        case 330: return 99;  // KP Decimal
        case 331: return 84;  // KP Divide
        case 332: return 85;  // KP Multiply
        case 333: return 86;  // KP Subtract
        case 334: return 87;  // KP Add
        case 335: return 88;  // KP Enter
        case 336: return 103; // KP Equal
        case 262: return 79;  // Right
        case 263: return 80;  // Left
        case 264: return 81;  // Down
        case 265: return 82;  // Up
        case 341: return 224; // LControl
        case 340: return 225; // LShift
        case 342: return 226; // LAlt
        case 343: return 227; // LSuper
        case 345: return 228; // RControl
        case 344: return 229; // RShift
        case 346: return 230; // RAlt
        case 347: return 231; // RSuper
        default:  return 0;
    }
}

static uint32_t quartz_sdl3_keycode_from_scancode(uint32_t sc) {
    if (sc >= 4 && sc <= 29)  return (uint32_t)('a' + (sc - 4));
    if (sc >= 30 && sc <= 38) return (uint32_t)('1' + (sc - 30));
    if (sc == 39)             return (uint32_t)'0';
    switch (sc) {
        case 40: return 0x0D; // Return
        case 41: return 0x1B; // Escape
        case 42: return 0x08; // Backspace
        case 43: return 0x09; // Tab
        case 44: return 0x20; // Space
        case 45: return 0x2D; // '-'
        case 46: return 0x3D; // '='
        case 47: return 0x5B; // '['
        case 48: return 0x5D; // ']'
        case 49: return 0x5C; // '\\'
        case 51: return 0x3B; // ';'
        case 52: return 0x27; // '\''
        case 53: return 0x60; // '`'
        case 54: return 0x2C; // ','
        case 55: return 0x2E; // '.'
        case 56: return 0x2F; // '/'
        default: return sc | 0x40000000u;
    }
}

#define QZ_SDL_KMOD_LSHIFT 0x0001u
#define QZ_SDL_KMOD_RSHIFT 0x0002u
#define QZ_SDL_KMOD_LCTRL  0x0040u
#define QZ_SDL_KMOD_RCTRL  0x0080u
#define QZ_SDL_KMOD_LALT   0x0100u
#define QZ_SDL_KMOD_RALT   0x0200u
#define QZ_SDL_KMOD_LGUI   0x0400u
#define QZ_SDL_KMOD_RGUI   0x0800u
#define QZ_SDL_KMOD_MANAGED (0x0003u | 0x00C0u | 0x0300u | 0x0C00u)

static void quartz_sdl3_sync_kb_state(uint32_t sc, bool down) {
    if (gQzSdlKbState == NULL && gQzSdlGetKbState != NULL) {
        int n = 0;
        gQzSdlKbState = (bool *)gQzSdlGetKbState(&n);
        gQzSdlKbNumKeys = n;
    }
    if (gQzSdlKbState != NULL && sc > 0 && (int)sc < gQzSdlKbNumKeys) {
        gQzSdlKbState[sc] = down;
    }
    uint16_t bit = 0;
    switch (sc) {
        case 225: bit = QZ_SDL_KMOD_LSHIFT; break;
        case 229: bit = QZ_SDL_KMOD_RSHIFT; break;
        case 224: bit = QZ_SDL_KMOD_LCTRL;  break;
        case 228: bit = QZ_SDL_KMOD_RCTRL;  break;
        case 226: bit = QZ_SDL_KMOD_LALT;   break;
        case 230: bit = QZ_SDL_KMOD_RALT;   break;
        case 227: bit = QZ_SDL_KMOD_LGUI;   break;
        case 231: bit = QZ_SDL_KMOD_RGUI;   break;
        default: break;
    }
    if (bit) {
        if (down) gQzSdlVirtualMods |= bit;
        else gQzSdlVirtualMods &= (uint16_t)~bit;
        if (gQzSdlGetModState && gQzSdlSetModState) {
            uint16_t real = gQzSdlGetModState();
            uint16_t merged = (uint16_t)((real & ~QZ_SDL_KMOD_MANAGED) | gQzSdlVirtualMods);
            gQzSdlSetModState(merged);
        }
    }
}

void quartz_ios_sdl3_send_key(int glfwKey, int action) {
    if (!quartz_sdl3_ensure_symbols()) return;
    uint32_t sc = quartz_glfw_to_sdl_scancode(glfwKey);
    if (sc == 0) return;
    bool down = (action != 0);
    quartz_sdl3_sync_kb_state(sc, down);
    QzSdlEvent ev;
    memset(&ev, 0, sizeof(ev));
    ev.key.type = down ? 0x300u : 0x301u;
    ev.key.windowID = quartz_sdl3_primary_window_id();
    ev.key.scancode = sc;
    ev.key.key = quartz_sdl3_keycode_from_scancode(sc);
    ev.key.mod = gQzSdlGetModState ? gQzSdlGetModState() : gQzSdlVirtualMods;
    ev.key.down = down;
    ev.key.repeat = (action == 2);
    quartz_sdl3_push_event(&ev);
}

void quartz_sdl3_push_mouse_motion_pt(CGPoint pt, CGFloat relPtX, CGFloat relPtY) {
    if (!quartz_sdl3_ensure_symbols()) return;
    float sx = 1.0f, sy = 1.0f, x = 0.0f, y = 0.0f;
    quartz_sdl3_point_to_sdl_coords(pt, quartz_active_overlay_bounds_size(), &x, &y, &sx, &sy);
    QzSdlEvent ev;
    memset(&ev, 0, sizeof(ev));
    ev.motion.type = 0x400u; // SDL_EVENT_MOUSE_MOTION
    ev.motion.windowID = quartz_sdl3_primary_window_id();
    ev.motion.which = kQzSdlSynthMouseID;
    ev.motion.state = gQzSdlMouseButtonMask;
    ev.motion.x = x;
    ev.motion.y = y;
    ev.motion.xrel = (float)(relPtX * sx);
    ev.motion.yrel = (float)(relPtY * sy);
    quartz_sdl3_push_event(&ev);
}

void quartz_sdl3_push_mouse_motion(float dx, float dy) {
    if (!quartz_sdl3_ensure_symbols()) return;
    float x = 0.0f, y = 0.0f;
    quartz_sdl3_point_to_sdl_coords(gQuartzCursorPt, quartz_active_overlay_bounds_size(), &x, &y, NULL, NULL);
    QzSdlEvent ev;
    memset(&ev, 0, sizeof(ev));
    ev.motion.type = 0x400u; // SDL_EVENT_MOUSE_MOTION
    ev.motion.windowID = quartz_sdl3_primary_window_id();
    ev.motion.which = kQzSdlSynthMouseID;
    ev.motion.state = gQzSdlMouseButtonMask;
    ev.motion.x = x;
    ev.motion.y = y;
    ev.motion.xrel = dx;
    ev.motion.yrel = dy;
    quartz_sdl3_push_event(&ev);
}

void quartz_ios_sdl3_send_mouse_button(int glfwButton, int action) {
    if (!quartz_sdl3_ensure_symbols()) return;
    uint8_t sdlBtn = 1; // SDL_BUTTON_LEFT
    if (glfwButton == 1) sdlBtn = 3;      // SDL_BUTTON_RIGHT
    else if (glfwButton == 2) sdlBtn = 2; // SDL_BUTTON_MIDDLE
    bool down = (action != 0);
    uint32_t mask = 1u << (sdlBtn - 1);
    if (down) gQzSdlMouseButtonMask |= mask;
    else gQzSdlMouseButtonMask &= ~mask;

    float x = 0.0f, y = 0.0f;
    quartz_sdl3_point_to_sdl_coords(gQuartzCursorPt, quartz_active_overlay_bounds_size(), &x, &y, NULL, NULL);
    QzSdlEvent ev;
    memset(&ev, 0, sizeof(ev));
    ev.button.type = down ? 0x401u : 0x402u; // SDL_EVENT_MOUSE_BUTTON_DOWN / UP
    ev.button.windowID = quartz_sdl3_primary_window_id();
    ev.button.which = kQzSdlSynthMouseID;
    ev.button.button = sdlBtn;
    ev.button.down = down;
    ev.button.clicks = 1;
    ev.button.x = x;
    ev.button.y = y;
    quartz_sdl3_push_event(&ev);
}

void quartz_ios_sdl3_send_scroll(double dx, double dy) {
    if (!quartz_sdl3_ensure_symbols()) return;
    float mx = 0.0f, my = 0.0f;
    quartz_sdl3_point_to_sdl_coords(gQuartzCursorPt, quartz_active_overlay_bounds_size(), &mx, &my, NULL, NULL);
    QzSdlEvent ev;
    memset(&ev, 0, sizeof(ev));
    ev.wheel.type = 0x403u; // SDL_EVENT_MOUSE_WHEEL
    ev.wheel.windowID = quartz_sdl3_primary_window_id();
    ev.wheel.which = kQzSdlSynthMouseID;
    int32_t ix = (dx > 0.05) ? (int32_t)ceil(dx) : ((dx < -0.05) ? (int32_t)floor(dx) : 0);
    int32_t iy = (dy > 0.05) ? (int32_t)ceil(dy) : ((dy < -0.05) ? (int32_t)floor(dy) : 0);
    ev.wheel.x = (float)dx;
    ev.wheel.y = (float)dy;
    ev.wheel.direction = 0;
    ev.wheel.mouse_x = mx;
    ev.wheel.mouse_y = my;
    ev.wheel.integer_x = ix;
    ev.wheel.integer_y = iy;
    quartz_sdl3_push_event(&ev);
}

void quartz_ios_sdl3_send_text(const char *utf8) {
    if (!utf8 || utf8[0] == '\0' || !quartz_sdl3_ensure_symbols()) return;
    static char sRing[16][64];
    static int sSlot = 0;
    char *buf = sRing[sSlot & 15];
    sSlot++;
    strncpy(buf, utf8, 63);
    buf[63] = '\0';
    QzSdlEvent ev;
    memset(&ev, 0, sizeof(ev));
    ev.text.type = 0x303u; // SDL_EVENT_TEXT_INPUT
    ev.text.windowID = quartz_sdl3_primary_window_id();
    ev.text.text = buf;
    quartz_sdl3_push_event(&ev);
}


BOOL quartz_sdl3_push_quit_event(void) {
    if (!quartz_sdl3_ensure_symbols() || !gQzSdlPushEvent) {
        return NO;
    }
    QzSdlEvent quitEv;
    memset(&quitEv, 0, sizeof(quitEv));
    quitEv.type = 0x100; // SDL_EVENT_QUIT
    return gQzSdlPushEvent(&quitEv) ? YES : NO;
}
