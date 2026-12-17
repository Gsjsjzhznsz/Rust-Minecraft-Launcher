#pragma once
#include <string.h>
#include <stddef.h>
#include <dlfcn.h>

// One current context on the synchronous Quartz render thread.
static _Thread_local struct {
    void (*parameter)(unsigned,unsigned,int *);
    void *(*range)(unsigned,ptrdiff_t,ptrdiff_t,unsigned);
    unsigned char (*unmap)(unsigned);
    void (*image)(unsigned,int,int,int,int,int,unsigned,unsigned,const void *);
    void (*level)(unsigned,int,unsigned,int *);
    void (*depth)(float);
    void (*depthRange)(float,float);
    int maximum, width, height;
    unsigned maps, unmaps;
} qgl;

static int quartzGLPrepare(void *lib) {
    memset(&qgl,0,sizeof qgl);
    void (*integer)(unsigned,int *)=dlsym(lib,"glGetIntegerv");
    if(!integer) return 0;
#define QGL(field,symbol) do { qgl.field=dlsym(lib,#symbol); \
    if(!qgl.field){LOG("Q8C GL missing " #symbol);return 0;} } while(0)
    QGL(parameter,glGetBufferParameteriv);
    QGL(range,glMapBufferRange);
    QGL(unmap,glUnmapBuffer);
    QGL(image,glTexImage2D);
    QGL(level,glGetTexLevelParameteriv);
    QGL(depth,glClearDepthf);
    QGL(depthRange,glDepthRangef);
#undef QGL
    integer(0x0D33,&qgl.maximum); // GL_MAX_TEXTURE_SIZE
    LOG("Q8C GL_COMPAT maxTexture=%d",qgl.maximum);
    return 1;
}

static void *qMap(unsigned target,unsigned access) {
    // GL_READ_ONLY, GL_WRITE_ONLY, GL_READ_WRITE -> range access bits.
    unsigned flags=access==0x88B8?1:access==0x88B9?2:access==0x88BA?3:0;
    int size=0;
    qgl.parameter(target,0x8764,&size); // GL_BUFFER_SIZE
    void *ptr=size>0 && flags?qgl.range(target,0,size,flags):NULL;
    if(++qgl.maps<=6 || !ptr)
        LOG("Q8C GL_MAP target=%x bytes=%d flags=%u ok=%d",target,size,flags,ptr!=NULL);
    return ptr;
}

static unsigned char qUnmap(unsigned target) {
    unsigned char ok=qgl.unmap(target);
    if(++qgl.unmaps<=6 || !ok) LOG("Q8C GL_UNMAP target=%x ok=%d",target,ok);
    return ok;
}

// Vanilla probes the level-zero proxy before allocating the atlas.
static void qImage(unsigned target,int level,int internal,int w,int h,int border,
                   unsigned format,unsigned type,const void *data) {
    if(target!=0x8064 || level!=0) {
        qgl.image(target,level,internal,w,h,border,format,type,data);
        return;
    }
    int fits=w>0 && h>0 && w<=qgl.maximum && h<=qgl.maximum && !border;
    qgl.width=fits?w:0;
    qgl.height=fits?h:0;
}

static void qLevel(unsigned target,int level,unsigned pname,int *value) {
    if(target==0x8064 && !level && (pname==0x1000 || pname==0x1001))
        *value=pname==0x1000?qgl.width:qgl.height;
    else qgl.level(target,level,pname,value);
}

static void qDepth(double d) { qgl.depth((float)d); }
static void qDepthRange(double a,double b) { qgl.depthRange((float)a,(float)b); }

static void *quartzGLResolve(const char *name,void *original) {
    if(!strcmp(name,"glMapBuffer")) return (void *)qMap;
    if(!strcmp(name,"glUnmapBuffer")) return (void *)qUnmap;
    if(!strcmp(name,"glTexImage2D")) return (void *)qImage;
    if(!strcmp(name,"glGetTexLevelParameteriv")) return (void *)qLevel;
    if(!strcmp(name,"glClearDepth")) return (void *)qDepth;
    if(!strcmp(name,"glDepthRange")) return (void *)qDepthRange;
    return original;
}
