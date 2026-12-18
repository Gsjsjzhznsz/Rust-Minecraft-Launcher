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
// Exercise the actual pixel-unpack path on a Mesa GL 3.3 context.
static void testCloud(void *lib) {
    void (*gen)(int,unsigned *)=dlsym(lib,"glGenTextures");
    void (*buffers)(int,unsigned *)=dlsym(lib,"glGenBuffers");
    void (*data)(unsigned,ptrdiff_t,const void *,unsigned)=dlsym(lib,"glBufferData");
    void (*readback)(unsigned,int,unsigned,unsigned,void *)=dlsym(lib,"glGetTexImage");
    unsigned (*error)(void)=dlsym(lib,"glGetError");
    assert(gen && buffers && data && readback && error);
    unsigned id=qgl.createShader(0x8B31);
    const char *shader="#version 330\nuniform isamplerBuffer CloudFaces;\n"
        "void main(){gl_Position=vec4(texelFetch(CloudFaces, gl_VertexID));}";
    qSource(id,1,&shader,NULL);
    qgl.compile(id);
    int ok=0;
    qgl.status(id,0x8B81,&ok);
    assert(ok && cloud.enabled);
    qgl.deleteShader(id);
    unsigned tex,b[2];
    gen(1,&tex);
    buffers(2,b);
    qCloudBind(QBufferTexture,tex);
    unsigned char input[3072],output[3072];
    for(int i=0;i<3072;i++) input[i]=(unsigned char)(i*13);
    int sizes[]={3,1024,1027,3072};
    for(int i=0;i<4;i++) {
        cloud.buffer(QUnpack,b[0]);
        data(QUnpack,sizes[i],input,0x88E4);
        cloud.buffer(QUnpack,b[1]);
        cloud.store(0x0CF5,8);
        cloud.store(0x0CF2,17);
        qCloudBuffer(QBufferTexture,QR8I,b[0]);
        int x=0;
        cloud.integer(0x88EF,&x); assert((unsigned)x==b[1]);
        cloud.integer(0x0CF5,&x); assert(x==8);
        cloud.integer(0x0CF2,&x); assert(x==17);
        memset(output,0,sizeof output);
        readback(QArrayTexture,0,0x8D94,0x1400,output);
        assert(!error() && !memcmp(input,output,sizes[i]));
    }
    LOG("Cloud upload and state restoration OK");
}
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
    if(getenv("QUARTZ_TEST_CLOUD")) { testCloud(lib); return 0; }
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
