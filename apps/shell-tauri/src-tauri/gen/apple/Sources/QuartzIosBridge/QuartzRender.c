#include "QuartzFrame.h"
#include "QuartzDisplay.h"
#include <time.h>
#ifdef __APPLE__
extern void quartzCapture(int);
extern void quartzWindowTitle(const uint16_t *,int);
extern int quartzPaste(const char *,char **);
#endif
#include <stddef.h>
#include <stdio.h>
#include <unistd.h>
#include <dlfcn.h>

#define LOG(...) do { char message[1024]; snprintf(message,sizeof message,__VA_ARGS__); quartzRenderLog(message); } while(0)
#define LOAD(lib, ret, fn, ...) ret (*fn)(__VA_ARGS__) = (void *)dlsym(lib,#fn); \
    if (!fn) { LOG("ANGLE missing %s",#fn); return -1; }
#define E(...) LOAD(e,__VA_ARGS__)
#define G(...) LOAD(g,__VA_ARGS__)
#define CHECK(call) if (!(call)) { LOG("EGL fail %s error=%x",#call,eglGetError()); goto done; }
#include "QuartzGLCompat.h"
#include "QuartzGLTiming.h"

extern int quartz_input_snapshot(const uint64_t **events);
extern void pojavRewindEvents(void);

#include "QuartzPacing.h"
#include "QuartzUploads.h"

// One JVM per process. Set before ANGLE caches its feature overrides.
// Keep user-provided overrides intact.
void quartzConfigureUploads(const char *version) {
    if(!quartzStageTarget(version)) return;
    const char *key="ANGLE_FEATURE_OVERRIDES_ENABLED";
    if(getenv(key) || getenv("ANGLE_FEATURE_OVERRIDES_DISABLED")) {
        LOG("Q12K UPLOAD policy=external");
        return;
    }
    int rc=setenv(key,QUARTZ_STAGE_FEATURE,0);
    LOG("Q12K UPLOAD policy=stage requested=%d",rc==0);
}
#include <stdatomic.h>
#include <pthread.h>

// Single JVM surface. Never wait on UIKit while holding this lock.
static pthread_mutex_t parkLock=PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t parkChanged=PTHREAD_COND_INITIALIZER;
static atomic_int parked,submitted,swapping;

void quartzSetInactive(int inactive) {
    pthread_mutex_lock(&parkLock);
    int previous=atomic_exchange(&parked,inactive);
    if(!inactive) pthread_cond_broadcast(&parkChanged);
    pthread_mutex_unlock(&parkLock);
    if(previous!=inactive) LOG("Q12K LIFECYCLE parked=%d",inactive);
}

static void awaitForeground(QuartzFrame *f) {
    if(!atomic_load(&parked)) return;
    pthread_mutex_lock(&parkLock);
    while(atomic_load(&parked)) pthread_cond_wait(&parkChanged,&parkLock);
    pthread_mutex_unlock(&parkLock);
    memset(&qTiming,0,sizeof qTiming);
    f->previousNs=f->sampleNs=f->swapNs=f->slowestNs=0;
    f->sampleFrames=f->slowFrames=0;
}

// Called on one serial queue every two seconds, independent of HotSpot.
void quartzWatchFrame(int mainResponsive) {
    static int previous,streak,uiStreak,ticks;
    int frames=atomic_load(&submitted), asleep=atomic_load(&parked);
    int old=streak,oldUI=uiStreak;
    streak=!asleep && frames>0 && previous==frames ? streak+1 : 0;
    uiStreak=!asleep && !mainResponsive ? uiStreak+1 : 0;
    previous=frames;
    if(++ticks%2==0 || streak==1 || uiStreak==1 || (old>=2 && !streak) || (oldUI>=2 && !uiStreak))
        LOG("Q12K WATCH frames=%d parked=%d in_swap=%d render_misses=%d main_misses=%d stage=%s",
            frames,asleep,atomic_load(&swapping),streak,uiStreak,qStageNames[atomic_load(&qCurrentStage)]);
}

static int boundFrame(QuartzFrame *f) {
    return f->current()==f->ctx && f->currentSurface(0x3059)==f->surface; // EGL_DRAW
}

static int pollFrame(QuartzFrame *f,const uint64_t **events) {
    awaitForeground(f);
    if(!boundFrame(f)) return -1;
    // Dispatch is synchronous. A second poll must not replay the previous batch.
    if(f->pending) pojavRewindEvents();
    int w=0,h=0;
    if(!f->query(f->display,f->surface,0x3057,&w) ||
       !f->query(f->display,f->surface,0x3056,&h) || w<2 || h<2) return -1;
    f->w=w; f->h=h;
    int count=quartz_input_snapshot(events);
    f->received+=count;
    if(count>f->peak) f->peak=count;
    f->pending=1;
    return count;
}

static uint64_t quartzNowNs(void) {
    struct timespec t={0};
    clock_gettime(CLOCK_MONOTONIC,&t);
    return (uint64_t)t.tv_sec*1000000000ULL+t.tv_nsec;
}

static int presentFrame(QuartzFrame *f) {
    awaitForeground(f);
    if(!boundFrame(f)) {
        LOG("Q12K GAME_SWAP unbound after=%d",f->frames);
        return 0;
    }
    uint64_t before=quartzNowNs();
    atomic_store(&swapping,1);
    unsigned ok=f->swap(f->display,f->surface);
    atomic_store(&swapping,0);
    if(!ok) {
        LOG("Q12K GAME_SWAP failed after=%d egl=0x%x",f->frames,f->eglError());
        return 0;
    }
    uint64_t now=quartzNowNs();
    if(f->previousNs) {
        uint64_t span=now-f->previousNs;
        qTiming.bins[span<=10000000?0:span<=17000000?1:span<=34000000?2:span<=50000000?3:4]++;
        f->swapNs+=now-before;
        f->sampleFrames++;
        if(span>50000000) f->slowFrames++;
        if(span>f->slowestNs) f->slowestNs=span;
        double seconds=(now-f->sampleNs)/1e9;
        if(seconds>=3) {
            LOG("Q12K PACE fps=%.1f swap_ms=%.2f other_ms=%.2f worst_ms=%.1f over50=%u",
                f->sampleFrames/seconds,f->swapNs/1e6/f->sampleFrames,
                (now-f->sampleNs-f->swapNs)/1e6/f->sampleFrames,f->slowestNs/1e6,f->slowFrames);
            qReportTiming(f->sampleFrames);
            f->sampleFrames=f->slowFrames=0;
            f->swapNs=f->slowestNs=0;
            f->sampleNs=now;
        }
    } else { f->sampleNs=now; memset(&qTiming,0,sizeof qTiming); }
    f->previousNs=now;
    if(f->pending) pojavRewindEvents();
    f->pending=0;
    ++f->frames;
    atomic_store(&submitted,f->frames);
    if(f->frames==1 || f->frames==120) quartzCheckGameLogs(f->frames);
    if(quartzFrameMilestone(f->frames))
        LOG("Q12K GAME_SWAP frame=%d size=%dx%d elapsed_ms=%llu input=%d",f->frames,f->w,f->h,
            (unsigned long long)((quartzNowNs()-f->startedNs)/1000000),f->received);
    return 1;
}
int quartzRunAngle(void *layer,int desktop,int refresh,const char *glPath,const char *eglPath, QuartzGLCheck check, void *user) {
    LOG("BEGIN %s %s", desktop?"GL32_CORE":"ES3",layer?"window":"pbuffer");
    // Retain image handles for process lifetime. Do not publish GL names globally.
    void *g = dlopen(glPath, RTLD_NOW|RTLD_LOCAL);
    if (!g) { LOG("GLES load failed %s",dlerror()); return -1; }
    void *e = dlopen(eglPath, RTLD_NOW|RTLD_LOCAL);
    if (!e) { LOG("EGL load failed %s",dlerror()); return -1; }
    E(void *,eglGetDisplay,void *)
    E(unsigned,eglInitialize,void *,int *,int *)
    E(unsigned,eglBindAPI,unsigned)
    E(unsigned,eglChooseConfig,void *,const int *,void **,int,int *)
    E(void *,eglCreatePbufferSurface,void *,void *,const int *)
    E(const char *,eglQueryString,void *,int)
    E(void *,eglCreateWindowSurface,void *,void *,void *,const int *)
    E(void *,eglCreateContext,void *,void *,void *,const int *)
    E(unsigned,eglMakeCurrent,void *,void *,void *,void *)
    E(unsigned,eglQuerySurface,void *,void *,int,int *)
    E(void *,eglGetCurrentContext,void)
    E(void *,eglGetCurrentSurface,int)
    E(unsigned,eglSwapInterval,void *,int)
    E(unsigned,eglSwapBuffers,void *,void *)
    E(unsigned,eglDestroyContext,void *,void *)
    E(unsigned,eglDestroySurface,void *,void *)
    E(unsigned,eglTerminate,void *)
    E(unsigned,eglReleaseThread,void)
    E(int,eglGetError,void)
    G(const unsigned char *,glGetString,unsigned)
    G(void,glDeleteSync,void *)
    G(void,glGetIntegerv,unsigned,int *)
    G(void,glViewport,int,int,int,int)
    int received=0,peak=0,status=-2;
    int major=0,minor=0,n=0,w=0,h=0,frames=0;
    void *cfg=NULL,*surface=NULL,*ctx=NULL;
    const int attrs[]={0x3024,8,0x3023,8,0x3022,8,0x3021,8,0x3025,24,
                       0x3033,layer?4:1,0x3040,desktop?8:64,0x3038};
    const int core[]={0x3098,3,0x30FB,2,0x30FD,1,0x3038};
    const int size[]={0x3057,64,0x3056,64,0x3038};
    const int version[]={0x3098,3,0x3038};
    LOG("ANGLE loaded");
    void *d=eglGetDisplay(NULL);
    CHECK(d)
    CHECK(eglInitialize(d,&major,&minor))
    LOG("EGL %d.%d",major,minor);
    if(layer) {
        const char *ext=eglQueryString(d,0x3055);
        const char *client=eglQueryString(NULL,0x3055);
        const char *status="unreported";
        if((ext && strstr(ext,"EGL_ANGLE_feature_control")) ||
           (client && strstr(client,"EGL_ANGLE_feature_control"))) {
            status=quartzUploadStatus(d,dlsym(e,"eglQueryDisplayAttribANGLE"),
                                        dlsym(e,"eglQueryStringiANGLE"));
        }
        LOG("Q12K UPLOAD driver_feature=%s status=%s",QUARTZ_STAGE_FEATURE,status);
    }
    LOG("EGL APIs=%s",eglQueryString(d,0x308D) ?: "unknown");
    CHECK(eglBindAPI(desktop?0x30A2:0x30A0))
    CHECK(eglChooseConfig(d,attrs,&cfg,1,&n) && n)
    if(layer) LOG("EGL window begin");
    surface=layer ? eglCreateWindowSurface(d,cfg,layer,NULL)
                  : eglCreatePbufferSurface(d,cfg,size);
    CHECK(surface)
    ctx=eglCreateContext(d,cfg,NULL,desktop?core:version);
    CHECK(ctx)
    CHECK(eglMakeCurrent(d,surface,surface,ctx))
    if(layer) {
        int ok=eglSwapInterval(d,1);
        LOG("Q12K EGL interval=1 accepted=%d error=0x%x",ok,ok?0:eglGetError());
    }
    CHECK(eglQuerySurface(d,surface,0x3057,&w))
    CHECK(eglQuerySurface(d,surface,0x3056,&h))
    LOG("GL %dx%d vendor=%s renderer=%s version=%s",w,h,glGetString(0x1F00),glGetString(0x1F01),glGetString(0x1F02));
    if(desktop){
        int mask=0;
        glGetIntegerv(0x9126,&mask);
        LOG("GL profile mask=%x",mask);
        if(!(mask&1)){LOG("Core profile unavailable");goto done;}
    }
    glViewport(0,0,w,h);
    if(!quartzGLPrepare(g)) goto done;
    qPrepareTiming(g);
    LOG("Q12K GLSL reported=%s",glGetString(0x8B8C));
    if(desktop && !quartzChooseDialect()) goto done;
    QuartzFrame state={
        .resolve=qTimedResolve,
#ifdef __APPLE__
        .capture=quartzCapture,.title=quartzWindowTitle,.paste=quartzPaste,
#endif
        .refresh=refresh,.integer=glGetIntegerv,
        .ctx=ctx,.display=d,.surface=surface,.w=w,.h=h,
        .getString=(void *)glGetString,
        .deleteSync=glDeleteSync,
        .current=eglGetCurrentContext,.currentSurface=eglGetCurrentSurface,
        .bind=eglMakeCurrent,.query=eglQuerySurface,.interval=eglSwapInterval,
        .startedNs=quartzNowNs(),.eglError=eglGetError,.swap=eglSwapBuffers,
        .drain=quartzDrain,.poll=pollFrame,.present=presentFrame
    };
    if(check) status=check(user,&state);
    if(status==1 && !state.frames) status=-26;
    if(state.pending) pojavRewindEvents();
    frames=state.frames;
    received=state.received;
    peak=state.peak;
done:
    if(layer) LOG("Q12K input received=%d peak=%d",received,peak);
    if(layer) LOG("Q12K GAME_END swaps=%d",frames);

    if(d){
        if(ctx) eglMakeCurrent(d,NULL,NULL,NULL);
        if(ctx) eglDestroyContext(d,ctx);
        if(surface) eglDestroySurface(d,surface);
        eglTerminate(d);
    }
    eglReleaseThread();
    LOG("ANGLE end");
    return status;
}
