// Render-thread measurements. Keep JNI and the OpenGL wait semantics unchanged.
// A slow GL call may also include a driver wait for work submitted earlier.
#pragma once
#include <stdatomic.h>
#include "QuartzBufferLedger.h"
static uint64_t quartzNowNs(void);
enum { QIdle, QUpload, QBlit, QWait, QMapRange, QClear, QAllocate, QTexture, QCopy, QStages };
static const char *const qStageNames[]={"other","upload","blit","sync","map","clear","allocate","texture","copy"};
static atomic_int qCurrentStage;
static _Thread_local struct {
    unsigned genVao,delVao,genBuffers,delBuffers;
    uint64_t dataBytes;
    uint64_t storageBytes,mapBytes,copyBytes,subBytes;
    unsigned storageCalls,persistent,unsync,ordered,nullMaps,timeouts,failedWaits;
    unsigned calls[QStages],bins[5];
    unsigned blockingWaits,waitSlices;
    unsigned colorBlits,mgMaps,mgPartial,mgFallback;
    unsigned mgBuild,mgReuse,mgLayout,mgCapacity,mgRange,mgUnknown,mgUnpack;
    uint64_t mgChanged,mgFullEstimate;
    int readFbo,drawFbo,blitWidth,blitHeight;
    uint64_t peakWaitNs;
    uint64_t draws,elements,ns[QStages],bytes,unalignedNs,peakUploadNs;
    unsigned unaligned,slowUploads,peakTarget;
    unsigned tinyTextures,mipTextures,slowTextures;
    uint64_t texels,peakTextureNs;
    int peakWidth,peakHeight,peakLevel;
    ptrdiff_t peakSize,peakOffset;
} qTiming;
static struct {
    void (*upload)(unsigned,ptrdiff_t,ptrdiff_t,const void *);
    void (*blit)(int,int,int,int,int,int,int,int,unsigned,unsigned);
    unsigned (*wait)(void *,unsigned,uint64_t);
    void *(*map)(unsigned,ptrdiff_t,ptrdiff_t,unsigned);
    int zink;
    void (*mgView)(unsigned,unsigned,unsigned);
    unsigned char (*mgUnmap)(unsigned);
    void (*mgInteger)(unsigned,int *);
    void (*bindBuffer)(unsigned,unsigned);
    void (*bindVao)(unsigned);
    void (*genVao)(int,unsigned *),(*genBuffers)(int,unsigned *);
    void (*delVao)(int,const unsigned *),(*delBuffers)(int,const unsigned *);
    void (*namedData)(unsigned,ptrdiff_t,const void *,unsigned);
    void (*namedStorage)(unsigned,ptrdiff_t,const void *,unsigned);
    void *(*namedMap)(unsigned,ptrdiff_t,ptrdiff_t,unsigned);
    void (*namedSub)(unsigned,ptrdiff_t,ptrdiff_t,const void *);
    void (*namedCopy)(unsigned,unsigned,ptrdiff_t,ptrdiff_t,ptrdiff_t);
    void (*clear)(unsigned);
    void (*bufferData)(unsigned,ptrdiff_t,const void *,unsigned);
    void (*texSubImage2D)(unsigned,int,int,int,int,int,unsigned,unsigned,const void *);
    void (*copyBufferSubData)(unsigned,unsigned,ptrdiff_t,ptrdiff_t,ptrdiff_t);
    void (*drawArrays)(unsigned,int,int);
    void (*drawElements)(unsigned,int,unsigned,const void *);
    void (*drawElementsBaseVertex)(unsigned,int,unsigned,const void *,int);
    void (*drawArraysInstanced)(unsigned,int,int,int);
    void (*drawElementsInstanced)(unsigned,int,unsigned,const void *,int);
    void (*drawElementsInstancedBaseVertex)(unsigned,int,unsigned,const void *,int,int);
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
// MG 2.0.22 emulates texture views but its buffer binding table lacks
// GL_TEXTURE_BUFFER. Borrow a tracked target for each storage operation.
// Keep the original bind and the texture view itself under MG control.
enum { QMGWrite=0x8F37 };
static _Thread_local unsigned qMGTexture;
#include "QuartzMGUpload.h"
// MG emulates samplerBuffer with 2D rows up to 8192 texels wide.
// An ES driver can leave the desktop limit query untouched. Keep valid
// native limits and budget the same 1M texels as the ANGLE terrain path.
static void qMGLimits(unsigned key,int *out) {
    if(key!=QMaxTexels || !out) {
        qTimingGL.mgInteger(key,out);
        return;
    }
    int raw=0,side=0;
    qTimingGL.mgInteger(key,&raw);
    if(raw<=0 && qTimingGL.mgView) qTimingGL.mgInteger(0x0D33,&side);
    *out=side>=8192 ? QRow*QRow : raw;
    LOG("Q15A MG_TEXEL_LIMIT raw=%d fallback_side=%d elements=%d rgba32ui_bytes=%lld",
        raw,side,*out,16LL * *out);
}
static void qMGView(unsigned target,unsigned format,unsigned buffer) {
    static _Thread_local unsigned seen;
    unsigned bit=format==QR8I?1:format==QRgba32ui?2:4;
    if(buffer && !(seen&bit)) {
        seen|=bit;
        LOG("Q15A MG_VIEW target=0x%x format=0x%x buffer=%u",target,format,buffer);
    }
    if(target==QBufferTexture && format==QRgba32ui && qmTerrainView(buffer)) return;
    if(target==QBufferTexture && qm.ready) qmForget(buffer);
    qTimingGL.mgView(target,format,buffer);
}
static void qMGBind(unsigned target,unsigned id) {
    qTimingGL.bindBuffer(target,id);
    if(target==QBufferTexture) qMGTexture=id;
}
static void qMGDelete(int count,const unsigned *ids) {
    for(int i=0;ids && i<count;i++) {
        qmForget(ids[i]);
        if(ids[i]==qMGTexture) qMGTexture=0;
    }
    qTimingGL.delBuffers(count,ids);
}
static inline unsigned qMGBorrow(unsigned target,int *saved) {
    if(target!=QBufferTexture || !qTimingGL.mgInteger || !qMGTexture) return target;
    qTimingGL.mgInteger(QMGWrite,saved);
    qTimingGL.bindBuffer(QMGWrite,qMGTexture);
    return QMGWrite;
}
static inline void qMGRestore(unsigned target,unsigned actual,int saved) {
    if(actual!=target) qTimingGL.bindBuffer(QMGWrite,(unsigned)saved);
}
static unsigned char qMGUnmap(unsigned target) {
    int saved=0;
    unsigned actual=qMGBorrow(target,&saved);
    unsigned char ok=qTimingGL.mgUnmap(actual);
    qMGRestore(target,actual,saved);
    if(!ok) LOG("Q15A MG_UNMAP target=0x%x actual=0x%x buffer=%u failed",target,actual,qMGTexture);
    return ok;
}
static void qTimedUpload(unsigned target,ptrdiff_t offset,ptrdiff_t size,const void *p) {
    uint64_t t=qStart(QUpload);
    int saved=0;
    unsigned actual=qMGBorrow(target,&saved);
    if(actual==target || !qmDelta(qMGTexture,offset,size,p)) {
        if(actual!=target) qTiming.mgFallback++;
        qTimingGL.upload(actual,offset,size,p);
    }
    qMGRestore(target,actual,saved);
    qMarkWrite(target,offset,size);
    uint64_t elapsed=quartzNowNs()-t;
    atomic_store_explicit(&qCurrentStage,QIdle,memory_order_relaxed);
    qTiming.ns[QUpload]+=elapsed;
    qTiming.calls[QUpload]++;
    if((offset|size)&3) {
        qTiming.unaligned++;
        qTiming.unalignedNs+=elapsed;
    }
    if(elapsed>1000000) qTiming.slowUploads++;
    if(elapsed>qTiming.peakUploadNs) {
        qTiming.peakUploadNs=elapsed;
        qTiming.peakTarget=target;
        qTiming.peakSize=size;
        qTiming.peakOffset=offset;
    }
    if(size>0) qTiming.bytes+=size;
}
static void qTimedBlit(int x,int y,int r,int b,int dx,int dy,int dr,int db,unsigned mask,unsigned filter) {
    uint64_t t=qStart(QBlit);
    qTimingGL.blit(x,y,r,b,dx,dy,dr,db,mask,filter);
    qEnd(QBlit,t);
    // Sample the first color copy per reporting window. No pixel readback,
    // framebuffer rebinding or consumption of the application's GL errors.
    if(qTimingGL.mgInteger && (mask&0x4000) && ++qTiming.colorBlits==1) {
        qTiming.readFbo=qTiming.drawFbo=-1;
        qTimingGL.mgInteger(0x8CAA,&qTiming.readFbo);
        qTimingGL.mgInteger(0x8CA6,&qTiming.drawFbo);
        qTiming.blitWidth=dr-dx;
        qTiming.blitHeight=db-dy;
    }
}
static unsigned qTimedWait(void *sync,unsigned flags,uint64_t timeout) {
    uint64_t t=qStart(QWait);
    unsigned result=qTimingGL.wait(sync,flags,timeout);
    qTiming.timeouts+=result==0x911B; // GL_TIMEOUT_EXPIRED
    qTiming.failedWaits+=result==0x911D; // GL_WAIT_FAILED
    qEnd(QWait,t);
    return result;
}
// MG forwards desktop fences to GLES. A ring slot cannot be reused on
// timeout: the game ignores the boolean returned by awaitCompletion.
// Only split the blocking sentinel. Preserve polls and finite deadlines.
static unsigned qMGWait(void *sync,unsigned flags,uint64_t timeout) {
    if(timeout!=INT64_MAX || (flags & ~1u)) return qTimedWait(sync,flags,timeout);
    const uint64_t slice=50000000; // 50 ms
    uint64_t start=quartzNowNs();
    unsigned result,attempt=0;
    ++qTiming.blockingWaits;
    do {
        // GL_SYNC_FLUSH_COMMANDS_BIT submits pending work on the first wait.
        result=qTimedWait(sync,attempt?0:1u,slice);
        ++attempt;
        if(result==0x911B && (attempt==1 || attempt%100==0))
            LOG("Q15A MG_FENCE pending slices=%u elapsed_ms=%.2f",attempt,(quartzNowNs()-start)/1e6);
    } while(result==0x911B);
    qTiming.waitSlices+=attempt;
    uint64_t elapsed=quartzNowNs()-start;
    if(elapsed>qTiming.peakWaitNs) qTiming.peakWaitNs=elapsed;
    if(attempt>1 || result==0x911D)
        LOG("Q15A MG_FENCE result=0x%x slices=%u elapsed_ms=%.2f",result,attempt,elapsed/1e6);
    return result;
}
static void qBindVao(unsigned id) {
    // The element binding belongs to a VAO. Until an explicit rebind we
    // cannot associate a subsequent element upload with a buffer name.
    qLedger.element=0;
    qTimingGL.bindVao(id);
}
static void qglGenBuffers(int n,unsigned *ids) {
    qTimingGL.genBuffers(n,ids);
    if(n>0) qTiming.genBuffers+=(unsigned)n;
}
static void qglGenVertexArrays(int n,unsigned *ids) {
    qTimingGL.genVao(n,ids);
    if(n>0) qTiming.genVao+=(unsigned)n;
}
static void qglDeleteBuffers(int n,const unsigned *ids) {
    qTimingGL.delBuffers(n,ids);
    qbDelete(n,ids);
    if(n>0) qTiming.delBuffers+=(unsigned)n;
}
static void qglDeleteVertexArrays(int n,const unsigned *ids) {
    qTimingGL.delVao(n,ids);
    if(n>0) qTiming.delVao+=(unsigned)n;
}
static void qNamedData(unsigned id,ptrdiff_t size,const void *data,unsigned usage) {
    uint64_t t=qStart(QAllocate);
    qTimingGL.namedData(id,size,data,usage);
    qbResize(id,size);
    qEnd(QAllocate,t);
    if(size>0) qTiming.dataBytes+=size;
}
// DSA arguments are object names, never binding targets. Count traffic only.
// Storage requests are cumulative per window, not resident memory.
static void qNamedStorage(unsigned id,ptrdiff_t n,const void *data,unsigned flags) {
    uint64_t t=qStart(QAllocate);
    qTimingGL.namedStorage(id,n,data,flags);
    qbResize(id,n);
    qEnd(QAllocate,t);
    qTiming.storageCalls++;
    if(n>0) qTiming.storageBytes+=n;
}
static void *qNamedMap(unsigned id,ptrdiff_t off,ptrdiff_t n,unsigned flags) {
    uint64_t t=qStart(QMapRange);
    // A mutable, write-only mapping can alias an in-flight terrain draw.
    // Let the driver order it; leave persistent/coherent and read mappings alone.
    if(qTimingGL.zink && (flags & 0xE3u)==0x22u) {
        flags &= ~0x20u; // GL_MAP_UNSYNCHRONIZED_BIT
        qTiming.ordered++;
    }
    void *p=qTimingGL.namedMap(id,off,n,flags);
    qEnd(QMapRange,t);
    if(!p) qTiming.nullMaps++;
    else {
        if(n>0) qTiming.mapBytes+=n;
        qTiming.persistent+=!!(flags&0x40);
        qTiming.unsync+=!!(flags&0x20);
    }
    return p;
}
static void qNamedSub(unsigned id,ptrdiff_t off,ptrdiff_t n,const void *data) {
    uint64_t t=qStart(QUpload);
    qTimingGL.namedSub(id,off,n,data);
    qEnd(QUpload,t);
    if(n>0) {qTiming.subBytes+=n;qTiming.bytes+=n;}
}
static void qNamedCopy(unsigned src,unsigned dst,ptrdiff_t a,ptrdiff_t b,ptrdiff_t n) {
    uint64_t t=qStart(QCopy);
    qTimingGL.namedCopy(src,dst,a,b,n);
    qEnd(QCopy,t);
    if(n>0) qTiming.copyBytes+=n;
}
static void *qTimedRange(unsigned target,ptrdiff_t offset,ptrdiff_t size,unsigned flags) {
    uint64_t t=qStart(QMapRange);
    int saved=0;
    unsigned actual=qMGBorrow(target,&saved);
    void *p=qTimingGL.map(actual,offset,size,flags);
    qMGRestore(target,actual,saved);
    if(qTimingGL.mgInteger && (!p || (actual!=target && !qTiming.mgMaps++)))
        LOG("Q15A MG_MAP target=0x%x actual=0x%x tbo=%u saved=%d offset=%td size=%td flags=0x%x ok=%d",
            target,actual,qMGTexture,saved,offset,size,flags,p!=NULL);
    if(p && (flags&2)) qMarkWrite(target,offset,size);
    qEnd(QMapRange,t);
    return p;
}
static void qTimedClear(unsigned mask) {
    uint64_t t=qStart(QClear);
    qTimingGL.clear(mask);
    qEnd(QClear,t);
}
// Draws can run thousands of times per frame. Count without timers or GL queries.
static inline void qTimedTexSubImage2D(unsigned,int,int,int,int,int,unsigned,unsigned,const void *);
#include "QuartzAtlas.h"
static void qBindBuffer(unsigned target,unsigned id) {
    if(target==0x88EC && qa.ready) {qaFlush();qa.known=0;}
    qTimingGL.bindBuffer(target,id);
    if(target==0x8892) qLedger.array=id;
    if(target==0x8893) qLedger.element=id;
}
static inline void qCountDraw(int n,int instances) {
    if(qa.dirty) qaFlush();
    qTiming.draws++;
    if(n>0 && instances>0) qTiming.elements+=(uint64_t)n*instances;
}
static void qTimedBufferData(unsigned target,ptrdiff_t size,const void * data,unsigned usage) {
    uint64_t t=qStart(QAllocate);
    int saved=0;
    unsigned actual=qMGBorrow(target,&saved);
    qTimingGL.bufferData(actual,size,data,usage);
    if(actual!=target) qmForget(qMGTexture);
    qMGRestore(target,actual,saved);
    if(qTimingGL.zink) qbResize(target==0x8892?qLedger.array:target==0x8893?qLedger.element:0,size);
    if(size>0) qTiming.dataBytes+=size;
    qMarkWrite(target,0,size);
    qEnd(QAllocate,t);
}
static inline void qTimedTexSubImage2D(unsigned target,int level,int x,int y,int w,int h,unsigned fmt,unsigned type,const void * data) {
    uint64_t t=qStart(QTexture);
    qTimingGL.texSubImage2D(target,level,x,y,w,h,fmt,type,data);
    uint64_t before=qTiming.ns[QTexture];
    qEnd(QTexture,t);
    uint64_t ns=qTiming.ns[QTexture]-before;
    if(w>0 && h>0) {
        qTiming.texels+=(uint64_t)w*h;
        qTiming.tinyTextures+=(w<=16 && h<=16);
    }
    qTiming.mipTextures+=(level>0);
    qTiming.slowTextures+=(ns>=1000000);
    if(ns>qTiming.peakTextureNs) {
        qTiming.peakTextureNs=ns;
        qTiming.peakWidth=w;
        qTiming.peakHeight=h;
        qTiming.peakLevel=level;
    }
}
static void qTimedCopyBufferSubData(unsigned src,unsigned dst,ptrdiff_t a,ptrdiff_t b,ptrdiff_t size) {
    uint64_t t=qStart(QCopy);
    qTimingGL.copyBufferSubData(src,dst,a,b,size);
    if(qTimingGL.mgInteger && qm.ready && dst==QMGWrite) {
        int id=0;
        qTimingGL.mgInteger(dst,&id);
        QMStore *s=qmFind(id);
        if(s) s->dirty=1;
    }
    qMarkWrite(dst,b,size);
    qEnd(QCopy,t);
}
static void qTimedDrawArrays(unsigned mode,int first,int n) {
    qCountDraw(n,1);
    qTimingGL.drawArrays(mode,first,n);
}
static void qTimedDrawElements(unsigned mode,int n,unsigned type,const void * indices) {
    qCountDraw(n,1);
    qTimingGL.drawElements(mode,n,type,indices);
}
static void qTimedDrawElementsBaseVertex(unsigned mode,int n,unsigned type,const void * indices,int base) {
    qCountDraw(n,1);
    if(indexed.available) qIndexedBase(mode,n,type,indices,base);
    else qTimingGL.drawElementsBaseVertex(mode,n,type,indices,base);
}
static void qTimedDrawArraysInstanced(unsigned mode,int first,int n,int count) {
    qCountDraw(n,count);
    qTimingGL.drawArraysInstanced(mode,first,n,count);
}
static void qTimedDrawElementsInstanced(unsigned mode,int n,unsigned type,const void * indices,int count) {
    qCountDraw(n,count);
    qTimingGL.drawElementsInstanced(mode,n,type,indices,count);
}
static void qTimedDrawElementsInstancedBaseVertex(unsigned mode,int n,unsigned type,const void * indices,int count,int base) {
    qCountDraw(n,count);
    qTimingGL.drawElementsInstancedBaseVertex(mode,n,type,indices,count,base);
}
// Initialize before publishing the context, never rewrite dispatch slots
// while LWJGL can use them. Leave foreign or missing entry points alone.
static inline void qPrepareTiming(void *lib,int zink) {
    qTimingGL.zink=zink;
    qTimingGL.mgInteger=NULL;
    qMGTexture=0;
    qTimingGL.upload=dlsym(lib,"glBufferSubData");
    qTimingGL.blit=dlsym(lib,"glBlitFramebuffer");
    qTimingGL.wait=dlsym(lib,"glClientWaitSync");
    qTimingGL.map=dlsym(lib,"glMapBufferRange");
    qTimingGL.bufferData=dlsym(lib,"glBufferData");
    qTimingGL.texSubImage2D=dlsym(lib,"glTexSubImage2D");
    qTimingGL.copyBufferSubData=dlsym(lib,"glCopyBufferSubData");
    qTimingGL.drawArrays=dlsym(lib,"glDrawArrays");
    qTimingGL.drawElements=dlsym(lib,"glDrawElements");
    qTimingGL.drawElementsBaseVertex=dlsym(lib,"glDrawElementsBaseVertex");
    qTimingGL.drawArraysInstanced=dlsym(lib,"glDrawArraysInstanced");
    qTimingGL.drawElementsInstanced=dlsym(lib,"glDrawElementsInstanced");
    qTimingGL.drawElementsInstancedBaseVertex=dlsym(lib,"glDrawElementsInstancedBaseVertex");
    qTimingGL.clear=dlsym(lib,"glClear");
}
static void *qTimedBackend(const char *name,void *original,int translate) {
    if(original) {
#define TIMED(symbol,slot,wrapper) if(original==(void *)qTimingGL.slot && !strcmp(name,#symbol)) return (void *)wrapper;
        if(qTimingGL.zink && !translate) {
            TIMED(glBindBuffer,bindBuffer,qBindBuffer)
            TIMED(glBindVertexArray,bindVao,qBindVao)
            TIMED(glNamedBufferStorage,namedStorage,qNamedStorage)
            TIMED(glMapNamedBufferRange,namedMap,qNamedMap)
            TIMED(glNamedBufferSubData,namedSub,qNamedSub)
            TIMED(glCopyNamedBufferSubData,namedCopy,qNamedCopy)
            TIMED(glGenBuffers,genBuffers,qglGenBuffers)
            TIMED(glGenVertexArrays,genVao,qglGenVertexArrays)
            TIMED(glDeleteBuffers,delBuffers,qglDeleteBuffers)
            TIMED(glDeleteVertexArrays,delVao,qglDeleteVertexArrays)
            TIMED(glNamedBufferData,namedData,qNamedData)
        }
        TIMED(glBufferSubData,upload,qTimedUpload)
        TIMED(glBlitFramebuffer,blit,qTimedBlit)
        TIMED(glClientWaitSync,wait,qTimedWait)
        TIMED(glMapBufferRange,map,qTimedRange)
        TIMED(glClear,clear,qTimedClear)
        TIMED(glBufferData,bufferData,qTimedBufferData)
        TIMED(glTexSubImage2D,texSubImage2D,qTimedTexSubImage2D)
        TIMED(glCopyBufferSubData,copyBufferSubData,qTimedCopyBufferSubData)
        TIMED(glDrawArrays,drawArrays,qTimedDrawArrays)
        TIMED(glDrawElements,drawElements,qTimedDrawElements)
        TIMED(glDrawElementsBaseVertex,drawElementsBaseVertex,qTimedDrawElementsBaseVertex)
        TIMED(glDrawArraysInstanced,drawArraysInstanced,qTimedDrawArraysInstanced)
        TIMED(glDrawElementsInstanced,drawElementsInstanced,qTimedDrawElementsInstanced)
        TIMED(glDrawElementsInstancedBaseVertex,drawElementsInstancedBaseVertex,qTimedDrawElementsInstancedBaseVertex)
#undef TIMED
    }
    return translate ? quartzGLResolve(name,original) : original;
}
static void *mgResolve(const char *name,void *fn) {
    if(fn && fn==(void *)qTimingGL.mgInteger && !strcmp(name,"glGetIntegerv")) return (void *)qMGLimits;
    if(fn && fn==(void *)qTimingGL.mgView && !strcmp(name,"glTexBuffer")) return (void *)qMGView;
    if(fn && qTimingGL.mgUnmap && qTimingGL.bindBuffer && qTimingGL.delBuffers) {
        if(fn==(void *)qTimingGL.bindBuffer && !strcmp(name,"glBindBuffer")) return (void *)qMGBind;
        if(fn==(void *)qTimingGL.mgUnmap && !strcmp(name,"glUnmapBuffer")) return (void *)qMGUnmap;
        if(fn==(void *)qTimingGL.delBuffers && !strcmp(name,"glDeleteBuffers")) return (void *)qMGDelete;
    }
    if(fn && fn==(void *)qTimingGL.wait && !strcmp(name,"glClientWaitSync"))
        return (void *)qMGWait;
    return qTimedBackend(name,fn,0);
}
static void *qTimedResolve(const char *name,void *original) {return qTimedBackend(name,original,1);}
static void qReportTiming(unsigned frames) {
    double divisor=1e6*frames;
    (void)divisor;
    LOG("Q15A GPU_CALL cpu_ms_per_frame upload=%.2f blit=%.2f sync=%.2f map=%.2f clear=%.2f uploads=%u KiB=%llu frames_le_10_17_34_50_over=%u,%u,%u,%u,%u",
        qTiming.ns[QUpload]/divisor,qTiming.ns[QBlit]/divisor,qTiming.ns[QWait]/divisor,
        qTiming.ns[QMapRange]/divisor,qTiming.ns[QClear]/divisor,qTiming.calls[QUpload],
        (unsigned long long)(qTiming.bytes/1024),qTiming.bins[0],qTiming.bins[1],qTiming.bins[2],qTiming.bins[3],qTiming.bins[4]);
    if(qTiming.calls[QUpload])
        LOG("Q15A UPLOAD calls=%u over1ms=%u unaligned=%u unaligned_ms_per_frame=%.3f peak_ms=%.3f target=0x%x bytes=%td offset=%td",
            qTiming.calls[QUpload],qTiming.slowUploads,qTiming.unaligned,
            qTiming.unalignedNs/divisor,qTiming.peakUploadNs/1e6,qTiming.peakTarget,
            qTiming.peakSize,qTiming.peakOffset);
    memset(&qTiming,0,sizeof qTiming);
}
