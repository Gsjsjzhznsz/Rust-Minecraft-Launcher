// Render-thread measurements. Keep JNI and the OpenGL wait semantics unchanged.
// A slow GL call may also include a driver wait for work submitted earlier.
#pragma once
#include <stdatomic.h>
static uint64_t quartzNowNs(void);
enum { QIdle, QUpload, QBlit, QWait, QMapRange, QClear, QStages };
static const char *const qStageNames[]={"other","upload","blit","sync","map","clear"};
static atomic_int qCurrentStage;
static _Thread_local struct {
    unsigned calls[QStages],bins[5];
    uint64_t ns[QStages],bytes;
} qTiming;
static struct {
    void (*upload)(unsigned,ptrdiff_t,ptrdiff_t,const void *);
    void (*blit)(int,int,int,int,int,int,int,int,unsigned,unsigned);
    unsigned (*wait)(void *,unsigned,uint64_t);
    void *(*map)(unsigned,ptrdiff_t,ptrdiff_t,unsigned);
    void (*clear)(unsigned);
} qTimingGL;

static inline uint64_t qStart(int stage) {
    atomic_store_explicit(&qCurrentStage,stage,memory_order_relaxed);
    return quartzNowNs();
}
static inline void qEnd(int stage,uint64_t start) {
    qTiming.ns[stage]+=quartzNowNs()-start;
    qTiming.calls[stage]++;
    atomic_store_explicit(&qCurrentStage,QIdle,memory_order_relaxed);
}
static void qTimedUpload(unsigned target,ptrdiff_t offset,ptrdiff_t size,const void *p) {
    uint64_t t=qStart(QUpload);
    qTimingGL.upload(target,offset,size,p);
    qEnd(QUpload,t);
    if(size>0) qTiming.bytes+=size;
}
static void qTimedBlit(int x,int y,int r,int b,int dx,int dy,int dr,int db,unsigned mask,unsigned filter) {
    uint64_t t=qStart(QBlit);
    qTimingGL.blit(x,y,r,b,dx,dy,dr,db,mask,filter);
    qEnd(QBlit,t);
}
static unsigned qTimedWait(void *sync,unsigned flags,uint64_t timeout) {
    uint64_t t=qStart(QWait);
    unsigned result=qTimingGL.wait(sync,flags,timeout);
    qEnd(QWait,t);
    return result;
}
static void *qTimedRange(unsigned target,ptrdiff_t offset,ptrdiff_t size,unsigned flags) {
    uint64_t t=qStart(QMapRange);
    void *p=qTimingGL.map(target,offset,size,flags);
    qEnd(QMapRange,t);
    return p;
}
static void qTimedClear(unsigned mask) {
    uint64_t t=qStart(QClear);
    qTimingGL.clear(mask);
    qEnd(QClear,t);
}
// Initialize before publishing the context, never rewrite dispatch slots
// while LWJGL can use them. Leave foreign or missing entry points alone.
static inline void qPrepareTiming(void *lib) {
    qTimingGL.upload=dlsym(lib,"glBufferSubData");
    qTimingGL.blit=dlsym(lib,"glBlitFramebuffer");
    qTimingGL.wait=dlsym(lib,"glClientWaitSync");
    qTimingGL.map=dlsym(lib,"glMapBufferRange");
    qTimingGL.clear=dlsym(lib,"glClear");
}
static void *qTimedResolve(const char *name,void *original) {
    if(original) {
#define TIMED(symbol,slot,wrapper) if(original==(void *)qTimingGL.slot && !strcmp(name,#symbol)) return (void *)wrapper;
        TIMED(glBufferSubData,upload,qTimedUpload)
        TIMED(glBlitFramebuffer,blit,qTimedBlit)
        TIMED(glClientWaitSync,wait,qTimedWait)
        TIMED(glMapBufferRange,map,qTimedRange)
        TIMED(glClear,clear,qTimedClear)
#undef TIMED
    }
    return quartzGLResolve(name,original);
}
static void qReportTiming(unsigned frames) {
    double divisor=1e6*frames;
    (void)divisor;
    LOG("Q12J GPU_CALL cpu_ms_per_frame upload=%.2f blit=%.2f sync=%.2f map=%.2f clear=%.2f uploads=%u KiB=%llu frames_le_10_17_34_50_over=%u,%u,%u,%u,%u",
        qTiming.ns[QUpload]/divisor,qTiming.ns[QBlit]/divisor,qTiming.ns[QWait]/divisor,
        qTiming.ns[QMapRange]/divisor,qTiming.ns[QClear]/divisor,qTiming.calls[QUpload],
        (unsigned long long)(qTiming.bytes/1024),qTiming.bins[0],qTiming.bins[1],qTiming.bins[2],qTiming.bins[3],qTiming.bins[4]);
    memset(&qTiming,0,sizeof qTiming);
}
