#pragma once
#include <stdint.h>

// Rebase vanilla POSITION_TEX_COLOR batches without changing index data.
// Separate and combined vertex layouts both use the same 24-byte records.
static _Thread_local struct {
    void (*base)(unsigned,int,unsigned,const void *,int);
    void (*draw)(unsigned,int,unsigned,const void *);
    void (*attr)(unsigned,unsigned,int *);
    void (*ptr)(unsigned,unsigned,void **);
    void (*set)(unsigned,int,unsigned,unsigned char,int,const void *);
    void (*indexed)(unsigned,unsigned,int *);
    void (*vertex)(unsigned,unsigned,ptrdiff_t,int);
    unsigned logged,ready;
} gui;

static void qGuiPrepare(void *lib) {
    memset(&gui,0,sizeof gui);
    gui.base=dlsym(lib,"glDrawElementsBaseVertex");
    gui.draw=dlsym(lib,"glDrawElements");
    gui.attr=dlsym(lib,"glGetVertexAttribiv");
    gui.ptr=dlsym(lib,"glGetVertexAttribPointerv");
    gui.set=dlsym(lib,"glVertexAttribPointer");
    gui.indexed=dlsym(lib,"glGetIntegeri_v");
    gui.vertex=dlsym(lib,"glBindVertexBuffer");
}

static int qAttr(unsigned index,unsigned key) {
    int result=0;
    gui.attr(index,key,&result);
    return result;
}
static void qGuiPointers(uintptr_t start) {
    gui.set(0,3,0x1406,0,24,(const void *)start);
    gui.set(1,2,0x1406,0,24,(const void *)(start+12));
    gui.set(2,4,0x1401,1,24,(const void *)(start+20));
}
static void qGuiBase(unsigned mode,int n,unsigned type,const void *indices,int base) {
    if(!gui.ready || mode!=4 || base<=0 || n<=0 || n%6 ||
       qAttr(1,0x8623)!=2 || qAttr(3,0x8622)) goto native;
    const int sizes[]={3,2,4},offsets[]={0,12,20};
    int vbo=qAttr(0,0x889F),stride=qAttr(0,0x8624);
    if(vbo<=0 || (stride!=24 && stride!=0)) goto native;
    for(unsigned i=0;i<3;i++) {
        if(!qAttr(i,0x8622) || qAttr(i,0x889F)!=vbo || qAttr(i,0x8623)!=sizes[i] ||
           qAttr(i,0x8625)!=(i==2?0x1401:0x1406) || qAttr(i,0x886A)!=(i==2) ||
           qAttr(i,0x8624)!=stride || qAttr(i,0x88FE)) goto native;
        if(stride) {
            void *p=NULL;
            gui.ptr(i,0x8645,&p);
            if((uintptr_t)p!=(uintptr_t)offsets[i]) goto native;
        } else if(!gui.indexed || !gui.vertex || qAttr(i,0x82D4)!=0 ||
                  qAttr(i,0x82D5)!=offsets[i]) goto native;
    }
    int old=0;
    ptrdiff_t delta=(ptrdiff_t)base*24;
    if(!stride) {
        int bindingStride=0;
        gui.indexed(0x82D8,0,&bindingStride);
        gui.indexed(0x82D7,0,&old);
        if(bindingStride!=24 || old<0) goto native;
        gui.vertex(0,vbo,old+delta,24);
    } else {
        cloud.integer(0x8894,&old);
        cloud.buffer(0x8892,vbo);
        qGuiPointers(delta);
    }
    gui.draw(mode,n,type,indices);
    if(!stride) gui.vertex(0,vbo,old,24);
    else {
        qGuiPointers(0);
        cloud.buffer(0x8892,old);
    }
    if(gui.logged<12) {
        int w=0,h=0,tex=0;
        cloud.integer(0x8069,&tex);
        qgl.level(0x0DE1,0,0x1000,&w);
        qgl.level(0x0DE1,0,0x1001,&h);
        LOG("Q12C GUI layout=%d base=%d indices=%d tex=%d size=%dx%d",stride,base,n,tex,w,h);
        gui.logged++;
    }
    return;
native:
    gui.base(mode,n,type,indices,base);
}
