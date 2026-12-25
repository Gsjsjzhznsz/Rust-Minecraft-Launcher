#pragma once
// MG 2.0.22 stores a samplerBuffer snapshot as a 2D texture on unit 15.
// Keep MG in charge of allocation and initial conversion. Only accelerate
// subsequent aligned writes to known, full-width RGBA32UI rows.
enum { QMWidth=8192, QMStride=16, QM2D=0x0DE1, QMSlots=128 };
typedef struct { unsigned buffer,texture; ptrdiff_t bytes; } QMStore;
static _Thread_local QMStore qmStores[QMSlots];
static struct {
    void (*get)(unsigned,int *);
    void (*active)(unsigned);
    void (*bind)(unsigned,unsigned);
    void (*upload)(unsigned,ptrdiff_t,ptrdiff_t,const void *);
    void (*patch)(unsigned,int,int,int,int,int,unsigned,unsigned,const void *);
    void (*drop)(int,const unsigned *);
    int ready;
} qm;
static inline void qmPrepare(void *mg) {
    memset(qmStores,0,sizeof qmStores);
    memset(&qm,0,sizeof qm);
    void *es=dlopen("@rpath/libGLESv2.framework/libGLESv2",RTLD_NOW|RTLD_LOCAL);
    if(!es) return;
    qm.get=dlsym(es,"glGetIntegerv");
    qm.active=dlsym(es,"glActiveTexture");
    qm.bind=dlsym(es,"glBindTexture");
    qm.upload=dlsym(es,"glBufferSubData");
    qm.patch=dlsym(es,"glTexSubImage2D");
    qm.drop=dlsym(mg,"glDeleteTextures");
    qm.ready=qm.get && qm.active && qm.bind && qm.upload && qm.patch && qm.drop &&
        qm.upload!=qTimingGL.upload && qm.get!=qTimingGL.mgInteger;
    LOG("Q14G MG_DELTA ready=%d width=%d",qm.ready,QMWidth);
}
static void qmDeleteTextures(int count,const unsigned *ids) {
    for(int i=0;ids && i<count;i++) if(ids[i])
        for(int j=0;j<QMSlots;j++) if(qmStores[j].texture==ids[i]) qmStores[j].texture=0;
    qm.drop(count,ids);
}
static void qmTrack(unsigned buffer,unsigned format) {
    QMStore *s=&qmStores[buffer%QMSlots];
    if(!qm.ready || !buffer || s->buffer!=buffer) return;
    s->texture=0;
    if(format!=QRgba32ui || s->bytes<=0 || s->bytes%(QMWidth*QMStride)) return;
    int unit=0,tex=0;
    qm.get(0x84E0,&unit);
    qm.active(0x84C0+15);
    qm.get(0x8069,&tex);
    qm.active(unit);
    if(!tex) return;
    for(int j=0;j<QMSlots;j++) if(qmStores[j].texture==(unsigned)tex) qmStores[j].texture=0;
    s->texture=tex;
}
// Called while Q14E has the backing buffer bound to COPY_WRITE.
// Any foreign unpack state or unknown lifetime takes MG's original path.
static int qmDelta(unsigned buffer,ptrdiff_t off,ptrdiff_t size,const void *data) {
    QMStore s=qmStores[buffer%QMSlots];
    if(!qm.ready || !buffer || s.buffer!=buffer || !s.texture || !data ||
       off<0 || size<=0 || (off|size)%QMStride || off>s.bytes || size>s.bytes-off) return 0;
    const unsigned keys[]={0x88EF,0x0CF2,0x0CF3,0x0CF4};
    for(unsigned i=0;i<sizeof keys/sizeof *keys;i++) {
        int v=-1; qm.get(keys[i],&v);
        if(v) return 0;
    }
    int old=0;
    qm.get(0x8069,&old);
    qm.upload(QMGWrite,off,size,data);
    if((unsigned)old!=s.texture) qm.bind(QM2D,s.texture);
    const unsigned char *src=data;
    ptrdiff_t pos=off/QMStride,left=size/QMStride;
    while(left>0) {
        int x=pos%QMWidth, y=pos/QMWidth;
        int w=left<QMWidth-x?(int)left:QMWidth-x;
        int h=w==QMWidth?(int)(left/QMWidth):1;
        qm.patch(QM2D,0,x,y,w,h,0x8D99,0x1405,src);
        ptrdiff_t n=(ptrdiff_t)w*h;
        src+=n*QMStride; pos+=n; left-=n;
    }
    if((unsigned)old!=s.texture) qm.bind(QM2D,old);
    qTiming.mgPartial++;
    qTiming.mgChanged+=size;
    qTiming.mgFullEstimate+=s.bytes;
    return 1;
}
