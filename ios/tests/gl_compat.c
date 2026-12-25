#define _POSIX_C_SOURCE 200809L
#include <assert.h>
#include <stdio.h>
#define LOG(...) ((void)0)
#include "QuartzGLCompat.h"
#include "QuartzSettings.h"
#include <stdint.h>
#include "QuartzGLTiming.h"
#include "QuartzUploads.h"
#include "QuartzPerf.h"
static unsigned attribute(void *d,int key,intptr_t *n) {
    assert(key==0x3465); *n=2; return 1;
}
static const char *feature(void *d,int key,int index) {
    if(index==0) return "other";
    return key==0x3460?QUARTZ_STAGE_FEATURE:"enabled";
}
static uint64_t quartzNowNs(void) { static uint64_t t; return ++t; }
static unsigned mapFlags;
static void *mapStub(unsigned id,ptrdiff_t off,ptrdiff_t n,unsigned flags) {
    assert(id==17 && off==16 && n==8);
    mapFlags=flags;
    return &mapFlags;
}
static unsigned waitStub(void *s,unsigned flags,uint64_t timeout) {
    assert(s && flags==1 && timeout==UINT64_MAX);
    return 0x911C;
}
static unsigned blits,queries;
static void blitStub(int x,int y,int r,int b,int dx,int dy,int dr,int db,unsigned mask,unsigned filter) {
    assert(dr==640 && db==480 && filter==0x2600);
    ++blits;
}
static void bindingStub(unsigned key,int *v) {
    assert(key==0x8CAA || key==0x8CA6);
    *v=key==0x8CAA?7:0;
    ++queries;
}
static unsigned waitStep;
static unsigned mgWaitStub(void *s,unsigned flags,uint64_t timeout) {
    assert(s);
    if(timeout==0 || timeout==123) { assert(!flags); return 0x911B; }
    assert(timeout==50000000);
    assert(flags==(waitStep==1?0:1));
    unsigned results[]={0x911B,0x911C,0x911D,0x911A};
    return results[waitStep++];
}
static void uploadStub(unsigned target,ptrdiff_t offset,ptrdiff_t size,const void *data) {
    assert(target==0x8892 && offset==12 && size==32 && data);
}

static unsigned char bytes[16];
static int size=16;
static void parameter(unsigned target,unsigned key,int *out) {
    assert(target==0x8893 && key==0x8764);
    *out=size;
}
static void *range(unsigned target,ptrdiff_t offset,ptrdiff_t count,unsigned flags) {
    assert(target==0x8893 && offset==0 && count==16 && flags>=1 && flags<=3);
    return bytes;
}
static unsigned char unmap(unsigned target) { return target==0x8893; }
static void testOutputArrays(void) {
    const char *src="layout(location=0) out highp vec4 target [ 2 ];\n"
        "void main(){if(false)return;for(int i=0;i<2;++i) target[i][1]=1.;}";
    char *s=qFragmentArray(src);
    assert(s && strstr(s,"out highp vec4 target [ 2 ];"));
    assert(strstr(s,"target[0]=quartzStageOut[0]") && strstr(s,"target[1]=quartzStageOut[1]"));
    assert(strstr(s,"void main(){quartzShade();"));
    free(s);
    assert(!qFragmentArray("out vec4 a[2]; void main(){a[1]=vec4(0.);}"));
    assert(!qFragmentArray("/*out vec4 a[2];*/ void main(){a[i]=vec4(0.);}"));
    assert(!qFragmentArray("out vec4 a[2]; void main(){ba[i]=vec4(0.);}"));
    assert(!qFragmentArray("out vec4 a[10000]; void main(){a[i]=vec4(0.);}"));
    assert(!qFragmentArray("out vec4 a[2]; /*"));
}
// Simulate a backend that drops texture-buffer binds but tracks COPY_WRITE.
static unsigned copySlot=42;
static void mgBind(unsigned target,unsigned id) {
    if(target==QMGWrite) copySlot=id;
}
static void mgGet(unsigned key,int *id) {assert(key==QMGWrite); *id=(int)copySlot;}
static void mgData(unsigned target,ptrdiff_t bytes,const void *p,unsigned usage) {
    assert(target==QMGWrite && copySlot==9 && bytes==32 && !p && usage==0x88e8);
}
static void *mgMap(unsigned target,ptrdiff_t off,ptrdiff_t len,unsigned flags) {
    assert(target==QMGWrite && copySlot==9 && off==0 && flags==2);
    return len==32 ? &mapFlags : NULL;
}
static unsigned char mgEnd(unsigned target) {assert(target==QMGWrite && copySlot==9); return 1;}
static void mgDrop(int count,const unsigned *ids) {assert(count==1 && *ids==9);}
static void testMGTexture(void) {
    qTimingGL.bindBuffer=mgBind;
    qTimingGL.mgInteger=mgGet;
    qTimingGL.delBuffers=mgDrop;
    qTimingGL.mgUnmap=mgEnd;
    qTimingGL.bufferData=mgData;
    qTimingGL.map=mgMap;
    assert(mgResolve("glBindBuffer",mgBind)==(void *)qMGBind);
    assert(mgResolve("glUnmapBuffer",mgEnd)==(void *)qMGUnmap);
    assert(mgResolve("glDeleteBuffers",mgDrop)==(void *)qMGDelete);
    assert(mgResolve("glMapBufferRange",mgMap)==(void *)qTimedRange);
    qMGBind(QBufferTexture,9);
    qTimedBufferData(QBufferTexture,32,NULL,0x88e8);
    assert(copySlot==42);
    qMGBind(QBufferTexture,0);
    assert(!qMGTexture);
    qMGBind(QBufferTexture,9);
    assert(!qTimedRange(QBufferTexture,0,33,2) && copySlot==42);
    assert(qTimedRange(QBufferTexture,0,32,2)==&mapFlags && copySlot==42);
    assert(qMGUnmap(QBufferTexture) && copySlot==42);
    qMGDelete(1,(unsigned[]){9});
    assert(!qMGTexture);
}
static int rawLimit,textureSide,viewCalls;
static void mgLimitStub(unsigned key,int *out) {
    if(key==QMaxTexels) { if(rawLimit) *out=rawLimit; }
    else if(key==0x0D33) *out=textureSide;
    else *out=123;
}
static void mgViewStub(unsigned target,unsigned format,unsigned id) {
    assert(target==QBufferTexture && format==QRgba32ui && id==9);
    viewCalls++;
}
static void testMGLimits(void) {
    qTimingGL.mgInteger=mgLimitStub;
    qTimingGL.mgView=mgViewStub;
    assert(mgResolve("glGetIntegerv",mgLimitStub)==(void *)qMGLimits);
    assert(mgResolve("glTexBuffer",mgViewStub)==(void *)qMGView);
    int value=777;
    textureSide=8192;
    qMGLimits(QMaxTexels,&value); assert(value==1048576);
    rawLimit=65536;
    qMGLimits(QMaxTexels,&value); assert(value==65536);
    rawLimit=0; textureSide=4096;
    qMGLimits(QMaxTexels,&value); assert(value==0);
    qMGLimits(0x821b,&value); assert(value==123);
    qMGView(QBufferTexture,QRgba32ui,9);
    qMGView(QBufferTexture,QRgba32ui,9);
    assert(viewCalls==2);
    textureSide=16384; qTimingGL.mgView=NULL;
    qMGLimits(QMaxTexels,&value); assert(value==0);
}
static unsigned skipRows=3;
static unsigned deltaTexture=13,deltaCalls,deltaBytes,deltaPbo;
static unsigned char pixels[QMWidth*QMStride*2];
static void deltaGet(unsigned key,int *out) {
    *out=key==0x8069?deltaTexture:key==0x88EF?deltaPbo:key==0x0CF3?skipRows:0;
}
static void deltaBind(unsigned target,unsigned texture) {
    assert(target==QM2D); deltaTexture=texture;
}
static void deltaUpload(unsigned target,ptrdiff_t off,ptrdiff_t size,const void *data) {
    assert(target==QMGWrite && off==(QMWidth-1)*16 && size==sizeof pixels && data==pixels);
}
static void deltaPatch(unsigned target,int level,int x,int y,int w,int h,unsigned fmt,unsigned type,const void *data) {
    assert(!skipRows && !deltaPbo);
    assert(target==QM2D && deltaTexture==8 && !level && fmt==0x8D99 && type==0x1405);
    assert(data==pixels+deltaBytes && x+w<=QMWidth && w>0 && h>0);
    assert((x+y*QMWidth)*16==(QMWidth-1)*16+deltaBytes);
    deltaCalls++; deltaBytes+=w*h*16;
}
static unsigned heapTex=7,heapBound,heapDrops;
static void heapGen(int n,unsigned *tex) {assert(n==1); *tex=++heapTex;}
static void heapBind(unsigned target,unsigned tex) {assert(target==QBufferTexture);heapBound=tex;}
static void heapDrop(int n,const unsigned *tex) {assert(n==1 && *tex>=8);heapDrops++;}
static void heapParameter(unsigned t,unsigned k,int *out) {
    assert(t==QMGWrite && k==0x8764); *out=4*QMWidth*16;
}
static void heapBuffer(unsigned t,unsigned id) {assert(t==QUnpack);deltaPbo=id;}
static void heapStore(unsigned k,int value) {assert(k==0x0CF3);skipRows=value;}
static void heapView(unsigned t,unsigned f,unsigned id) {
    assert(t==QBufferTexture && f==QRgba32ui && (id==9 || id==9+QMSlots));
}
static void testDelta(void) {
    qm.ready=1; qm.get=deltaGet; qm.bind=deltaBind; qm.upload=deltaUpload; qm.patch=deltaPatch;
    qm.generate=heapGen; qm.viewBind=heapBind; qm.drop=heapDrop; qm.parameter=heapParameter;
    qm.buffer=heapBuffer; qm.store=heapStore; qTimingGL.mgInteger=mgGet; qTimingGL.mgView=heapView;
    assert(qmTerrainView(9) && heapBound==8);
    assert(qmTerrainView(9+QMSlots) && heapBound==9);
    assert(qmTerrainView(9) && heapBound==8 && qTiming.mgReuse==1);
    qmFind(9)->dirty=1;
    assert(qmTerrainView(9) && qTiming.mgBuild==3);
    qmForget(9+QMSlots);
    assert(!qmDelta(9,1,16,pixels) && !qmDelta(9,4*QMWidth*16,16,pixels));
    assert(!qmDelta(9+QMSlots,0,16,pixels));
    deltaPbo=1;
    assert(qmDelta(9,(QMWidth-1)*16,sizeof pixels,pixels));
    assert(deltaPbo==1 && skipRows==3);
    assert(deltaTexture==13 && deltaCalls==3 && deltaBytes==sizeof pixels);
    qMGDelete(1,(unsigned[]){9});
    assert(heapDrops==2 && !qmDelta(9,0,16,pixels));
}
int main(void) {
    testOutputArrays();
    const char *modern[]={"26","26.1","26.1.2","26.2","26.3","26.4-pre-1","27.0","100.1"};
    const char *legacy[]={NULL,"","1.20.1","1.21.11","25.99","26w01a","26.x","x26.1"};
    for(size_t i=0;i<sizeof modern/sizeof *modern;i++) assert(quartzStageTarget(modern[i]));
    for(size_t i=0;i<sizeof legacy/sizeof *legacy;i++) assert(!quartzStageTarget(legacy[i]));
    const char *on="ANGLE_FEATURE_OVERRIDES_ENABLED", *off="ANGLE_FEATURE_OVERRIDES_DISABLED";
    setenv(on,"first:second",1);
    setenv(off,QUARTZ_STAGE_FEATURE ":other",1);
    assert(!strcmp(quartzAngleUploads("1.20.1"),"external-default") && !strcmp(getenv(on),"first:second"));
    for(int i=0;i<2;i++) {
        assert(!strcmp(quartzAngleUploads("26.4"),"staged-requested"));
        assert(!strcmp(getenv(on),"first:second:" QUARTZ_STAGE_FEATURE));
        assert(!strcmp(getenv(off),"other"));
    }
    unsetenv(on); unsetenv(off);
    assert(!strcmp(quartzAngleUploads("1.20.1"),"driver-default"));
    assert(!strcmp(quartzAngleUploads("26.4"),"staged-requested"));
    assert(!strcmp(getenv(on),QUARTZ_STAGE_FEATURE) && !getenv(off));
    assert(!strcmp(quartzUploadStatus(NULL,attribute,feature),"enabled"));
    assert(!strcmp(quartzUploadStatus(NULL,NULL,feature),"unknown"));
    QuartzDistribution dist={0};
    for(int i=1;i<=100;i++) qCollect(&dist,(uint64_t)i*1000000,60);
    assert(qPercentile(&dist,50)==50 && qPercentile(&dist,95)==95 && qPercentile(&dist,99)==99);
    assert(dist.over50==50 && dist.overBudget==84 && dist.over100==0);
    unsigned char hid[256]={0};
    assert(qPhase(0x34001,hid)==0 && qPhase(0x34003,hid)==1);
    hid[26]=1;
    assert(qPhase(0x34001,hid)==0 && qPhase(0x34003,hid)==2);
    qCountDraw(123,4);
    assert(qTiming.draws==1 && qTiming.elements==492);
    char frame[512];
    const char *saved="version:4903\r\nenableVsync:false\nrenderDistance:16\nmaxFps:260";
    const char *expected="version:4903\r\nenableVsync:true\nrenderDistance:16\nmaxFps:120";
    size_t n=quartzRestoreSync(frame,saved,strlen(saved));
    assert(n==strlen(expected) && !memcmp(frame,expected,n));
    assert(!quartzRestoreSync(frame,expected,n));
    assert(!quartzRestoreSync(frame,"maxFps:260",10));
    char opt[]="maxFps:120\r\n", privateOpt[]="lastServer:123", bad[]="guiScale:abc";
    assert(quartzGraphicsOption(opt) && !strcmp(opt,"maxFps:120"));
    assert(!quartzGraphicsOption(privateOpt) && !quartzGraphicsOption(bad));
    (void)quartzChooseDialect;
    assert(!strcmp(qBody("#version 150\r\nflat out vec4 v;"),"flat out vec4 v;"));
    assert(!qBody("#version 1500\n"));
    assert(!qBody("#version 300 es\n"));
    (void)quartzGLPrepare;
    qgl.parameter=parameter;
    qgl.range=range;
    qgl.unmap=unmap;
    assert(quartzGLResolve("glMapBuffer",NULL)==(void *)qMap);
    assert(quartzGLResolve("glDrawArrays",bytes)==bytes);
    unsigned char *write=qMap(0x8893,0x88B9);
    write[15]=42;
    assert(qUnmap(0x8893));
    assert(((unsigned char *)qMap(0x8893,0x88B8))[15]==42);
    assert(qUnmap(0x8893));
    assert(!qMap(0x8893,0));
    size=0;
    assert(!qMap(0x8893,0x88B9));
    qgl.maximum=16384;
    int width=-1;
    for(int n=32768;n>=16384;n/=2) {
        qImage(0x8064,0,6408,n,n,0,6408,5121,NULL);
        qLevel(0x8064,0,0x1000,&width);
        assert(width==(n==16384?n:0));
    }
    QDrawTrace trace={0};
    qbObserve(&trace,100000,1); qbObserve(&trace,50000,2); qbObserve(&trace,96000,3);
    assert(trace.dips==1 && trace.frame==2 && trace.totalBefore==100000 && trace.mid==50000 && trace.next==96000);
    qbObserve(&trace,20000,4); qbObserve(&trace,19000,5);
    assert(trace.dips==1);
    qbReset(1);
    qbResize(3,512); qbResize(5,256); qbResize(3,128);
    assert(qLedger.live==384 && qLedger.peak==768 && qLedger.objects==2);
    qbResize(QBufferLimit,4096); qbResize(0,128);
    assert(qLedger.misses==2 && qLedger.unknownBytes==4224);
    qLedger.array=3;
    qbDelete(3,(unsigned[]){3,3,0});
    assert(!qLedger.array && qLedger.objects==1 && qLedger.live==256);
    qbReset(0);
    qTimingGL.namedMap=mapStub;
    qNamedMap(17,16,8,0x22); assert(mapFlags==0x22);
    qTimingGL.zink=1;
    qNamedMap(17,16,8,0x22); assert(mapFlags==2);
    qNamedMap(17,16,8,0xE2); assert(mapFlags==0xE2);
    qNamedMap(17,16,8,1); assert(mapFlags==1 && qTiming.ordered==1);
    qTimingGL.zink=0;
    qTimingGL.wait=waitStub;
    qTimingGL.upload=uploadStub;
    assert(qTimedResolve("glClientWaitSync",NULL)==NULL);
    assert(qTimedResolve("glClientWaitSync",waitStub)==(void *)qTimedWait);
    assert(qTimedWait(bytes,1,UINT64_MAX)==0x911C);
    assert(qTimedResolve("glBufferSubData",uploadStub)==(void *)qTimedUpload);
    qTimedUpload(0x8892,12,32,frame);
    assert(qTiming.unaligned==0 && qTiming.peakOffset==12 && qTiming.peakSize==32);
    assert(qTiming.bytes==32 && qTiming.ns[QWait]==1 && qTiming.calls[QUpload]==1);
    assert(!strcmp(qStageNames[atomic_load(&qCurrentStage)],"other"));
    qReportTiming(1);
    assert(!qTiming.bytes && !qTiming.calls[QWait]);
    qTimingGL.wait=mgWaitStub;
    assert(mgResolve("glClientWaitSync",mgWaitStub)==(void *)qMGWait);
    assert(mgResolve("glClientWaitSync",NULL)==NULL);
    assert(qTimedResolve("glClientWaitSync",mgWaitStub)==(void *)qTimedWait);
    assert(qMGWait(bytes,0,0)==0x911B && qMGWait(bytes,0,123)==0x911B);
    assert(qMGWait(bytes,0,INT64_MAX)==0x911C && waitStep==2);
    assert(qMGWait(bytes,1,INT64_MAX)==0x911D);
    assert(qMGWait(bytes,0,INT64_MAX)==0x911A);
    assert(qTiming.blockingWaits==3 && qTiming.waitSlices==4 && qTiming.failedWaits==1);
    qTimingGL.blit=blitStub;
    assert(mgResolve("glBlitFramebuffer",blitStub)==(void *)qTimedBlit);
    qTimedBlit(0,0,640,480,0,0,640,480,0x4000,0x2600);
    qTimingGL.mgInteger=bindingStub;
    qTimedBlit(0,0,640,480,0,0,640,480,0x100,0x2600);
    for(int i=0;i<2;i++) qTimedBlit(0,0,640,480,0,0,640,480,0x4000,0x2600);
    assert(blits==4 && queries==2 && qTiming.colorBlits==2);
    assert(qTiming.readFbo==7 && qTiming.drawFbo==0 && qTiming.blitWidth==640 && qTiming.blitHeight==480);
    testMGTexture();
    testMGLimits();
    testDelta();
    puts("GL compatibility OK");
}
