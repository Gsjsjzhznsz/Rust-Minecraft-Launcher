#pragma once
#include <stdint.h>
#include "QuartzWindow.h"
#include "QuartzEvents.h"

// Borrowed synchronously by the Java render thread, never a GLFWwindow.
typedef struct QuartzFrame {
    QuartzWindow window;
    void (*title)(const uint16_t *,int);
    int (*paste)(const char *,char **);
    unsigned char keys[256];
    int (*drain)(QuartzEvent *,double);
    void (*integer)(unsigned,int *);
    void *ctx, *display, *surface;
    void *getString, *color, *clear, *draw;
    void *(*current)(void);
    void *(*currentSurface)(int);
    unsigned (*swap)(void *,void *);
    unsigned (*bind)(void *,void *,void *,void *);
    unsigned (*query)(void *,void *,int,int *);
    unsigned (*interval)(void *,int);
    void (*viewport)(int,int,int,int);
    void (*uniform)(int,float);
    void (*readPixels)(int,int,int,int,unsigned,unsigned,void *);
    unsigned (*error)(void);
    int refresh,w,h,loc,frames,verified,lastTouch,taps,received,peak,pending;
    int (*poll)(struct QuartzFrame *,const uint64_t **);
    int (*present)(struct QuartzFrame *);
} QuartzFrame;
typedef int (*QuartzGLCheck)(void *,QuartzFrame *);
void quartzRenderLog(const char *message);
int quartzRunAngle(void *layer,int desktop,int refresh,const char *glPath,const char *eglPath,QuartzGLCheck check,void *user);
