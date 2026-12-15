#pragma once
#include <stdint.h>

// Borrowed synchronously by the Java render thread, never a GLFWwindow.
typedef struct QuartzFrame {
    void *ctx, *display, *surface;
    void *getString, *color, *clear, *draw;
    void *(*current)(void);
    void *(*currentSurface)(int);
    unsigned (*swap)(void *,void *);
    unsigned (*bind)(void *,void *,void *,void *);
    unsigned (*query)(void *,void *,int,int *);
    unsigned (*interval)(void *,int);
    void (*uniform)(int,float);
    void (*readPixels)(int,int,int,int,unsigned,unsigned,void *);
    unsigned (*error)(void);
    int w,h,loc,frames,verified,lastTouch,taps,received,peak,pending;
    int (*poll)(struct QuartzFrame *,const uint64_t **);
    int (*present)(struct QuartzFrame *);
} QuartzFrame;
typedef int (*QuartzGLCheck)(void *,QuartzFrame *);
