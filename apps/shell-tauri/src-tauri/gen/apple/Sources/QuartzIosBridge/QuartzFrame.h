#pragma once
#include <stdint.h>
#include "QuartzWindow.h"
#include "QuartzEvents.h"

// Borrowed synchronously by the Java render thread, never a GLFWwindow.
typedef struct QuartzFrame {
    QuartzWindow window;
    void *(*resolve)(const char *,void *);
    void (*capture)(int);
    void (*title)(const uint16_t *,int);
    int (*paste)(const char *,char **);
    unsigned char keys[256];
    int (*drain)(QuartzEvent *,double);
    void (*integer)(unsigned,int *);
    void *ctx, *display, *surface;
    void *getString;
    void *glLibrary;
    void (*deleteSync)(void *);
    void *(*current)(void);
    void *(*currentSurface)(int);
    int (*eglError)(void);
    unsigned (*swap)(void *,void *);
    unsigned (*bind)(void *,void *,void *,void *);
    unsigned (*query)(void *,void *,int,int *);
    unsigned (*interval)(void *,int);
    uint64_t startedNs;
    uint64_t sampleNs,previousNs,swapNs,slowestNs;
    unsigned sampleFrames,slowFrames;
    int refresh,w,h,frames,received,peak,pending;
    int (*poll)(struct QuartzFrame *,const uint64_t **);
    int (*present)(struct QuartzFrame *);
} QuartzFrame;
typedef int (*QuartzGLCheck)(void *,QuartzFrame *);
#include "QuartzLog.h"
enum { QuartzES3, QuartzCoreGL, QuartzMGGL };
int quartzRunAngle(void *layer,int mode,int refresh,const char *glPath,const char *eglPath,QuartzGLCheck check,void *user);
int quartzRunOSMesa(const char *,void *,int,int,int,const char *,int (*)(void *,const void *,int,int,int),QuartzGLCheck,void *);
