#pragma once
#include <stdint.h>

// One window per render session. Only the owning render thread mutates it.
typedef struct {
    int major,minor,profile,open,closing,x,y;
    int cursorMode;
    uintptr_t monitor;
    double virtualX,virtualY;
    uint32_t transitions,buttons,touchLeft;
} QuartzWindow;

// The UIKit view always occupies the current screen. No desktop mode switch.
static inline int quartzSelectMonitor(QuartzWindow *w,uintptr_t primary,uintptr_t monitor,int width,int height) {
    if(!w->open || (monitor && primary!=monitor) || width<1 || height<1) return 0;
    w->monitor=monitor;
    return 1;
}
static inline void quartzDefaultHints(QuartzWindow *w) {
    w->major=1; w->minor=w->profile=0;
}
static inline int quartzHint(QuartzWindow *w,int hint,int value) {
    switch(hint) {
        case 0x22001: return value==0x30001; // Desktop OpenGL only
        case 0x22006: return value==0 || value==1; // Core profile excludes legacy operations
        case 0x2200b: return value==0x36001 || value==0x36002; // native or EGL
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
    w->cursorMode=0x34001; w->virtualX=w->virtualY=0;
    w->open=1; w->closing=0; w->x=w->y=-1; w->transitions=w->buttons=w->touchLeft=0;
    return 1;
}
// UIKit publishes normalized coordinates; EGL may override the requested drawable size.
static inline uint64_t quartzFramebufferEvent(uint64_t event,int width,int height) {
    uint64_t x=(((event>>16)&65535)*width)>>16;
    uint64_t y=((event&65535)*height)>>16;
    return (event&UINT64_C(0xffffffff00000000))|(x<<16)|y;
}
static inline int quartzMode(QuartzWindow *w,int mode,int value) {
    if(mode!=0x33001 || value<0x34001 || value>0x34003) return 0;
    w->cursorMode=value;
    return 1;
}
typedef int (*QuartzEventSink)(void *,int,double,double);
// A menu touch and the dedicated attack key may overlap.
static inline int quartzButton(QuartzWindow *w,int index,int down,QuartzEventSink send,void *user) {
    unsigned before=w->buttons|w->touchLeft;
    if(index==-1) w->touchLeft=down && w->cursorMode!=0x34003;
    else if(index>=0 && index<3) {
        if(down) w->buttons|=1u<<index;
        else w->buttons&=~(1u<<index);
    } else return 0;
    unsigned after=w->buttons|w->touchLeft;
    return before==after || send(user,1,down,index<0?0:index);
}
static inline int quartzTrackpad(QuartzWindow *w,int x,int y,int tap,QuartzEventSink send,void *user) {
    if(w->cursorMode==0x34003) return 1;
    w->virtualX=w->x=x;
    w->virtualY=w->y=y;
    if(!send(user,0,x,y)) return 0;
    if(!tap || w->touchLeft || (w->buttons&1) || w->cursorMode==0x34003) return 1;
    return quartzButton(w,-1,1,send,user) && quartzButton(w,-1,0,send,user);
}
static inline int quartzDispatch(QuartzWindow *w,uint64_t event,QuartzEventSink send,void *user) {
    uint32_t n=event>>32;
    int x=(event>>16)&65535,y=event&65535;
    if(!n || n<w->transitions) return 1;
    int entering=!(w->transitions&1) && n>w->transitions;
    if(entering && !send(user,3,1,0)) return 0;
    if(entering || w->x!=x || w->y!=y) {
        if(w->cursorMode==0x34003) {
            // A new finger establishes an origin without moving the camera.
            if(!entering) { w->virtualX+=x-w->x; w->virtualY+=y-w->y; }
        } else { w->virtualX=x; w->virtualY=y; }
        w->x=x; w->y=y;
        if(!send(user,0,w->virtualX,w->virtualY)) return 0;
    }
    while(w->transitions<n) {
        ++w->transitions;
        if(!quartzButton(w,-1,w->transitions&1,send,user)) return 0;
        if(!(w->transitions&1)) {
            if(!send(user,3,0,0)) return 0;
            if(w->transitions<n && !send(user,3,1,0)) return 0;
        }
    }
    return 1;
}
