// Offline Linux/Mesa harness. Each input pair is a complete vanilla program.
#include <stdio.h>
#include <assert.h>
#define LOG(...) do { fprintf(stderr,__VA_ARGS__); fputc('\n',stderr); } while(0)
#include "QuartzGLCompat.h"
extern void *eglGetDisplay(void *);
extern unsigned eglInitialize(void *,int *,int *),eglBindAPI(unsigned);
extern unsigned eglChooseConfig(void *,const int *,void **,int,int *);
extern void *eglCreateContext(void *,void *,void *,const int *);
extern unsigned eglMakeCurrent(void *,void *,void *,void *);
int main(int argc,char **argv) {
    assert(argc==2);
    int n;
    void *d=eglGetDisplay(NULL),*cfg;
    int config[]={0x3040,8,0x3033,1,0x3038};
    int context[]={0x3098,3,0x30FB,3,0x3038};
    assert(eglInitialize(d,NULL,NULL) && eglBindAPI(0x30a2));
    assert(eglChooseConfig(d,config,&cfg,1,&n) && n);
    void *ctx=eglCreateContext(d,cfg,NULL,context);
    assert(ctx && eglMakeCurrent(d,NULL,NULL,ctx));
    void *lib=dlopen("libGL.so.1",RTLD_NOW);
    assert(lib && quartzGLPrepare(lib) && (atoi(argv[1])==330?quartzChooseDialect():qDialect(150)));
    assert(qgl.prefix && strstr(qgl.prefix,argv[1]));
    assert(quartzGLResolve("glShaderSource",NULL)==(void *)qSource);
    char name[256],src[65536],reason[1024];
    int total=0,failed=0;
    while(scanf("%255s",name)==1){
        unsigned p=qgl.createProgram();
        for(int i=0;i<2;i++){
            int length;
            assert(scanf("%d",&length)==1 && length>0 && length<(int)sizeof src);
            assert(getchar()=='\n' && fread(src,1,length,stdin)==(size_t)length);
            unsigned id=qgl.createShader(i?0x8b30:0x8b31);
            const char *parts[]={src,src+4};
            int sizes[]={4,length-4};
            qSource(id,2,parts,sizes);
            qCompile(id);
            qgl.attach(p,id);
            qgl.deleteShader(id);
        }
        qgl.link(p);
        int ok=0;
        qgl.programStatus(p,0x8B82,&ok);
        if(!ok){
            qgl.programInfo(p,sizeof reason,NULL,reason);
            LOG("FAIL %s %s",name,reason);
            failed++;
        }
        qgl.deleteProgram(p);
        total++;
    }
    LOG("GLSL %s programs=%d failed=%d translated=%u",argv[1],total,failed,qgl.converted);
    return failed || total!=89 || qgl.converted!=178 || qgl.compiled!=178;
}
