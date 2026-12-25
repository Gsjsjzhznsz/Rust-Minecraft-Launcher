#pragma once
// RenderPearl binds a new buffer view immediately after binding the texture.
// Store one GPU mirror per live backing buffer, independent of cloud R8I.
enum { QMaxTexels=0x8C2B, QRgba32ui=0x8D70, QRow=1024 };
typedef struct QMirror {
    struct QMirror *next;
    unsigned buffer, texture;
    int bytes, first, last;
} QMirror;
static _Thread_local struct {
    void (*gen)(int,unsigned *);
    void (*drop)(int,const unsigned *);
    void (*release)(int,const unsigned *);
    QMirror *head;
    unsigned uploads, enabled, queries;
} terrain;
static void qTerrainPrepare(void *lib) {
    while(terrain.head) {
        QMirror *m=terrain.head;
        terrain.head=m->next;
        free(m);
    }
    memset(&terrain,0,sizeof terrain);
    terrain.gen=dlsym(lib,"glGenTextures");
    terrain.drop=dlsym(lib,"glDeleteTextures");
    terrain.release=dlsym(lib,"glDeleteBuffers");
}
static void qLimits(unsigned key,int *out) {
    if(key!=QMaxTexels || !out || !terrain.gen || !terrain.release || !terrain.drop ||
       !cloud.image || !cloud.upload || qgl.maximum<QRow) {
        cloud.integer(key,out);
        return;
    }
    *out=QRow*QRow;
    if(!terrain.queries++) LOG("Q15A TEXEL_LIMIT elements=%d rgba32ui_bytes=%d",*out,*out*16);
}
static void qReleaseBuffers(int n,const unsigned *ids) {
    for(int i=0;i<n && terrain.head;i++) {
        QMirror **p=&terrain.head;
        while(*p && (*p)->buffer!=ids[i]) p=&(*p)->next;
        if(*p) {
            QMirror *m=*p;
            *p=m->next;
            terrain.drop(1,&m->texture);
            free(m);
        }
    }
    terrain.release(n,ids);
}
static inline void qMarkWrite(unsigned target,ptrdiff_t offset,ptrdiff_t length) {
    if(!terrain.head || length<=0 || offset<0) return;
    // COPY_READ/WRITE_BUFFER_BINDING share their target enums.
    unsigned key=target==0x8892?0x8894:target==0x8893?0x8895:
        target==0x8F37 || target==0x8F36?target:0;
    int id=0;
    if(key) cloud.integer(key,&id);
    for(QMirror *m=terrain.head;m;m=m->next) {
        if(key && (unsigned)id!=m->buffer) continue;
        if(!key || offset>=m->bytes || length>m->bytes-offset) {
            m->first=0; m->last=m->bytes;
        } else {
            if(offset<m->first) m->first=(int)offset;
            if(offset+length>m->last) m->last=(int)(offset+length);
        }
    }
}
static void qTerrainBuffer(unsigned buffer) {
    QMirror *m=terrain.head;
    while(m && m->buffer!=buffer) m=m->next;
    if(!m) {
        m=calloc(1,sizeof *m);
        if(!m) return;
        m->buffer=buffer;
        terrain.gen(1,&m->texture);
        m->next=terrain.head;
        terrain.head=m;
    }
    cloud.bind(QArrayTexture,m->texture);
    if(m->bytes && m->first>=m->last) return;
    int prev=0,size=0;
    cloud.integer(0x88EF,&prev);
    cloud.buffer(QUnpack,buffer);
    qgl.parameter(QUnpack,0x8764,&size);
    if(size<=0 || size%16 || size>QRow*QRow*16) {
        LOG("Q15A TEXEL_INVALID buffer=%u bytes=%d",buffer,size);
        cloud.buffer(QUnpack,prev);
        return;
    }
    if(m->bytes!=size) {
        m->bytes=m->last=size;
        m->first=0;
        cloud.param(QArrayTexture,0x2801,0x2600);
        cloud.param(QArrayTexture,0x2800,0x2600);
        cloud.param(QArrayTexture,0x813D,0);
        cloud.buffer(QUnpack,0);
        cloud.image(QArrayTexture,0,QRgba32ui,QRow,(size/16+QRow-1)/QRow,1,0,0x8D99,0x1405,NULL);
        cloud.buffer(QUnpack,buffer);
    }
    const unsigned keys[]={0x0CF5,0x0CF2,0x0CF3,0x0CF4,0x806D,0x806E};
    int saved[6];
    for(int i=0;i<6;i++) {
        cloud.integer(keys[i],&saved[i]);
        cloud.store(keys[i],i?0:1);
    }
    int start=m->first/(16*QRow),end=(m->last+16*QRow-1)/(16*QRow);
    int rows=size/(16*QRow), tail=size/16%QRow;
    int stop=end<rows?end:rows;
    if(stop>start) cloud.upload(QArrayTexture,0,0,start,0,QRow,stop-start,1,0x8D99,0x1405,(void *)(size_t)(start*16*QRow));
    if(tail && end>rows) cloud.upload(QArrayTexture,0,0,rows,0,tail,1,1,0x8D99,0x1405,(void *)(size_t)(rows*16*QRow));
    for(int i=0;i<6;i++) cloud.store(keys[i],saved[i]);
    cloud.buffer(QUnpack,prev);
    if(++terrain.uploads<=8) LOG("Q15A TEXEL_UPLOAD buffer=%u bytes=%d rows=%d..%d",buffer,size,start,end);
    m->first=size; m->last=0;
}
static int qTerrainSource(unsigned id,char *src) {
    const char *type=qFindWord(src,"usamplerBuffer");
    if(!type || !terrain.gen || qgl.maximum<QRow) return 0;
    char names[16][128];
    int n=0;
    for(const char *p=type;p;p=qFindWord(p+14,"usamplerBuffer")) {
        if(n==16 || !qName(qSpace(p+14),names[n])) return 0;
        n++;
    }
    const char *line=type;
    while(line>src && line[-1]!='\n') --line;
    char *body=malloc(strlen(line)+n+1);
    if(!body) return 0;
    char *w=body;
    const char *p=line;
    for(const char *t=type;t;t=qFindWord(p,"usamplerBuffer")) {
        memcpy(w,p,t-p); w+=t-p;
        memcpy(w,"usampler2DArray",15); w+=15; p=t+14;
    }
    strcpy(w,p);
    int count=0;
    for(const char *f=body;(f=qFindWord(f,"texelFetch"));f+=10) {
        const char *open=qSpace(f+10);
        if(*open!='(') continue;
        for(int i=0;i<n;i++) {
            const char *comma=qWord(qSpace(open+1),names[i]);
            if(comma && *comma==',') {
                memcpy(body+(f-body),"quartzUint",10);
                count++; break;
            }
        }
    }
    if(count) {
        const char *parts[]={src,"\nuvec4 quartzUint(usampler2DArray t,int i){return texelFetch(t,ivec3(i%1024,i/1024,0),0);}\n",body};
        int lengths[]={(int)(line-src),-1,-1};
        qgl.source(id,3,parts,lengths);
        terrain.enabled=1;
        LOG("Q15A TEXEL_SHADER shader=%u fetches=%d",id,count);
    }
    free(body);
    return count;
}
