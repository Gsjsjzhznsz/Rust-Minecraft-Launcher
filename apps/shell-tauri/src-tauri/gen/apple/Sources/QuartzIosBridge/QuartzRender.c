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
#include "QuartzPerf.h"
#include <sys/resource.h>
#ifdef __APPLE__
#include <mach/mach.h>
extern int quartzThermalState(void);
extern QuartzDisplayTrace quartzDisplaySnapshot(void);
#endif
// One game per process, updated only by the owning render thread after setup.
static struct {
    FILE *out;
    QuartzDistribution window,phase[3];
    uint64_t threadStart,processStart,pollNs,reportNs;
    unsigned phaseFrames[3],polls;
    QDrawTrace geometry;
    uint64_t lastElements,worstSpan,worstSwap,worstAt;
    int worstFrame;
    int previousInputs;
} perf;
static uint64_t processNs(void) {
    struct rusage r;
    if(getrusage(RUSAGE_SELF,&r)) return 0;
    return (uint64_t)(r.ru_utime.tv_sec+r.ru_stime.tv_sec)*1000000000ULL+
           (uint64_t)(r.ru_utime.tv_usec+r.ru_stime.tv_usec)*1000ULL;
}
static uint64_t threadNs(void) {
    struct timespec t;
    if(clock_gettime(CLOCK_THREAD_CPUTIME_ID,&t)) return 0;
    return (uint64_t)t.tv_sec*1000000000ULL+t.tv_nsec;
}
void quartzPerfOpen(const char *docs,const char *version,unsigned java) {
    if(!docs || !version || strspn(version,"0123456789.")!=strlen(version)) return;
    char path[4096];
    int n=snprintf(path,sizeof path,"%s/quartz-perf-%s.log",docs,version);
    if(n<0 || n>=(int)sizeof path) return;
    if(perf.out) fclose(perf.out);
    perf.out=fopen(path,"w");
    if(!perf.out) { LOG("Q15A PERF file unavailable"); return; }
    fprintf(perf.out,"Quartz Q15A mc=%s java=%u start_epoch=%lld timing=swap_to_swap cpu=one_core_percent phase=cursor_and_HID\n",
            version,java,(long long)time(NULL));
    fflush(perf.out);
}
void quartzPerfOption(const char *line) {
    if(perf.out) fprintf(perf.out,"%s\n",line);
    quartzRenderLog(line);
}
static void perfResetWindow(QuartzFrame *f) {
    memset(&perf.window,0,sizeof perf.window);
    memset(perf.phaseFrames,0,sizeof perf.phaseFrames);
    perf.pollNs=perf.polls=0;
    perf.worstSpan=perf.worstSwap=perf.worstAt=0; perf.worstFrame=0;
    perf.previousInputs=f->received;
    perf.threadStart=threadNs();
    perf.processStart=processNs();
}
static void perfReport(QuartzFrame *f,uint64_t now,int frame) {
    FILE *out=perf.out;
    if(!out || !perf.window.count) return;
    double ns=perf.window.ns;
    uint64_t cpu=threadNs(),process=processNs();
    double footprint=-1;
    int thermal=-1;
#ifdef __APPLE__
    task_vm_info_data_t info;
    mach_msg_type_number_t count=TASK_VM_INFO_COUNT;
    if(task_info(mach_task_self(),TASK_VM_INFO,(task_info_t)&info,&count)==KERN_SUCCESS &&
       count>=TASK_VM_INFO_REV1_COUNT) footprint=info.phys_footprint/1048576.0;
    thermal=quartzThermalState();
#endif
    fprintf(out,"WINDOW end_frame=%d elapsed_ms=%.0f size=%dx%d refresh=%d free=%u captured=%u moving=%u render_cpu_pct=%.1f process_cpu_pct=%.1f footprint_MiB=%.1f thermal=%d polls=%u inputs=%d poll_ms=%.3f swap_ms=%.3f previous_report_ms=%.3f\n",
        frame,(now-f->startedNs)/1e6,f->w,f->h,f->refresh,
        perf.phaseFrames[0],perf.phaseFrames[1],perf.phaseFrames[2],
        perf.threadStart && cpu>=perf.threadStart?(cpu-perf.threadStart)*100.0/ns:-1.0,
        perf.processStart && process>=perf.processStart?(process-perf.processStart)*100.0/ns:-1.0,
        footprint,thermal,perf.polls,f->received-perf.previousInputs,
        perf.pollNs/1e6/perf.window.count,f->swapNs/1e6/perf.window.count,perf.reportNs/1e6);
    qDistributionLine(out,"FRAMES",&perf.window);
    fprintf(out,"SUBMIT_PEAK frame=%d uptime_s=%.6f span_ms=%.3f before_swap_ms=%.3f swap_ms=%.3f\n",
            perf.worstFrame,perf.worstAt/1e9,perf.worstSpan/1e6,
            (perf.worstSpan-perf.worstSwap)/1e6,perf.worstSwap/1e6);
#ifdef __APPLE__
    if(qTimingGL.zink) {
        QuartzDisplayTrace d=quartzDisplaySnapshot();
        fprintf(out,"METAL_DISPLAY shown=%u invalid_or_late=%u no_drawable=%u worst_ms=%.3f presented_time_s=%.6f over50=%u over100=%u over180=%u\n",
            d.shown,d.invalid,d.missing,d.worst,d.at,d.over50,d.over100,d.over180);
    }
#endif
    if(qTimingGL.mgInteger)
        fprintf(out,"MG_BLIT color_calls=%u first_read=%d first_draw=%d first_size=%dx%d\n",
            qTiming.colorBlits,qTiming.colorBlits?qTiming.readFbo:-1,qTiming.colorBlits?qTiming.drawFbo:-1,
            qTiming.blitWidth,qTiming.blitHeight);
    if(qTimingGL.mgInteger)
        fprintf(out,"MG_HEAPS rebuild=%u reuse=%u unsupported_size=%u capacity=%u no_view=%u invalid_range=%u unpack_restored=%u\n",
            qTiming.mgBuild,qTiming.mgReuse,qTiming.mgLayout,qTiming.mgCapacity,qTiming.mgUnknown,qTiming.mgRange,qTiming.mgUnpack);
    if(qTiming.mgPartial || qTiming.mgFallback)
        fprintf(out,"MG_DELTA partial=%u fallback=%u changed_KiB=%llu full_equiv_MiB=%llu\n",
            qTiming.mgPartial,qTiming.mgFallback,(unsigned long long)(qTiming.mgChanged>>10),
            (unsigned long long)(qTiming.mgFullEstimate>>20));
    if(qTiming.blockingWaits)
        fprintf(out,"MG_FENCE blocking=%u slices=%u peak_ms=%.3f timeouts=%u failed=%u\n",
            qTiming.blockingWaits,qTiming.waitSlices,qTiming.peakWaitNs/1e6,qTiming.timeouts,qTiming.failedWaits);
    if(qa.ready) fprintf(out,"ATLAS_TOTAL queued=%u submitted=%u direct=%u mirror_bytes=%u submitted_bytes=%llu\n",qa.queued,qa.sent,qa.miss,qa.bytes,(unsigned long long)qa.written);
    if(qa.ready) fprintf(out,"ATLAS_CACHE admitted=%u rejected=%u full=%u evicted=%u unsupported=%u\n",
        qa.admitted,qa.rejected,qa.full,qa.evictions,qa.unsupported);
    fprintf(out,"GL_CPU_PER_FRAME");
    for(int i=1;i<QStages;i++) fprintf(out," %s_ms=%.3f %s_calls=%.1f",qStageNames[i],
        qTiming.ns[i]/1e6/perf.window.count,qStageNames[i],(double)qTiming.calls[i]/perf.window.count);
    fprintf(out," upload_KiB=%.1f draws=%.1f vertices_or_indices=%.0f\n",
        qTiming.bytes/1024.0/perf.window.count,(double)qTiming.draws/perf.window.count,
        (double)qTiming.elements/perf.window.count);
    if(qTimingGL.zink) {
        QDrawTrace *d=&perf.geometry;
        fprintf(out,"GEOMETRY dips=%u last_frame=%u elements_before=%llu during=%llu after=%llu\n",
            d->dips,d->frame,(unsigned long long)d->totalBefore,(unsigned long long)d->mid,(unsigned long long)d->next);
        d->dips=d->frame=0;
        d->totalBefore=d->mid=d->next=0;
    }
    if(qTimingGL.zink) fprintf(out,"ZINK_LIVE epoch_s=%lld tracked=%u live_MiB=%.2f peak_MiB=%.2f untracked_writes=%u untracked_MiB=%.2f\n",
        (long long)time(NULL),qLedger.objects,qLedger.live/1048576.0,qLedger.peak/1048576.0,
        qLedger.misses,qLedger.unknownBytes/1048576.0);
    if(qTimingGL.zink) fprintf(out,"ZINK_OBJECTS gen_vao=%u del_vao=%u gen_buffers=%u del_buffers=%u mutable_bytes=%llu\n",
        qTiming.genVao,qTiming.delVao,qTiming.genBuffers,qTiming.delBuffers,(unsigned long long)qTiming.dataBytes);
    if(qTimingGL.zink) fprintf(out,
        "ZINK_BUFFERS storage_calls=%u requested_bytes=%llu mapped_bytes=%llu persistent_maps=%u unsync_maps=%u ordered_maps=%u null_maps=%u copy_bytes=%llu subdata_bytes=%llu wait_timeout=%u wait_failed=%u\n",
        qTiming.storageCalls,(unsigned long long)qTiming.storageBytes,(unsigned long long)qTiming.mapBytes,
        qTiming.persistent,qTiming.unsync,qTiming.ordered,qTiming.nullMaps,(unsigned long long)qTiming.copyBytes,
        (unsigned long long)qTiming.subBytes,qTiming.timeouts,qTiming.failedWaits);
    if(qTiming.calls[QTexture]) fprintf(out,
        "TEXTURE_WINDOW calls=%u tiny_le16=%u mip=%u texels=%llu over1ms=%u mean_us=%.2f peak_ms=%.3f peak_size=%dx%d level=%d\n",
        qTiming.calls[QTexture],qTiming.tinyTextures,qTiming.mipTextures,
        (unsigned long long)qTiming.texels,qTiming.slowTextures,
        qTiming.ns[QTexture]/1000.0/qTiming.calls[QTexture],qTiming.peakTextureNs/1e6,
        qTiming.peakWidth,qTiming.peakHeight,qTiming.peakLevel);
    // Some clients exit through System.exit before EGL teardown. Persist rolling totals.
    qDistributionLine(perf.out,"TOTAL_free",&perf.phase[0]);
    qDistributionLine(perf.out,"TOTAL_captured",&perf.phase[1]);
    qDistributionLine(perf.out,"TOTAL_moving",&perf.phase[2]);
    fflush(out);
}
static void perfEnd(void) {
    if(!perf.out) return;
    fclose(perf.out);
    perf.out=NULL;
}


// Apply once, before ANGLE caches the feature lists. Observe actual status at EGL init.
void quartzConfigureUploads(const char *version) {
    const char *policy=quartzAngleUploads(version);
    char message[192];
    snprintf(message,sizeof message,"Q15A UPLOAD mc=%s policy=%s",version?version:"unknown",policy);
    quartzPerfOption(message);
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
    if(previous!=inactive) LOG("Q15A LIFECYCLE parked=%d",inactive);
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
        LOG("Q15A WATCH frames=%d parked=%d in_swap=%d render_misses=%d main_misses=%d stage=%s",
            frames,asleep,atomic_load(&swapping),streak,uiStreak,qStageNames[atomic_load(&qCurrentStage)]);
}

static int boundFrame(QuartzFrame *f) {
    return f->current()==f->ctx && f->currentSurface(0x3059)==f->surface; // EGL_DRAW
}

static int pollFrame(QuartzFrame *f,const uint64_t **events) {
    awaitForeground(f);
    uint64_t pollStart=quartzNowNs();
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
    perf.polls++;
    perf.pollNs+=quartzNowNs()-pollStart;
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
        LOG("Q15A GAME_SWAP unbound after=%d",f->frames);
        return 0;
    }
    uint64_t before=quartzNowNs();
    atomic_store(&swapping,1);
    unsigned ok=f->swap(f->display,f->surface);
    atomic_store(&swapping,0);
    if(!ok) {
        LOG("Q15A GAME_SWAP failed after=%d egl=0x%x",f->frames,f->eglError());
        return 0;
    }
    uint64_t now=quartzNowNs();
    if(f->previousNs) {
        if(qTimingGL.zink) {
            qbObserve(&perf.geometry,qTiming.elements-perf.lastElements,f->frames+1);
            perf.lastElements=qTiming.elements;
        }
        uint64_t span=now-f->previousNs;
        if(span>perf.worstSpan) {
            perf.worstSpan=span; perf.worstSwap=now-before;
            perf.worstAt=now; perf.worstFrame=f->frames+1;
        }
        unsigned phase=qPhase(f->window.cursorMode,f->keys);
        perf.phaseFrames[phase]++;
        qCollect(&perf.window,span,f->refresh);
        qCollect(&perf.phase[phase],span,f->refresh);
        qTiming.bins[span<=10000000?0:span<=17000000?1:span<=34000000?2:span<=50000000?3:4]++;
        f->swapNs+=now-before;
        f->sampleFrames++;
        if(span>50000000) f->slowFrames++;
        if(span>f->slowestNs) f->slowestNs=span;
        double seconds=(now-f->sampleNs)/1e9;
        if(seconds>=3) {
            uint64_t reportStart=quartzNowNs();
            perfReport(f,now,f->frames+1);
            LOG("Q15A PACE fps=%.1f swap_ms=%.2f other_ms=%.2f worst_ms=%.1f over50=%u",
                f->sampleFrames/seconds,f->swapNs/1e6/f->sampleFrames,
                (now-f->sampleNs-f->swapNs)/1e6/f->sampleFrames,f->slowestNs/1e6,f->slowFrames);
            qReportTiming(f->sampleFrames);
            perf.lastElements=0;
            f->sampleFrames=f->slowFrames=0;
            f->swapNs=f->slowestNs=0;
            f->sampleNs=now;
            perfResetWindow(f);
            perf.reportNs=quartzNowNs()-reportStart;
        }
    } else {
        perfResetWindow(f);
        f->sampleNs=now;
        perf.lastElements=0;
        perf.geometry=(QDrawTrace){0};
        memset(&qTiming,0,sizeof qTiming);
    }
    f->previousNs=now;
    if(f->pending) pojavRewindEvents();
    f->pending=0;
    ++f->frames;
    atomic_store(&submitted,f->frames);
    if(f->frames==1 || f->frames==120) quartzCheckGameLogs(f->frames);
    if(quartzFrameMilestone(f->frames))
        LOG("Q15A GAME_SWAP frame=%d size=%dx%d elapsed_ms=%llu input=%d",f->frames,f->w,f->h,
            (unsigned long long)((quartzNowNs()-f->startedNs)/1000000),f->received);
    return 1;
}
int quartzRunAngle(void *layer,int mode,int refresh,const char *glPath,const char *eglPath, QuartzGLCheck check, void *user) {
    int desktop=mode==QuartzCoreGL,mg=mode==QuartzMGGL;
    LOG("BEGIN %s %s", mg?"MobileGlues":desktop?"GL32_CORE":"ES3",layer?"window":"pbuffer");
    // Retain image handles for process lifetime. Do not publish GL names globally.
    if(mg && !dlopen("@rpath/libtinygl4angle.dylib",RTLD_NOW|RTLD_LOCAL)) {
        LOG("MG backend missing %s",dlerror()); return -49;
    }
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
                       0x3033,layer?(mg?5:4):1,0x3040,desktop?8:64,0x3038};
    const int core[]={0x3098,3,0x30FB,2,0x30FD,1,0x3038};
    // Leave the version to MG's configured desktop maximum. EGL 0x3098
    // aliases CLIENT_VERSION and MAJOR_VERSION, so never reuse ES3 attrs.
    const int mgCore[]={0x30FD,1,0x3038};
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
        if(perf.out) { fprintf(perf.out,"ANGLE stage_status=%s\n",status); fflush(perf.out); }
        LOG("Q15A UPLOAD driver_feature=%s status=%s",QUARTZ_STAGE_FEATURE,status);
    }
    LOG("EGL APIs=%s",eglQueryString(d,0x308D) ?: "unknown");
    CHECK(eglBindAPI(desktop?0x30A2:0x30A0))
    CHECK(eglChooseConfig(d,attrs,&cfg,1,&n) && n)
    if(mg) {
        // Bootstrap with raw EGL first. Calling MG EGL before mg_init_gles
        // would cache an empty backend table for the life of the process.
        void (*init)(void)=dlsym(g,"mg_init_gles");
        if(!init) { LOG("MG missing mg_init_gles"); goto done; }
        void *pb=eglCreatePbufferSurface(d,cfg,size);
        CHECK(pb)
        void *tmp=eglCreateContext(d,cfg,NULL,version);
        int ready=tmp && eglMakeCurrent(d,pb,pb,tmp);
        if(ready) {
            LOG("MG bootstrap ES3 current");
            init();
            ready=eglMakeCurrent(d,NULL,NULL,NULL);
        }
        if(!ready) LOG("MG bootstrap failed EGL=0x%x",eglGetError());
        if(tmp) eglDestroyContext(d,tmp);
        eglDestroySurface(d,pb);
        if(!ready) goto done;
#define MG_ROUTE(fn) do { void *entry=dlsym(g,#fn); \
    if(!entry || entry==(void *)fn) { LOG("MG missing frontend " #fn); goto done; } \
    fn=entry; } while(0)
        MG_ROUTE(eglBindAPI);
        MG_ROUTE(eglCreateContext);
        MG_ROUTE(eglMakeCurrent);
        MG_ROUTE(eglDestroyContext);
        MG_ROUTE(eglSwapBuffers);
        MG_ROUTE(eglSwapInterval);
        MG_ROUTE(eglGetError);
#undef MG_ROUTE
        // MG maps the desktop API to ES internally and records the desktop
        // version for glGetIntegerv, shared by GLFW, SDL and the client.
        CHECK(eglBindAPI(0x30A2))
        quartzPerfOption("MG bootstrap complete, frontend=OpenGL backend=ES3");
    }
    if(layer) LOG("EGL window begin");
    surface=layer ? eglCreateWindowSurface(d,cfg,layer,NULL)
                  : eglCreatePbufferSurface(d,cfg,size);
    CHECK(surface)
    ctx=eglCreateContext(d,cfg,NULL,mg?mgCore:desktop?core:version);
    CHECK(ctx)
    CHECK(eglMakeCurrent(d,surface,surface,ctx))
    if(layer) {
        int ok=eglSwapInterval(d,1);
        LOG("Q15A EGL interval=1 accepted=%d error=0x%x",ok,ok?0:eglGetError());
    }
    CHECK(eglQuerySurface(d,surface,0x3057,&w))
    CHECK(eglQuerySurface(d,surface,0x3056,&h))
    if(perf.out) {
        fprintf(perf.out,"DEVICE renderer=%s version=%s\n",glGetString(0x1F01),glGetString(0x1F02));
        fflush(perf.out);
    }
    LOG("GL %dx%d vendor=%s renderer=%s version=%s",w,h,glGetString(0x1F00),glGetString(0x1F01),glGetString(0x1F02));
    int mask=0;
    if(desktop || mg){
        glGetIntegerv(0x9126,&mask);
        LOG("GL profile mask=%x",mask);
        if(!(mask&1)){LOG("Core profile unavailable");goto done;}
    }
    glViewport(0,0,w,h);
    if(mg) {
        const char *actual=(const char *)glGetString(0x1F02);
        if(!actual || !strncmp(actual,"OpenGL ES",9)) { LOG("MG desktop GL unavailable"); goto done; }
        int glMajor=0,glMinor=0;
        glGetIntegerv(0x821B,&glMajor);
        glGetIntegerv(0x821C,&glMinor);
        LOG("MG frontend version=%s granted=%d.%d mask=%x",actual,glMajor,glMinor,mask);
        if(perf.out) {
            fprintf(perf.out,"MG_CONTEXT api=OpenGL backend=ES3 granted=%d.%d mask=%x frontend=%s glsl=%s size=%dx%d\n",
                    glMajor,glMinor,mask,actual,glGetString(0x8B8C),w,h);
            fflush(perf.out);
        }
    } else if(!quartzGLPrepare(g)) goto done;
    qPrepareTiming(g,0);
    if(mg) {
        qTimingGL.mgInteger=glGetIntegerv;
        qTimingGL.mgView=dlsym(g,"glTexBuffer");
        qTimingGL.bindBuffer=dlsym(g,"glBindBuffer");
        qTimingGL.delBuffers=dlsym(g,"glDeleteBuffers");
        qTimingGL.mgUnmap=dlsym(g,"glUnmapBuffer");
        qmPrepare(g);
        LOG("Q15A MG_TBO bind=%d delete=%d unmap=%d map=%d",qTimingGL.bindBuffer!=NULL,
            qTimingGL.delBuffers!=NULL,qTimingGL.mgUnmap!=NULL,qTimingGL.map!=NULL);
    }
    if(mg) LOG("Q15A MG_FENCE hook=%d first_flush=1 slice_ms=50",qTimingGL.wait!=NULL);
    LOG("Q15A GLSL reported=%s",glGetString(0x8B8C));
    if(desktop && !quartzChooseDialect()) goto done;
    QuartzFrame state={
        .resolve=mg?mgResolve:qTimedResolve,
#ifdef __APPLE__
        .capture=quartzCapture,.title=quartzWindowTitle,.paste=quartzPaste,
#endif
        .refresh=refresh,.integer=glGetIntegerv,
        .ctx=ctx,.display=d,.surface=surface,.w=w,.h=h,
        .getString=(void *)glGetString,.glLibrary=g,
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
    if(layer) LOG("Q15A input received=%d peak=%d",received,peak);
    if(perf.out && perf.window.count && frames>0) {
        perfReport(&state,state.previousNs,frames);
    }
    perfEnd();
    if(layer) LOG("Q15A GAME_END swaps=%d",frames);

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
#include "QuartzZink.h"

void quartzConfigureZink(const char *version) {
    int modern=quartzStageTarget(version);
    qzDirectTextures=modern;
    // Before dlopen: measure retention in MoltenVK's reusable command pools.
    if(!modern) {
        setenv("MVK_CONFIG_USE_COMMAND_POOLING","0",0);
        const char *pool=getenv("MVK_CONFIG_USE_COMMAND_POOLING");
        quartzPerfOption(pool && !strcmp(pool,"0")?"Q15A command_pooling=off-requested":
            "Q15A command_pooling=external-or-unavailable");
    }
    setenv("MESA_GL_VERSION_OVERRIDE",modern?"4.5":"4.1",1);
    setenv("MESA_GLSL_VERSION_OVERRIDE",modern?"450":"410",1);
    quartzPerfOption(modern?"Q15A backend=Zink requested_gl=4.5 glsl=450":
                            "Q15A backend=Zink requested_gl=4.1 glsl=410");
}
