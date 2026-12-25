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
    const char *prefix;
    unsigned (*createShader)(unsigned);
    unsigned (*createProgram)(void);
    void (*deleteShader)(unsigned),(*deleteProgram)(unsigned),(*link)(unsigned);
    void (*attach)(unsigned,unsigned);
    void (*programStatus)(unsigned,unsigned,int *);
    void (*programInfo)(unsigned,int,int *,char *);
    unsigned compiled,converted;
    int maximum, width, height;
    unsigned maps, unmaps;
} qgl;
#include "QuartzShader.h"
#include "QuartzCloud.h"
#include "QuartzIndexed.h"

static int quartzGLPrepare(void *lib) {
    memset(&qgl,0,sizeof qgl);
    qCloudPrepare(lib);
    qTerrainPrepare(lib);
    qIndexedPrepare(lib);
    void (*integer)(unsigned,int *)=dlsym(lib,"glGetIntegerv");
    if(!integer) return 0;
#define QGL(field,symbol) do { qgl.field=dlsym(lib,#symbol); \
    if(!qgl.field){LOG("Q15A GL missing " #symbol);return 0;} } while(0)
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
    QGL(createShader,glCreateShader);
    QGL(createProgram,glCreateProgram);
    QGL(deleteShader,glDeleteShader);
    QGL(deleteProgram,glDeleteProgram);
    QGL(attach,glAttachShader);
    QGL(link,glLinkProgram);
    QGL(programStatus,glGetProgramiv);
    QGL(programInfo,glGetProgramInfoLog);
#undef QGL
    integer(0x0D33,&qgl.maximum); // GL_MAX_TEXTURE_SIZE
    LOG("Q15A GL_COMPAT maxTexture=%d",qgl.maximum);
    return 1;
}

static void *qMap(unsigned target,unsigned access) {
    // GL_READ_ONLY, GL_WRITE_ONLY, GL_READ_WRITE -> range access bits.
    unsigned flags=access==0x88B8?1:access==0x88B9?2:access==0x88BA?3:0;
    int size=0;
    qgl.parameter(target,0x8764,&size); // GL_BUFFER_SIZE
    void *ptr=size>0 && flags?qgl.range(target,0,size,flags):NULL;
    if(++qgl.maps<=6 || !ptr)
        LOG("Q15A GL_MAP target=%x bytes=%d flags=%u ok=%d",target,size,flags,ptr!=NULL);
    return ptr;
}

static unsigned char qUnmap(unsigned target) {
    unsigned char ok=qgl.unmap(target);
    if(++qgl.unmaps<=6 || !ok) LOG("Q15A GL_UNMAP target=%x ok=%d",target,ok);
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

// Select once per context. Test syntax and cross-stage interfaces, not GL_VERSION.
static int qDialect(int version) {
    const char *prefix=version==330?"#version 330\n":"#version 150\n";
    const char *body[]={
        "in vec3 pos; flat out vec4 shade; uniform sampler2D tex;\n"
        "void main(){gl_Position=vec4(pos,1.);ivec2 uv=ivec2(pos.xy);shade=texture(tex,uv/256.0)+texelFetch(tex,uv,0);}",
        "flat in vec4 shade; out vec4 color; uniform int layer;\n"
        "const vec3 colors[]=vec3[](vec3(1.),vec3(0.));\n"
        "void main(){color=shade*vec4(colors[layer],1.);}"};
    unsigned program=qgl.createProgram(),shaders[2]={0};
    int ok=0;
    if(!program) return 0;
    for(int i=0;i<2;i++){
        unsigned id=shaders[i]=qgl.createShader(i?0x8B30:0x8B31);
        if(!id) goto cleanup;
        char text[1024],reason[512]={0};
        snprintf(text,sizeof text,"%s%s",prefix,body[i]);
        const char *src=text;
        qgl.source(id,1,&src,NULL);
        qgl.compile(id);
        int status=0;
        qgl.status(id,0x8B81,&status);
        if(!status){
            qgl.info(id,sizeof reason-1,NULL,reason);
            LOG("Q15A DIALECT %d stage=%d failed=%s",version,i,reason);
            goto cleanup;
        }
        qgl.attach(program,id);
    }
    qgl.link(program);
    qgl.programStatus(program,0x8B82,&ok);
    if(!ok){
        char reason[512]={0};
        qgl.programInfo(program,sizeof reason-1,NULL,reason);
        LOG("Q15A DIALECT %d link failed=%s",version,reason);
    }
cleanup:
    qgl.deleteProgram(program);
    for(int i=0;i<2;i++) if(shaders[i]) qgl.deleteShader(shaders[i]);
    if(ok) qgl.prefix=prefix;
    return ok;
}

static int quartzChooseDialect(void) {
    const int candidates[]={330,150};
    for(int i=0;i<2;i++) if(qDialect(candidates[i])){
        LOG("Q15A DIALECT selected=%d",candidates[i]);
        return 1;
    }
    LOG("Q15A no compatible shader dialect");
    return 0;
}

static const char *qBody(const char *text) {
    const char *p=text+strspn(text," \t\r\n");
    if(strncmp(p,"#version",8) || (p[8]!=' ' && p[8]!='\t')) return NULL;
    p+=8;
    p+=strspn(p," \t");
    if(strncmp(p,"150",3)) return NULL;
    p+=3;
    p+=strspn(p," \t\r");
    return *p=='\n'?p+1:NULL;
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
    char *copy=malloc(total+sizeof "#version 330\n");
    if(!copy) goto original;
    size_t offset=0;
    for(int i=0;i<count;i++){
        size_t n=lengths && lengths[i]>=0?(size_t)lengths[i]:strlen(strings[i]);
        memcpy(copy+offset,strings[i],n);
        offset+=n;
    }
    copy[total]=0;
    if(strstr(copy,"usamplerBuffer") && qTerrainSource(id,copy)){free(copy);return;}
    if(strstr(copy,"isamplerBuffer")) {
        if(qCloudSource(id,copy)){free(copy);return;}
        LOG("Q15A BUFFER_SHADER unmatched shader=%u bytes=%zu",id,total);
    }
    if(strchr(copy,'[') && strstr(copy,"out") && strstr(copy,"vec4")) {
        int stage=0;
        qgl.status(id,0x8B4F,&stage); // GL_SHADER_TYPE
        if(stage==0x8B30) {
            char *fixed=qFragmentArray(copy);
            if(fixed) {
                free(copy);
                copy=fixed;
                total=strlen(copy);
                static _Thread_local unsigned patched;
                if(++patched<=3 || patched%10==0) LOG("Q15A FRAGMENT_ARRAY id=%u count=%u",id,patched);
                if(!qBody(copy) || !qgl.prefix) {
                    const char *src=copy;
                    qgl.source(id,1,&src,NULL);
                    free(copy);
                    return;
                }
            }
        }
    }
    const char *body=qBody(copy);
    if(body && qgl.prefix){
        size_t n=total-(size_t)(body-copy);
        size_t header=strlen(qgl.prefix);
        memmove(copy+header,body,n);
        memcpy(copy,qgl.prefix,header);
        int length=(int)(header+n);
        copy[length]=0;
        const char *src=copy;
        qgl.source(id,1,&src,&length);
        if(++qgl.converted==1) LOG("Q15A GLSL 150 translation active");
        free(copy);
        return;
    }
    free(copy);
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
        LOG("Q15A GL_COMPILE_FAIL shader=%u reason=%s",id,reason);
    } else if(++qgl.compiled%16==0) LOG("Q15A GL_COMPILED count=%u translated=%u",qgl.compiled,qgl.converted);
}

static void qParameterf(unsigned target,unsigned pname,float value) {
    // GLES has no desktop texture LOD bias. Zero is already the default.
    if(target==0x0DE1 && pname==0x8501 && value==0.0f) return;
    qgl.parameterf(target,pname,value);
}

static void *quartzGLResolve(const char *name,void *original) {
    if(cloud.integer && !strcmp(name,"glGetIntegerv")) return (void *)qLimits;
    if(terrain.release && !strcmp(name,"glDeleteBuffers")) return (void *)qReleaseBuffers;
    if(indexed.available && !strcmp(name,"glDrawElementsBaseVertex")) return (void *)qIndexedBase;
    if(cloud.bind && !strcmp(name,"glBindTexture")) return (void *)qCloudBind;
    if(cloud.bind && !strcmp(name,"glTexBuffer")) return (void *)qCloudBuffer;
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
