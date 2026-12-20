#pragma once
// Pixel-pack double buffer. Read the default framebuffer into slot N,
// then map N-1. Mapping supplies the GL completion barrier for that slot.
enum { QPack=0x88EB, QReadFB=0x8CA8 };
static _Thread_local struct {
    void (*get)(unsigned,int *),(*gen)(int,unsigned *),(*del)(int,const unsigned *);
    void (*bind)(unsigned,unsigned),(*fb)(unsigned,unsigned),(*store)(unsigned,int);
    void (*alloc)(unsigned,ptrdiff_t,const void *,unsigned);
    void (*read)(int,int,int,int,unsigned,unsigned,void *);
    void *(*map)(unsigned,ptrdiff_t,ptrdiff_t,unsigned);
    unsigned char (*unmap)(unsigned);
    unsigned ids[2],next,primed,enabled,count;
    uint64_t enqueue,wait,present;
    ptrdiff_t size;
} qr;
static const unsigned qrKeys[]={0x0D02,0x0D03,0x0D04,0x0D05};
static void qrIssue(unsigned slot) {
    int fb=0,state[4];
    qr.get(0x8CAA,&fb);
    if(fb) qr.fb(QReadFB,0);
    for(int i=0;i<4;i++){
        qr.get(qrKeys[i],&state[i]);
        qr.store(qrKeys[i],i==3?4:0);
    }
    qr.bind(QPack,qr.ids[slot]);
    qr.read(0,0,qz.width,qz.height,0x80E1,0x1401,NULL);
    for(int i=0;i<4;i++) qr.store(qrKeys[i],state[i]);
    if(fb) qr.fb(QReadFB,(unsigned)fb);
}
static void qrPrepare(void *lib) {
    memset(&qr,0,sizeof qr);
#define QR_LOAD(field,name) qr.field=dlsym(lib,#name); if(!qr.field) return
    QR_LOAD(get,glGetIntegerv); QR_LOAD(gen,glGenBuffers); QR_LOAD(del,glDeleteBuffers);
    QR_LOAD(bind,glBindBuffer); QR_LOAD(fb,glBindFramebuffer); QR_LOAD(store,glPixelStorei);
    QR_LOAD(alloc,glBufferData); QR_LOAD(read,glReadPixels);
    QR_LOAD(map,glMapBufferRange); QR_LOAD(unmap,glUnmapBuffer);
#undef QR_LOAD
    qr.size=(ptrdiff_t)qz.width*qz.height*4;
    int prev=0;qr.get(0x88ED,&prev);
    qr.gen(2,qr.ids);
    if(qr.ids[0] && qr.ids[1]) {
        for(int i=0;i<2;i++) {
            qr.bind(QPack,qr.ids[i]);
            qr.alloc(QPack,qr.size,NULL,0x88E1);
            qrIssue(i);
            unsigned char *p=qr.map(QPack,0,qr.size,1);
            if(!p) break;
            int red=p[0]==0 && p[1]==0 && p[2]==255;
            if(!qr.unmap(QPack) || !red) break;
            if(i==1) qr.enabled=1;
        }
    }
    qr.bind(QPack,(unsigned)prev);
}
// -1 restores the original synchronous path for this and subsequent frames.
static int qrPresent(void) {
    uint64_t start=quartzNowNs();
    int prev=0;qr.get(0x88ED,&prev);
    unsigned write=qr.next;
    qrIssue(write);
    qr.next^=1;
    if(!qr.primed) {
        qr.primed=1;
        qr.bind(QPack,(unsigned)prev);
        return 2;
    }
    uint64_t issued=quartzNowNs();
    qr.bind(QPack,qr.ids[qr.next]);
    const void *p=qr.map(QPack,0,qr.size,1);
    uint64_t mapped=quartzNowNs();
    int ok=-1;
    if(p) {
        ok=qz.show(qz.view,p,qz.width,qz.height,1);
        if(!qr.unmap(QPack)) ok=-1;
    }
    qr.bind(QPack,(unsigned)prev);
    qr.enqueue+=issued-start;qr.wait+=mapped-issued;qr.present+=quartzNowNs()-mapped;
    qr.count++;
    return ok;
}
