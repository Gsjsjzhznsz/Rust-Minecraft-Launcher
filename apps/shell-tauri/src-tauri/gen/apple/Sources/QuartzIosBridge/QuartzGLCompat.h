#pragma once
#include <stdlib.h>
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
    void (*source)(unsigned,int,const char *const *,const int *);
    void (*compile)(unsigned);
    void (*status)(unsigned,unsigned,int *);
    void (*info)(unsigned,int,int *,char *);
    void (*parameterf)(unsigned,unsigned,float);
    unsigned compiled;
    int maximum, width, height;
    unsigned maps, unmaps;
} qgl;

static int quartzGLPrepare(void *lib) {
    memset(&qgl,0,sizeof qgl);
    void (*integer)(unsigned,int *)=dlsym(lib,"glGetIntegerv");
    if(!integer) return 0;
#define QGL(field,symbol) do { qgl.field=dlsym(lib,#symbol); \
    if(!qgl.field){LOG("Q8D GL missing " #symbol);return 0;} } while(0)
    QGL(parameter,glGetBufferParameteriv);
    QGL(range,glMapBufferRange);
    QGL(unmap,glUnmapBuffer);
    QGL(image,glTexImage2D);
    QGL(level,glGetTexLevelParameteriv);
    QGL(depth,glClearDepthf);
    QGL(depthRange,glDepthRangef);
    QGL(source,glShaderSource);
    QGL(compile,glCompileShader);
    QGL(status,glGetShaderiv);
    QGL(info,glGetShaderInfoLog);
    QGL(parameterf,glTexParameterf);
#undef QGL
    integer(0x0D33,&qgl.maximum); // GL_MAX_TEXTURE_SIZE
    LOG("Q8D GL_COMPAT maxTexture=%d",qgl.maximum);
    return 1;
}

static void *qMap(unsigned target,unsigned access) {
    // GL_READ_ONLY, GL_WRITE_ONLY, GL_READ_WRITE -> range access bits.
    unsigned flags=access==0x88B8?1:access==0x88B9?2:access==0x88BA?3:0;
    int size=0;
    qgl.parameter(target,0x8764,&size); // GL_BUFFER_SIZE
    void *ptr=size>0 && flags?qgl.range(target,0,size,flags):NULL;
    if(++qgl.maps<=6 || !ptr)
        LOG("Q8D GL_MAP target=%x bytes=%d flags=%u ok=%d",target,size,flags,ptr!=NULL);
    return ptr;
}

static unsigned char qUnmap(unsigned target) {
    unsigned char ok=qgl.unmap(target);
    if(++qgl.unmaps<=6 || !ok) LOG("Q8D GL_UNMAP target=%x ok=%d",target,ok);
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

// Vanilla 1.20.1 uses these paired varyings only for the leash.
// Keep source offsets intact, including #line directives supplied by Mojang.
static int qLeash(char *text,size_t size) {
    static const char *decl[]={"flat out vec4 vertexColor;","flat in vec4 vertexColor;"};
    int changed=0;
    for(size_t i=0;i<size;i++) {
        if(text[i]!='f'||(i && text[i-1]!='\n' && text[i-1]!='\r')) continue;
        for(int j=0;j<2;j++){
            size_t n=strlen(decl[j]);
            if(size-i>=n && !memcmp(text+i,decl[j],n)){
                memset(text+i,' ',4);
                changed|=1<<j;
            }
        }
    }
    return changed;
}

static void qSource(unsigned id,int count,const char *const *strings,const int *lengths) {
    if(!strings || count<=0 || count>4096) goto original;
    size_t total=0;
    for(int i=0;i<count;i++){
        if(!strings[i]) goto original;
        size_t n=lengths && lengths[i]>=0?(size_t)lengths[i]:strlen(strings[i]);
        if(n>4194304-total) goto original;
        total+=n;
    }
    char *copy=malloc(total+1);
    if(!copy) goto original;
    size_t offset=0;
    for(int i=0;i<count;i++){
        size_t n=lengths && lengths[i]>=0?(size_t)lengths[i]:strlen(strings[i]);
        memcpy(copy+offset,strings[i],n);
        offset+=n;
    }
    copy[total]=0;
    int variant=qLeash(copy,total);
    if(variant){
        const char *src=copy;
        int length=(int)total;
        LOG("Q8D GL_LEASH shader=%u variant=%d",id,variant);
        qgl.source(id,1,&src,&length);
    }
    free(copy);
    if(variant) return;
original:
    qgl.source(id,count,strings,lengths);
}

static void qCompile(unsigned id) {
    qgl.compile(id);
    int ok=0;
    qgl.status(id,0x8B81,&ok);
    if(!ok){
        char reason[768]={0};
        qgl.info(id,sizeof reason-1,NULL,reason);
        LOG("Q8D GL_COMPILE_FAIL shader=%u reason=%s",id,reason);
    } else if(++qgl.compiled%16==0) LOG("Q8D GL_COMPILED count=%u",qgl.compiled);
}

static void qParameterf(unsigned target,unsigned pname,float value) {
    // GLES has no desktop texture LOD bias. Zero is already the default.
    if(target==0x0DE1 && pname==0x8501 && value==0.0f) return;
    qgl.parameterf(target,pname,value);
}

static void *quartzGLResolve(const char *name,void *original) {
    if(!strcmp(name,"glShaderSource")) return (void *)qSource;
    if(!strcmp(name,"glCompileShader")) return (void *)qCompile;
    if(!strcmp(name,"glTexParameterf")) return (void *)qParameterf;
    if(!strcmp(name,"glMapBuffer")) return (void *)qMap;
    if(!strcmp(name,"glUnmapBuffer")) return (void *)qUnmap;
    if(!strcmp(name,"glTexImage2D")) return (void *)qImage;
    if(!strcmp(name,"glGetTexLevelParameteriv")) return (void *)qLevel;
    if(!strcmp(name,"glClearDepth")) return (void *)qDepth;
    if(!strcmp(name,"glDepthRange")) return (void *)qDepthRange;
    return original;
}
