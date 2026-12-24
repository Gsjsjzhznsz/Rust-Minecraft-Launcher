#pragma once
// Only retain frequently updated, client-filled textures on the GL thread.
typedef struct {unsigned id,hits,first,skip;} QHistory;
typedef struct {
    unsigned id,last;
    int level,w,h,left,top,right,bottom;
    unsigned char *pixels;
} QAtlasLevel;
enum { QAtlasCap=128, QAtlasBytes=12*1024*1024 };
static _Thread_local struct {
    void (*bind)(unsigned,unsigned);
    void (*active)(unsigned);
    void (*buffer)(unsigned,unsigned);
    void (*store)(unsigned,int);
    void (*integer)(unsigned,int *);
    void (*image)(unsigned,int,int,int,int,int,unsigned,unsigned,const void *);
    void (*remove)(int,const unsigned *);
    void (*mips)(unsigned);
    void (*attach)(unsigned,unsigned,unsigned,unsigned,int);
    void (*copy)(unsigned,int,int,int,int,int,int,int);
    void (*unit)(unsigned,unsigned);
    void (*units)(unsigned,int,const unsigned *);
    void (*namedSub)(unsigned,int,int,int,int,int,unsigned,unsigned,const void *);
    void (*read)(unsigned,int,unsigned,unsigned,void *);
    QAtlasLevel levels[QAtlasCap];
    int row,skipX,skipY,align,unpack,ready,dirty,known;
    void (*level)(unsigned,int,unsigned,int *);
    QHistory history[256];
    unsigned frame,admitted,rejected,full,evictions,unsupported;
    unsigned bound,bytes,queued,sent,miss;
    uint64_t written;
} qa;
static void qaDrop(unsigned id) {
    if(id && qa.history[id%256].id==id) qa.history[id%256]=(QHistory){0};
    for(int i=0;i<QAtlasCap;i++) {
        QAtlasLevel *m=&qa.levels[i];
        if(m->pixels && (!id || m->id==id)) {
            qa.bytes-=4*m->w*m->h;
            free(m->pixels);
            memset(m,0,sizeof *m);
        }
    }
}
static void qaFlush(void) {
    if(!qa.dirty) return;
    qa.store(0x0CF3,0);qa.store(0x0CF4,0);qa.store(0x0CF5,1);
    for(int i=0;i<QAtlasCap;i++) {
        QAtlasLevel *m=&qa.levels[i];
        if(!m->right) continue;
        int w=m->right-m->left,h=m->bottom-m->top;
        qa.store(0x0CF2,m->w);
        qTimedTexSubImage2D(0x0DE1,m->level,m->left,m->top,w,h,0x1908,0x1401,
            m->pixels+4*(m->top*m->w+m->left));
        qa.sent++; qa.written+=(uint64_t)w*h*4;
        m->right=m->bottom=0;
    }
    qa.store(0x0CF2,qa.row);qa.store(0x0CF3,qa.skipY);
    qa.store(0x0CF4,qa.skipX);qa.store(0x0CF5,qa.align);
    qa.dirty=0;
}
static void qaState(void) {
    if(qa.known) return;
    int id=0;
    qa.integer(0x8069,&id);qa.bound=(unsigned)id;
    qa.integer(0x88EF,&qa.unpack);
    qa.integer(0x0CF2,&qa.row);qa.integer(0x0CF3,&qa.skipY);
    qa.integer(0x0CF4,&qa.skipX);qa.integer(0x0CF5,&qa.align);
    qa.known=1;
}
static void qaStore(unsigned key,int value) {
    qa.store(key,value);
    if(value<0) return;
    if(key==0x0CF2) qa.row=value;
    if(key==0x0CF3) qa.skipY=value;
    if(key==0x0CF4) qa.skipX=value;
    if(key==0x0CF5 && (value==1 || value==2 || value==4 || value==8)) qa.align=value;
}
static void qaBind(unsigned target,unsigned id) {
    if(target==0x0DE1 && (!qa.known || qa.bound!=id)) {qaFlush();qa.known=0;}
    qa.bind(target,id);
}
static void qaActive(unsigned unit) {qaFlush();qa.known=0;qa.active(unit);}
static void qaBuffer(unsigned target,unsigned id) {
    if(target==0x88EC) {qaFlush();qa.known=0;}
    qa.buffer(target,id);
    if(target==0x8892) qLedger.array=id;
    if(target==0x8893) qLedger.element=id;
}
static void qaImage(unsigned target,int level,int internal,int w,int h,int border,unsigned fmt,unsigned type,const void *p) {
    qaFlush();
    qa.image(target,level,internal,w,h,border,fmt,type,p);
    if(target!=0x0DE1) return;
    qaState();
    if(qa.bound) qaDrop(qa.bound);
}
// Reserve mirrors for textures updated across multiple frames. Snapshot once
// on admission so earlier uploads and gaps between dirty rectangles survive.
static QAtlasLevel *qaAdmit(int level) {
    if(!qa.bound || level<0 || level>12) return NULL;
    QHistory *h=&qa.history[qa.bound%256];
    if(h->id!=qa.bound) *h=(QHistory){.id=qa.bound,.first=qa.frame};
    if(h->hits<32) h->hits++;
    if(h->hits<32 || h->first==qa.frame || (h->skip&(1u<<level))) return NULL;
    int w=0,height=0,internal=0,pack=0;
    qa.integer(0x88ED,&pack);
    if(pack) return NULL;
    qa.level(0x0DE1,level,0x1000,&w);
    qa.level(0x0DE1,level,0x1001,&height);
    qa.level(0x0DE1,level,0x1003,&internal);
    if(w<=0 || height<=0 || w>2048 || height>2048 ||
       (internal!=0x8058 && internal!=0x1908) || 4u*w*height>QAtlasBytes) {
        h->skip|=1u<<level;
        if(++qa.rejected<=8) LOG("Q13N ATLAS_SKIP id=%u level=%d size=%dx%d format=%x",qa.bound,level,w,height,internal);
        return NULL;
    }
    unsigned bytes=4u*w*height;
    QAtlasLevel *slot=NULL;
    for(;;) {
        QAtlasLevel *old=NULL;
        for(int i=0;i<QAtlasCap;i++) {
            QAtlasLevel *m=&qa.levels[i];
            if(!m->pixels) slot=m;
            else if(m->id!=qa.bound && qa.frame-m->last>2 && (!old || m->last<old->last)) old=m;
        }
        if(slot && bytes<=QAtlasBytes-qa.bytes) break;
        if(!old) {qa.full++;return NULL;}
        qaDrop(old->id);
        qa.evictions++;
    }
    unsigned char *pixels=calloc(1,bytes);
    if(!pixels) return NULL;
    const unsigned keys[]={0x0D02,0x0D03,0x0D04,0x0D05};
    int saved[4];
    for(int i=0;i<4;i++){
        qa.integer(keys[i],saved+i);
        qa.store(keys[i],i==3?1:0);
    }
    qa.read(0x0DE1,level,0x1908,0x1401,pixels);
    for(int i=0;i<4;i++) qa.store(keys[i],saved[i]);
    *slot=(QAtlasLevel){.id=qa.bound,.level=level,.w=w,.h=height,.pixels=pixels,.last=qa.frame};
    qa.bytes+=bytes;
    if(++qa.admitted<=16) LOG("Q13N ATLAS_ACTIVE id=%u level=%d size=%dx%d bytes=%u",qa.bound,level,w,height,qa.bytes);
    return slot;
}
static void qaSub(unsigned target,int level,int x,int y,int w,int h,unsigned fmt,unsigned type,const void *p) {
    if(target==0x0DE1) {
        qaState();
        if(!qa.unpack && p && fmt==0x1908 && type==0x1401 && w>0 && h>0 && x>=0 && y>=0) {
            QAtlasLevel *m=NULL;
            for(int i=0;i<QAtlasCap;i++) {
                QAtlasLevel *item=&qa.levels[i];
                if(item->pixels && item->id==qa.bound && item->level==level){m=item;break;}
            }
            if(!m) m=qaAdmit(level);
            if(m && x<=m->w-w && y<=m->h-h) {
                m->last=qa.frame;
                size_t stride=((size_t)(qa.row?qa.row:w)*4+qa.align-1)&~(size_t)(qa.align-1);
                const unsigned char *src=(const unsigned char *)p+(size_t)qa.skipY*stride+(size_t)qa.skipX*4;
                for(int r=0;r<h;r++) memcpy(m->pixels+4*((y+r)*m->w+x),src+r*stride,4*w);
                if(!m->right || x<m->left) m->left=x;
                if(!m->bottom || y<m->top) m->top=y;
                if(x+w>m->right) m->right=x+w;
                if(y+h>m->bottom) m->bottom=y+h;
                qa.dirty=1;qa.queued++;
                return;
            }
            if(!m) {
                qa.miss++;
                qTimedTexSubImage2D(target,level,x,y,w,h,fmt,type,p);
                return;
            }
        }
        qaFlush();
        if(++qa.unsupported<=6) LOG("Q13N ATLAS_DIRECT fmt=%x type=%x pbo=%d",fmt,type,qa.unpack);
        if(qa.bound) qaDrop(qa.bound);
    }
    qa.miss++;
    qTimedTexSubImage2D(target,level,x,y,w,h,fmt,type,p);
}
static void qaDelete(int n,const unsigned *ids) {
    qaFlush();qa.known=0;
    for(int i=0;i<n;i++) if(ids[i]) qaDrop(ids[i]);
    qa.remove(n,ids);
}
static void qaInvalidate(unsigned target) {
    qaFlush();
    if(target==0x0DE1){qaState();if(qa.bound) qaDrop(qa.bound);}
}
static void qaGenerate(unsigned t) {qaInvalidate(t);qa.mips(t);}
static void qaAttach(unsigned t,unsigned a,unsigned tt,unsigned id,int l) {
    qaFlush();if(id) qaDrop(id);qa.attach(t,a,tt,id,l);
}
static void qaCopy(unsigned t,int l,int dx,int dy,int x,int y,int w,int h) {
    qaInvalidate(t);qa.copy(t,l,dx,dy,x,y,w,h);
}
static void qaRead(unsigned t,int l,unsigned fmt,unsigned type,void *p) {
    qaFlush();qa.read(t,l,fmt,type,p);
}
// Direct-state-access writes bypass the bound texture. Stop mirroring that
// object before switching APIs rather than replaying stale pixels later.
static void qaNamedSub(unsigned id,int l,int x,int y,int w,int h,unsigned fmt,unsigned type,const void *p) {
    qaFlush();
    if(id) qaDrop(id);
    qa.namedSub(id,l,x,y,w,h,fmt,type,p);
}
static void qaUnit(unsigned u,unsigned id) {
    qaFlush();qa.known=0;qa.unit(u,id);
}
static void qaUnits(unsigned u,int n,const unsigned *ids) {
    qaFlush();qa.known=0;qa.units(u,n,ids);
}
static inline void qaPrepare(void *lib) {
    memset(&qa,0,sizeof qa);
    qa.integer=dlsym(lib,"glGetIntegerv");
    if(!qa.integer || !qTimingGL.texSubImage2D) return;
#define QA_LOAD(field,name) qa.field=dlsym(lib,#name); if(!qa.field) return
    QA_LOAD(level,glGetTexLevelParameteriv);
    QA_LOAD(store,glPixelStorei); QA_LOAD(bind,glBindTexture);
    QA_LOAD(active,glActiveTexture); QA_LOAD(buffer,glBindBuffer);
    QA_LOAD(image,glTexImage2D); QA_LOAD(remove,glDeleteTextures);
    QA_LOAD(attach,glFramebufferTexture2D); QA_LOAD(mips,glGenerateMipmap);
    QA_LOAD(copy,glCopyTexSubImage2D); QA_LOAD(read,glGetTexImage);
#undef QA_LOAD
    qa.unit=dlsym(lib,"glBindTextureUnit");
    qa.units=dlsym(lib,"glBindTextures");
    qa.namedSub=dlsym(lib,"glTextureSubImage2D");
    qa.ready=1;
}
static inline void *qaResolve(const char *name,void *ptr) {
    if(!qa.ready || !ptr) return ptr;
#define QA_BIND(fn,wrapper) if(!strcmp(name,#fn)) return (void *)wrapper
    QA_BIND(glBindTexture,qaBind); QA_BIND(glActiveTexture,qaActive);
    QA_BIND(glBindBuffer,qaBuffer); QA_BIND(glPixelStorei,qaStore);
    QA_BIND(glTexImage2D,qaImage); QA_BIND(glTexSubImage2D,qaSub);
    QA_BIND(glDeleteTextures,qaDelete); QA_BIND(glGenerateMipmap,qaGenerate);
    QA_BIND(glFramebufferTexture2D,qaAttach); QA_BIND(glCopyTexSubImage2D,qaCopy);
    QA_BIND(glGetTexImage,qaRead);
    if(qa.unit) { QA_BIND(glBindTextureUnit,qaUnit); }
    if(qa.units) { QA_BIND(glBindTextures,qaUnits); }
    if(qa.namedSub) { QA_BIND(glTextureSubImage2D,qaNamedSub); }
#undef QA_BIND
    return ptr;
}
