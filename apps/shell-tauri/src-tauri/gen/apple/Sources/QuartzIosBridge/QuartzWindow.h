#pragma once
#include <stdint.h>

// One window per render session. Only the owning render thread mutates it.
typedef struct {
    int major,minor,profile,open,closing,x,y;
    uint32_t transitions;
} QuartzWindow;

static inline void quartzDefaultHints(QuartzWindow *w) {
    w->major=1; w->minor=w->profile=0;
}
static inline int quartzHint(QuartzWindow *w,int hint,int value) {
    switch(hint) {
        case 0x22002: w->major=value; break;
        case 0x22003: w->minor=value; break;
        case 0x22008: w->profile=value; break;
        default: return 0;
    }
    return 1;
}
static inline int quartzOpen(QuartzWindow *w,int width,int height,int major,int minor,int mask) {
    if(w->open || width<=0 || height<=0 || w->major<1 || w->minor<0 ||
       major<w->major || (major==w->major && minor<w->minor) ||
       (w->profile && (w->profile!=0x32001 || !(mask&1)))) return 0;
    w->open=1; w->closing=0; w->x=w->y=-1; w->transitions=0;
    return 1;
}
// UIKit publishes normalized coordinates; EGL may override the requested drawable size.
static inline uint64_t quartzFramebufferEvent(uint64_t event,int width,int height) {
    uint64_t x=(((event>>16)&65535)*width)>>16;
    uint64_t y=((event&65535)*height)>>16;
    return (event&UINT64_C(0xffffffff00000000))|(x<<16)|y;
}
typedef int (*QuartzEventSink)(void *,int,int,int);
static inline int quartzDispatch(QuartzWindow *w,uint64_t event,QuartzEventSink send,void *user) {
    uint32_t n=event>>32;
    int x=(event>>16)&65535,y=event&65535;
    if(n && (w->x!=x || w->y!=y)) {
        w->x=x; w->y=y;
        if(!send(user,0,x,y)) return 0;
    }
    while(w->transitions<n) {
        ++w->transitions;
        if(!send(user,1,w->transitions&1,0)) return 0;
    }
    return 1;
}
