#pragma once
#include <SDL3/SDL.h>
#include <string.h>
// Render-thread adapter. SDL owns a real dummy-driver window and queue.
// UIKit owns the visible surface. EGL remains owned by QuartzRender.c.
#define SD_API(X) X(SetHintWithPriority) X(Init) X(GetError) X(CreateWindow) X(GetWindowID) \
 X(PollEvent) X(PushEvent) X(GetKeyFromScancode) X(GetCurrentVideoDriver) X(SetWindowSize)
#define QFIELD(n) __typeof__(&SDL_##n) n;
static struct { SD_API(QFIELD) } api;
#undef QFIELD
static SDL_Window *screen;
static SDL_WindowID sid;
static float px,py;
static Uint32 buttons;
static bool held[SDL_SCANCODE_COUNT];
static bool qsInit(SDL_InitFlags flags) {
    if(!api.SetHintWithPriority(SDL_HINT_VIDEO_DRIVER,"dummy",SDL_HINT_OVERRIDE)) return false;
    bool ok=api.Init(flags);
    const char *driver=api.GetCurrentVideoDriver();
    fprintf(stderr,"Q13K SDL_INIT flags=%x ok=%d driver=%s error=%s\n",flags,ok,driver?driver:"-",ok?"-":api.GetError());
    return ok;
}
static SDL_Window *qsWindow(const char *title,int w,int h,SDL_WindowFlags flags) {
    QuartzFrame *f=active;
    if(!f || !api.GetCurrentVideoDriver() || strcmp(api.GetCurrentVideoDriver(),"dummy")) return NULL;
    screen=api.CreateWindow(title,f->w,f->h,flags & ~(SDL_WINDOW_OPENGL|SDL_WINDOW_VULKAN|SDL_WINDOW_FULLSCREEN|SDL_WINDOW_HIDDEN));
    sid=screen?api.GetWindowID(screen):0;
    fprintf(stderr,"Q13K SDL_WINDOW requested=%dx%d drawable=%dx%d id=%u error=%s\n",w,h,f->w,f->h,sid,screen?"-":api.GetError());
    if(screen) {
        f->window.open=1; f->window.cursorMode=0x34001;
        f->window.x=f->window.y=-1;
        px=f->w/2; py=f->h/2;
    }
    return screen;
}
static bool qsAttribute(SDL_GLAttr attr,int *value) {
    if(!active || !value || active->current()!=active->ctx) return false;
    unsigned name;
    switch(attr) {
        case SDL_GL_CONTEXT_MAJOR_VERSION: name=0x821b; break;
        case SDL_GL_CONTEXT_MINOR_VERSION: name=0x821c; break;
        case SDL_GL_CONTEXT_PROFILE_MASK: name=0x9126; break;
        default: return false;
    }
    active->integer(name,value);
    fprintf(stderr,"Q13K SDL_GL attr=%d actual=%d\n",attr,*value);
    return true;
}
static bool qsLoad(const char *path) { return active && active->glLibrary; }
static void qsUnload(void) { /* Quartz owns the library for the process lifetime. */ }
static SDL_GLContext qsContext(SDL_Window *w) {
    if(!active || !w || w!=screen || active->current()!=active->ctx) return NULL;
    fprintf(stderr,"Q13K SDL_CONTEXT borrowed GL context\n");
    return active->ctx;
}
static bool qsCurrent(SDL_Window *w,SDL_GLContext c) {
    if(!active || (c && (w!=screen || c!=active->ctx))) return false;
    void *s=c?active->surface:NULL;
    return active->current()==c || active->bind(active->display,s,s,c);
}
static bool qsRelease(SDL_GLContext c) { return active && c==active->ctx; }
static SDL_FunctionPointer qsProc(const char *name) {
    if(!active || !name) return NULL;
    void *p=active->resolve(name,dlsym(active->glLibrary,name));
    if(!strcmp(name,"glGetError")) fprintf(stderr,"Q13K SDL_GL glGetError=%s\n",p?"resolved":"missing");
    return (SDL_FunctionPointer)p;
}
static bool qsSwap(SDL_Window *w) {
    if(!active || w!=screen) return false;
    bool ok=active->present(active);
    if(active->frames==1 || !ok) fprintf(stderr,"Q13K SDL_SWAP frame=%d ok=%d\n",active->frames,ok);
    return ok;
}
static bool qsInterval(int n) { return active && active->interval(active->display,n<1?1:n); }
static bool qsRelative(SDL_Window *w,bool on) {
    if(!active || w!=screen) return false;
    quartzMode(&active->window,0x33001,on?0x34003:0x34001);
    if(active->capture) active->capture(on);
    px=active->window.virtualX; py=active->window.virtualY;
    return true;
}
static Uint32 qsMouse(float *x,float *y) {
    if(x) *x=px;
    if(y) *y=py;
    return buttons;
}
static const bool *qsKeys(int *n) {
    if(n) *n=SDL_SCANCODE_COUNT;
    return held;
}
static int qsEvent(void *unused,int kind,double a,double b) {
    SDL_Event e={0};
    e.window.windowID=sid;
    switch(kind) {
    case 0:
        e.type=SDL_EVENT_MOUSE_MOTION; e.motion.state=buttons;
        e.motion.xrel=a-px; e.motion.yrel=b-py;
        e.motion.x=px=a; e.motion.y=py=b; break;
    case 1: {
        int button=b==1?SDL_BUTTON_RIGHT:b==2?SDL_BUTTON_MIDDLE:SDL_BUTTON_LEFT;
        e.type=a?SDL_EVENT_MOUSE_BUTTON_DOWN:SDL_EVENT_MOUSE_BUTTON_UP;
        e.button.button=button; e.button.down=a; e.button.clicks=1;
        e.button.x=px; e.button.y=py;
        if(a) buttons|=SDL_BUTTON_MASK(button); else buttons&=~SDL_BUTTON_MASK(button);
        break;
    }
    case 2: return api.SetWindowSize(screen,a,b);
    case QFocus: e.type=a?SDL_EVENT_WINDOW_FOCUS_GAINED:SDL_EVENT_WINDOW_FOCUS_LOST; break;
    case QIconify: e.type=a?SDL_EVENT_WINDOW_MINIMIZED:SDL_EVENT_WINDOW_RESTORED; break;
    case QScroll:
        e.type=SDL_EVENT_MOUSE_WHEEL; e.wheel.x=a; e.wheel.y=b;
        e.wheel.mouse_x=px; e.wheel.mouse_y=py; break;
    case QKey: {
        int h=a, action=(int)b&255, mods=(int)b>>8;
        if(h<0 || h>=SDL_SCANCODE_COUNT) return 1;
        e.type=action?SDL_EVENT_KEY_DOWN:SDL_EVENT_KEY_UP;
        e.key.down=held[h]=action!=0; e.key.repeat=action==2;
        e.key.scancode=h;
        e.key.mod=(mods&1?SDL_KMOD_LSHIFT:0)|(mods&2?SDL_KMOD_LCTRL:0)|(mods&4?SDL_KMOD_LALT:0)|(mods&8?SDL_KMOD_LGUI:0);
        e.key.key=api.GetKeyFromScancode(h,e.key.mod,true);
        break;
    }
    case QText: {
        // Keep the payload valid until SDL has consumed the full poll batch.
        static char texts[QEventCapacity][5];
        static unsigned slot;
        char *text=texts[slot++%QEventCapacity];
        memset(text,0,5);
        unsigned u=a;
        if(u>0x10ffff || (u>=0xd800 && u<=0xdfff)) return 1;
        int n=u<128?1:u<2048?2:u<65536?3:4;
        for(int i=n-1;i>0;i--) { text[i]=128|(u&63); u>>=6; }
        text[0]=u|(n==1?0:n==2?192:n==3?224:240);
        e.type=SDL_EVENT_TEXT_INPUT; e.text.text=text;
        return api.PushEvent(&e);
    }
    default: return 1;
    }
    return api.PushEvent(&e);
}
static bool qsPoll(SDL_Event *event) {
    static bool drained;
    if(active && screen && !drained) {
        drained=true;
        if(drainWindow(active,0,qsEvent,NULL)<0) fprintf(stderr,"Q13K SDL_INPUT drain failed\n");
    }
    bool ok=api.PollEvent(event);
    if(!ok) drained=false;
    return ok;
}
JNIEXPORT jlong JNICALL Java_quartz_ios_NativeWindow_resolveSDL(JNIEnv *env,jclass cls,jlong symbol,jlong original,jlong handle) {
    const char *name=(const char *)(uintptr_t)symbol;
    if(!name || !original) return original;
    if(!strcmp(name,"SDL_Init")) {
#define QLOAD(n) api.n=(void *)dlsym((void *)(uintptr_t)handle,"SDL_" #n); if(!api.n) { \
    (*env)->ThrowNew(env,(*env)->FindClass(env,"java/lang/UnsatisfiedLinkError"),"SDL_" #n); return 0; }
        SD_API(QLOAD)
#undef QLOAD
        return (jlong)(uintptr_t)qsInit;
    }
#define MAP(n,fn) if(!strcmp(name,"SDL_" #n)) { __typeof__(&SDL_##n) checked=fn; return (jlong)(uintptr_t)checked; }
    MAP(GL_GetAttribute,qsAttribute)
    MAP(CreateWindow,qsWindow) MAP(GL_LoadLibrary,qsLoad) MAP(GL_UnloadLibrary,qsUnload)
    MAP(GL_CreateContext,qsContext) MAP(GL_GetProcAddress,qsProc) MAP(GL_MakeCurrent,qsCurrent)
    MAP(GL_DestroyContext,qsRelease) MAP(GL_SwapWindow,qsSwap) MAP(GL_SetSwapInterval,qsInterval)
    MAP(PollEvent,qsPoll) MAP(SetWindowRelativeMouseMode,qsRelative)
    MAP(GetKeyboardState,qsKeys) MAP(GetMouseState,qsMouse) MAP(GetGlobalMouseState,qsMouse)
#undef MAP
    return original;
}
