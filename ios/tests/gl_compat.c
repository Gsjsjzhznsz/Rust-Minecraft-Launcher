#include <assert.h>
#include <stdio.h>
#define LOG(...) ((void)0)
#include "QuartzGLCompat.h"
#include "QuartzSettings.h"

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
int main(void) {
    char frame[512],again[512];
    const char *saved="version:4903\r\nenableVsync:true\nrenderDistance:16\nmaxFps:120\nmaxFps:60";
    size_t n=quartzFrameOptions(frame,saved,strlen(saved),25);
    assert(!strcmp(frame,"version:4903\r\nrenderDistance:16\nenableVsync:false\nmaxFps:260\n"));
    assert(n==quartzFrameOptions(again,frame,n,25) && !strcmp(frame,again));
    quartzFrameOptions(frame,NULL,0,21);
    assert(!strcmp(frame,"version:4671\nenableVsync:false\nmaxFps:260\n"));
    assert(quartzWorldWorkers(6)==3 && quartzWorldWorkers(8)==4);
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
    puts("GL compatibility OK");
}
