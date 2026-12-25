#pragma once
// OSMesa owns a desktop GL context. Do not install ANGLE shader/texture shims.
// Set before starting the render thread. Modern uploads never enter the
// legacy RGBA mirror. Buffer accounting remains active on both paths.
static int qzDirectTextures;
typedef int (*QShowPixels)(void *,const void *,int,int,int);
static _Thread_local struct {
    void *ctx,*view;
    unsigned char *pixels;
    int width,height;
    unsigned char (*make)(void *,void *,unsigned,int,int);
    void *(*current)(void);
    void *(*proc)(const char *);
    void (*finish)(void);
    QShowPixels show;
} qz;
#include "QuartzReadback.h"
static void *qzResolve(const char *name,void *original) {
    return qaResolve(name,qTimedBackend(name,original?original:qz.proc(name),0));
}
static void *qzSurface(int which) { (void)which; return qz.current()==qz.ctx?qz.view:NULL; }
static unsigned qzQuery(void *d,void *s,int key,int *v) {
    if(d!=qz.ctx || s!=qz.view || !v || (key!=0x3057 && key!=0x3056)) return 0;
    *v=key==0x3057?qz.width:qz.height;
    return 1;
}
static unsigned qzBind(void *d,void *draw,void *read,void *ctx) {
    if(d!=qz.ctx || draw!=read) return 0;
    if(!ctx) return qz.make(NULL,NULL,0x1401,0,0);
    return ctx==qz.ctx && draw==qz.view && qz.make(ctx,qz.pixels,0x1401,qz.width,qz.height);
}
static unsigned qzInterval(void *d,int interval) {
    // CAMetalLayer schedules presentation at the display cadence.
    return d==qz.ctx && interval>=0;
}
static int qzError(void) {return 0;}
static unsigned qzSwap(void *d,void *s) {
    if(d!=qz.ctx || s!=qz.view) return 0;
    if(qa.dirty) qaFlush();
    ++qa.frame;
    if(qr.enabled) {
        int shown=qrPresent();
        if(shown>=0) {
            if((qa.frame==2 && qr.count==1) || qr.count==120) {
                double divisor=qr.count*1e6;
                LOG("Q14F ZINK_PBO n=%u enqueue_ms=%.3f map_ms=%.3f present_ms=%.3f end_frame=%u",
                    qr.count,qr.enqueue/divisor,qr.wait/divisor,qr.present/divisor,qa.frame);
                if(perf.out) fprintf(perf.out,"ZINK_PBO n=%u enqueue_ms=%.3f map_ms=%.3f present_ms=%.3f end_frame=%u\n",
                    qr.count,qr.enqueue/divisor,qr.wait/divisor,qr.present/divisor,qa.frame);
                if(qr.count>=120) {qr.count=0;qr.enqueue=qr.wait=qr.present=0;}
            }
            return shown!=0;
        }
        qr.enabled=0;
        LOG("Q14F ZINK_PBO failed, reverting to glFinish");
    }
    uint64_t start=quartzNowNs();
    qz.finish();
    uint64_t ready=quartzNowNs();
    int ok=qz.show(s,qz.pixels,qz.width,qz.height,0);
    if(quartzFrameMilestone(qa.frame) || !ok)
        LOG("Q14F ZINK_PRESENT frame=%u finish_ms=%.2f copy_ms=%.2f ok=%d",qa.frame,
            (ready-start)/1e6,(quartzNowNs()-ready)/1e6,ok);
    return ok;
}
int quartzRunOSMesa(const char *driver,void *view,int width,int height,int refresh,const char *path,
                  QShowPixels show,QuartzGLCheck check,void *user) {
    if(!view || !show || !check || width<2 || height<2 || width>16384 || height>16384) return -40;
    memset(&qz,0,sizeof qz);
    LOG("Q14F ZINK_BEGIN %dx%d",width,height);
    setenv("GALLIUM_DRIVER",driver,1);
    void *lib=dlopen(path,RTLD_NOW|RTLD_LOCAL);
    if(!lib){LOG("Q14F ZINK_LOAD %s",dlerror());return -41;}
#define ZSYM(fn) dlsym(lib,#fn)
    void *(*create)(const int *,void *)=ZSYM(OSMesaCreateContextAttribs);
    void (*destroy)(void *)=ZSYM(OSMesaDestroyContext);
    void (*store)(int,int)=ZSYM(OSMesaPixelStore);
    const char *(*string)(unsigned)=ZSYM(glGetString);
    void (*integer)(unsigned,int *)=ZSYM(glGetIntegerv);
    void (*clearColor)(float,float,float,float)=ZSYM(glClearColor);
    void (*clear)(unsigned)=ZSYM(glClear);
    void (*del)(void *)=ZSYM(glDeleteSync);
    qz.current=ZSYM(OSMesaGetCurrentContext);
    qz.make=ZSYM(OSMesaMakeCurrent);
    qz.proc=ZSYM(OSMesaGetProcAddress);
    qz.finish=ZSYM(glFinish);
#undef ZSYM
    if(!create || !destroy || !store || !string || !integer || !clearColor || !clear ||
       !del || !qz.current || !qz.make || !qz.proc || !qz.finish) {
        LOG("Q14F ZINK_SYMBOL missing required OSMesa or GL export");return -42;
    }
    // BGRA, depth 24, stencil 8, core profile 3.3 minimum.
    const int attrs[]={0x22,0x1,0x30,24,0x31,8,0x33,0x34,0x36,3,0x37,3,0};
    qz.ctx=create(attrs,NULL);
    if(!qz.ctx){LOG("Q14F ZINK_CONTEXT creation failed");return -43;}
    qz.width=width; qz.height=height; qz.view=view; qz.show=show;
    qz.pixels=calloc((size_t)width*height,4);
    int result=-44;
    if(!qz.pixels || !qzBind(qz.ctx,view,view,qz.ctx)) goto done;
    store(0x10,width);store(0x11,0);
    const char *renderer=string(0x1F01);
    int limit=0;integer(0x8C2B,&limit);
    LOG("Q14F ZINK_GL renderer=%s version=%s glsl=%s max_texels=%d",renderer?renderer:"?",string(0x1F02),string(0x8B8C),limit);
    if(!renderer || !strstr(renderer,driver)) {
        result=-45;goto done;
    }
    clearColor(1,0,0,1);clear(0x4000);qz.finish();
    LOG("Q14F ZINK_BGRA pixel=%02x%02x%02x%02x",qz.pixels[0],qz.pixels[1],qz.pixels[2],qz.pixels[3]);
    if(qz.pixels[2]!=255 || qz.pixels[0]!=0){result=-46;goto done;}
    qrPrepare(lib);
    LOG("Q14F ZINK_PBO enabled=%u bytes=%lld",qr.enabled,(long long)qr.size*2);
    clearColor(0,0,0,0);clear(0x4000);
    qbReset(1);
    qPrepareTiming(lib,1);
    // Apple OSMesa exposes core DSA via GetProcAddress, not always dlsym.
    // Use the same fallback as qzResolve before publishing the dispatch slots.
#define ZPROC(slot,name) do { qTimingGL.slot=dlsym(lib,#name); \
    if(!qTimingGL.slot) qTimingGL.slot=qz.proc(#name); } while(0)
    ZPROC(bindBuffer,glBindBuffer);
    ZPROC(bindVao,glBindVertexArray);
    ZPROC(delVao,glDeleteVertexArrays);
    ZPROC(delBuffers,glDeleteBuffers);
    ZPROC(genVao,glGenVertexArrays);
    ZPROC(genBuffers,glGenBuffers);
    ZPROC(namedStorage,glNamedBufferStorage);
    ZPROC(namedData,glNamedBufferData);
    ZPROC(namedMap,glMapNamedBufferRange);
    ZPROC(namedSub,glNamedBufferSubData);
    ZPROC(namedCopy,glCopyNamedBufferSubData);
#undef ZPROC
    LOG("Q14F ZINK_DISPATCH storage=%d data=%d map=%d sub=%d copy=%d",
        !!qTimingGL.namedStorage,!!qTimingGL.namedData,!!qTimingGL.namedMap,!!qTimingGL.namedSub,!!qTimingGL.namedCopy);
    if(!qzDirectTextures) qaPrepare(lib);
    LOG("Q14F ATLAS enabled=%d direct_policy=%d",qa.ready,qzDirectTextures);
    quartzPerfOption(qa.ready?"Q14F texture_path=atlas":"Q14F texture_path=direct");
    QuartzFrame f={
#ifdef __APPLE__
        .capture=quartzCapture,.title=quartzWindowTitle,.paste=quartzPaste,
#endif
        .resolve=qzResolve,.refresh=refresh,.integer=integer,.ctx=qz.ctx,.display=qz.ctx,
        .surface=view,.w=width,.h=height,.getString=(void *)string,.glLibrary=lib,.deleteSync=del,
        .current=qz.current,.currentSurface=qzSurface,.bind=qzBind,.query=qzQuery,
        .interval=qzInterval,.startedNs=quartzNowNs(),.eglError=qzError,.swap=qzSwap,
        .drain=quartzDrain,.poll=pollFrame,.present=presentFrame
    };
    result=check(user,&f);
    LOG("Q14F EXIT game returned status=%d",result);
    if(result==1 && !f.frames) result=-26;
    if(f.pending) pojavRewindEvents();
    if(perf.out && perf.window.count && f.frames) perfReport(&f,f.previousNs,f.frames);
done:
    if(qa.ready) LOG("Q14F ATLAS queued=%u submitted=%u direct=%u",qa.queued,qa.sent,qa.miss);
    qbReset(0);
    if(qa.ready) qaDrop(0);
    perfEnd();
    LOG("Q14F ZINK_END result=%d frames=%u",result,qa.frame);
    LOG("Q14F EXIT context destroy begin");
    if(qr.del && qr.ids[0] && qz.current()==qz.ctx) qr.del(2,qr.ids);
    memset(&qr,0,sizeof qr);
    destroy(qz.ctx); free(qz.pixels);
    LOG("Q14F EXIT context destroy end");
    memset(&qa,0,sizeof qa);
    memset(&qz,0,sizeof qz);
    return result;
}
