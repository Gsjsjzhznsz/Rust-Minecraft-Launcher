#pragma once
// MG 2.0.22 stores a samplerBuffer snapshot as a 2D texture on unit 15.
// Keep MG in charge of allocation and initial conversion. Only accelerate
// subsequent aligned writes to known, full-width RGBA32UI rows.
enum { QMWidth=8192, QMStride=16, QM2D=0x0DE1, QMSlots=16 };
typedef struct { unsigned buffer,texture; ptrdiff_t bytes; int dirty; } QMStore;
static _Thread_local QMStore qmStores[QMSlots];
static struct {
    void (*get)(unsigned,int *);
    void (*generate)(int,unsigned *);
    void (*viewBind)(unsigned,unsigned);
    void (*parameter)(unsigned,unsigned,int *);
    void (*store)(unsigned,int);
    void (*buffer)(unsigned,unsigned);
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
    qm.generate=dlsym(mg,"glGenTextures");
    qm.viewBind=dlsym(mg,"glBindTexture");
    qm.parameter=dlsym(es,"glGetBufferParameteriv");
    qm.store=dlsym(es,"glPixelStorei");
    qm.buffer=dlsym(es,"glBindBuffer");
    qm.bind=dlsym(es,"glBindTexture");
    qm.upload=dlsym(es,"glBufferSubData");
    qm.patch=dlsym(es,"glTexSubImage2D");
    qm.drop=dlsym(mg,"glDeleteTextures");
    qm.ready=qm.get && qm.generate && qm.viewBind && qm.parameter && qm.store &&
        qm.buffer && qTimingGL.bindBuffer && qm.bind && qm.upload && qm.patch && qm.drop &&
        qm.upload!=qTimingGL.upload && qm.get!=qTimingGL.mgInteger;
    LOG("Q15A MG_DELTA ready=%d width=%d",qm.ready,QMWidth);
}
// RenderPearl reassigns the same texture name across different heaps.
// Give each live heap one MG-owned view, bounded to 16 x 16 MiB.
static QMStore *qmFind(unsigned id) {
    if(id) for(int i=0;i<QMSlots;i++) if(qmStores[i].buffer==id) return &qmStores[i];
    return NULL;
}
static void qmForget(unsigned id) {
    QMStore *s=qmFind(id);
    if(!s) return;
    if(s->texture && qm.drop) qm.drop(1,&s->texture);
    *s=(QMStore){0};
}
static int qmTerrainView(unsigned id) {
    if(!qm.ready || !id) return 0;
    QMStore *s=qmFind(id);
    if(!s) {
        for(int i=0;i<QMSlots;i++) if(!qmStores[i].buffer) {s=qmStores+i;break;}
        if(!s) {qTiming.mgCapacity++;return 0;}
        int old=0,bytes=0;
        qTimingGL.mgInteger(QMGWrite,&old);
        qTimingGL.bindBuffer(QMGWrite,id);
        qm.parameter(QMGWrite,0x8764,&bytes);
        qTimingGL.bindBuffer(QMGWrite,old);
        if(bytes<=0 || bytes>16*1024*1024 || bytes%(QMWidth*QMStride)) {
            if(!qTiming.mgLayout++) LOG("Q15A MG_LAYOUT buffer=%u bytes=%d",id,bytes);
            return 0;
        }
        unsigned tex=0;
        qm.generate(1,&tex);
        if(!tex) {qTiming.mgCapacity++;return 0;}
        *s=(QMStore){id,tex,bytes,1};
        LOG("Q15A MG_HEAP buffer=%u texture=%u bytes=%d",id,tex,bytes);
    }
    qm.viewBind(QBufferTexture,s->texture);
    if(s->dirty) {
        qTimingGL.mgView(QBufferTexture,QRgba32ui,id);
        s->dirty=0;
        qTiming.mgBuild++;
    } else qTiming.mgReuse++;
    return 1;
}
// Called with the original backing store bound to COPY_WRITE.
static int qmDelta(unsigned buffer,ptrdiff_t off,ptrdiff_t size,const void *data) {
    QMStore *entry=qmFind(buffer);
    if(!qm.ready || !entry || !entry->texture) {qTiming.mgUnknown++;return 0;}
    QMStore s=*entry;
    if(!data || off<0 || size<=0 || (off|size)%QMStride || off>s.bytes || size>s.bytes-off) {
        qTiming.mgRange++;return 0;
    }
    const unsigned keys[]={0x0CF2,0x0CF3,0x0CF4};
    int saved[3]={0},pbo=0;
    qm.get(0x88EF,&pbo);
    if(pbo) qm.buffer(QUnpack,0);
    for(int i=0;i<3;i++) {
        qm.get(keys[i],&saved[i]);
        if(saved[i]) qm.store(keys[i],0);
    }
    if(pbo || saved[0] || saved[1] || saved[2]) qTiming.mgUnpack++;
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
    for(int i=0;i<3;i++) if(saved[i]) qm.store(keys[i],saved[i]);
    if(pbo) qm.buffer(QUnpack,pbo);
    qTiming.mgPartial++;
    qTiming.mgChanged+=size;
    qTiming.mgFullEstimate+=s.bytes;
    return 1;
}
