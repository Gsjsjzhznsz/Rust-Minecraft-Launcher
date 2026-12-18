#pragma once
#include <stdint.h>

// One scratch VAO per context. Never change the game's attribute pointers,
// element binding or vertex formats. The context owns the scratch object.
static _Thread_local struct {
    void (*base)(unsigned,int,unsigned,const void *,int);
    void (*draw)(unsigned,int,unsigned,const void *);
    void (*attr)(unsigned,unsigned,int *);
    void (*ptr)(unsigned,unsigned,void **);
    void (*set)(unsigned,int,unsigned,unsigned char,int,const void *);
    void (*iset)(unsigned,int,unsigned,int,const void *);
    void (*indexed)(unsigned,unsigned,int *);
    void (*integer)(unsigned,int *);
    void (*gen)(int,unsigned *);
    void (*bind)(unsigned),(*enable)(unsigned),(*disable)(unsigned);
    void (*buffer)(unsigned,unsigned);
    unsigned scratch,enabled,logged,seen;
    int maximum,available;
} indexed;

static void qIndexedPrepare(void *lib) {
    memset(&indexed,0,sizeof indexed);
#define QINDEX(field,fn) do { indexed.field=dlsym(lib,#fn); if(!indexed.field) return; } while(0)
    QINDEX(base,glDrawElementsBaseVertex);
    QINDEX(draw,glDrawElements);
    QINDEX(attr,glGetVertexAttribiv);
    QINDEX(ptr,glGetVertexAttribPointerv);
    QINDEX(set,glVertexAttribPointer);
    QINDEX(iset,glVertexAttribIPointer);
    QINDEX(integer,glGetIntegerv);
    QINDEX(gen,glGenVertexArrays);
    QINDEX(bind,glBindVertexArray);
    QINDEX(enable,glEnableVertexAttribArray);
    QINDEX(disable,glDisableVertexAttribArray);
    QINDEX(buffer,glBindBuffer);
#undef QINDEX
    indexed.indexed=dlsym(lib,"glGetIntegeri_v");
    indexed.integer(0x8869,&indexed.maximum);
    indexed.available=indexed.maximum>0 && indexed.maximum<=32;
    LOG("Q12D INDEX max_attributes=%d enabled=%d",indexed.maximum,indexed.available);
}
static int qIndexAttr(unsigned i,unsigned key) {
    int value=0;
    indexed.attr(i,key,&value);
    return value;
}
typedef struct {
    int buffer,size,type,normalized,integer,stride;
    uintptr_t start;
} QIndexAttribute;

static void qIndexedBase(unsigned mode,int count,unsigned type,const void *indices,int base) {
    if(base<=0 || count<=0) goto native;
    int vao=0,ebo=0,array=0;
    indexed.integer(0x85B5,&vao);
    indexed.integer(0x8895,&ebo);
    if(!vao || !ebo) goto native;
    QIndexAttribute attrs[32];
    unsigned mask=0,integers=0;
    // Gather every enabled input before changing bindings. Unsupported layouts
    // stay entirely native, never partially converted.
    for(int i=0;i<indexed.maximum;i++) {
        if(!qIndexAttr(i,0x8622)) continue;
        if(qIndexAttr(i,0x88FE)) goto native;
        QIndexAttribute *a=&attrs[i];
        a->buffer=qIndexAttr(i,0x889F);
        a->size=qIndexAttr(i,0x8623);
        a->type=qIndexAttr(i,0x8625);
        a->normalized=qIndexAttr(i,0x886A);
        a->integer=qIndexAttr(i,0x88FD);
        a->stride=qIndexAttr(i,0x8624);
        if(!a->buffer || a->size<1 || a->size>4) goto native;
        if(a->stride>0) {
            void *p=NULL;
            indexed.ptr(i,0x8645,&p);
            a->start=(uintptr_t)p;
        } else {
            if(!indexed.indexed) goto native;
            int binding=qIndexAttr(i,0x82D4),offset=0;
            indexed.indexed(0x82D8,binding,&a->stride);
            indexed.indexed(0x82D7,binding,&offset);
            if(a->stride<=0 || offset<0) goto native;
            a->start=(uintptr_t)offset+qIndexAttr(i,0x82D5);
        }
        if(a->start>INTPTR_MAX || (uintptr_t)base>(INTPTR_MAX-a->start)/a->stride) goto native;
        a->start+=(uintptr_t)base*a->stride;
        mask|=1u<<i;
        if(a->integer) integers|=1u<<i;
    }
    if(!mask) goto native;
    if(!indexed.scratch) indexed.gen(1,&indexed.scratch);
    if(!indexed.scratch) goto native;
    indexed.integer(0x8894,&array);
    indexed.bind(indexed.scratch);
    indexed.buffer(0x8893,ebo);
    int last=0;
    for(int i=0;i<indexed.maximum;i++) {
        unsigned bit=1u<<i;
        if(!(mask&bit)) {
            if(indexed.enabled&bit) indexed.disable(i);
            continue;
        }
        QIndexAttribute *a=&attrs[i];
        if(last!=a->buffer) indexed.buffer(0x8892,last=a->buffer);
        if(!(indexed.enabled&bit)) indexed.enable(i);
        if(a->integer) indexed.iset(i,a->size,a->type,a->stride,(const void *)a->start);
        else indexed.set(i,a->size,a->type,a->normalized,a->stride,(const void *)a->start);
    }
    indexed.enabled=mask;
    indexed.draw(mode,count,type,indices);
    indexed.bind(vao);
    indexed.buffer(0x8892,array);
    if(indexed.logged<24 && (indexed.logged<6 || (mask&~indexed.seen))) {
        indexed.seen|=mask;
        indexed.logged++;
        LOG("Q12D INDEX vao=%d attrs=%x integer=%x base=%d count=%d",vao,mask,integers,base,count);
    }
    return;
native:
    indexed.base(mode,count,type,indices,base);
}
