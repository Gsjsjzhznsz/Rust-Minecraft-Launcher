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
// Compare nonzero base vertex and rebased draws, including subsequent VAO reuse.
static void testGui(void *lib) {
#define FN(name,...) void (*name)(__VA_ARGS__)=dlsym(lib,#name); assert(name)
    FN(glGenVertexArrays,int,unsigned *);
    FN(glBindVertexArray,unsigned);
    FN(glGenBuffers,int,unsigned *);
    FN(glBufferData,unsigned,ptrdiff_t,const void *,unsigned);
    FN(glEnableVertexAttribArray,unsigned);
    FN(glUseProgram,unsigned);
    FN(glGenFramebuffers,int,unsigned *);
    FN(glBindFramebuffer,unsigned,unsigned);
    FN(glGenTextures,int,unsigned *);
    FN(glFramebufferTexture2D,unsigned,unsigned,unsigned,unsigned,int);
    FN(glViewport,int,int,int,int);
    FN(glClear,unsigned);
    FN(glReadPixels,int,int,int,int,unsigned,unsigned,void *);
#undef FN
    unsigned vao,v[2],fb,tex;
    glGenFramebuffers(1,&fb); glBindFramebuffer(0x8D40,fb);
    glGenTextures(1,&tex); cloud.bind(0x0DE1,tex);
    qgl.image(0x0DE1,0,0x8058,8,8,0,0x1908,0x1401,NULL);
    glFramebufferTexture2D(0x8D40,0x8CE0,0x0DE1,tex,0);
    glViewport(0,0,8,8);
    const char *src[]={
        "#version 330\nlayout(location=0) in vec3 p;layout(location=1) in vec2 UV0;"
        "layout(location=2) in vec4 Color;layout(location=3) in ivec2 light;out vec2 texCoord0;out vec4 c;"
        "void main(){gl_Position=vec4(p,1);texCoord0 = UV0;c=Color;c.b+=float(light.x)/255.;}",
        "#version 330\nin vec2 texCoord0;in vec4 c;out vec4 o;void main(){o=vec4(texCoord0,c.b,1);}"};
    unsigned program=qgl.createProgram();
    for(int i=0;i<2;i++){
        unsigned shader=qgl.createShader(i?0x8B30:0x8B31);
        qSource(shader,1,src+i,NULL); qgl.compile(shader);
        qgl.attach(program,shader); qgl.deleteShader(shader);
    }
    qgl.link(program);
    int ok=0; qgl.programStatus(program,0x8B82,&ok); assert(ok && indexed.available);
    glUseProgram(program);
    glGenVertexArrays(1,&vao); glBindVertexArray(vao);
    glGenBuffers(2,v);
    struct Vertex { float p[3],uv[2]; unsigned rgba; };
    struct Vertex vertices[8]={
        [4]={{-1,-1,0},{0,0},~0u},{{1,-1,0},{1,0},~0u},
        {{1,1,0},{1,1},~0u},{{-1,1,0},{0,1},~0u}};
    unsigned short ix[]={0,1,2,2,3,0};
    cloud.buffer(0x8892,v[0]);glBufferData(0x8892,sizeof vertices,vertices,0x88E4);
    cloud.buffer(0x8893,v[1]);glBufferData(0x8893,sizeof ix,ix,0x88E4);
    indexed.set(0,3,0x1406,0,24,NULL);
    indexed.set(1,2,0x1406,0,24,(void *)12);
    indexed.set(2,4,0x1401,1,24,(void *)20);
    for(int i=0;i<3;i++) glEnableVertexAttribArray(i);
    unsigned text,buf;
    glGenVertexArrays(1,&text); glBindVertexArray(text);
    glGenBuffers(1,&buf); cloud.buffer(0x8892,buf);
    cloud.buffer(0x8893,v[1]);
    struct Glyph { float p[3]; unsigned color; float uv[2]; short light[2]; } glyphs[8]={0};
    for(int i=4;i<8;i++){
        memcpy(glyphs[i].p,vertices[i].p,12);
        memcpy(glyphs[i].uv,vertices[i].uv,8);
        glyphs[i].light[0]=120;
    }
    glBufferData(0x8892,sizeof glyphs,glyphs,0x88E4);
    indexed.set(0,3,0x1406,0,28,NULL);
    indexed.set(1,2,0x1406,0,28,(void *)16);
    indexed.set(2,4,0x1401,1,28,(void *)12);
    indexed.iset(3,2,0x1402,28,(void *)24);
    for(int i=0;i<4;i++) glEnableVertexAttribArray(i);
    cloud.buffer(0x8892,0);
    unsigned char pixels[256],reference[2][256];
    for(int i=0;i<12;i++) {
        int k=i%2,bound=-1;
        unsigned current=k?text:vao;
        glBindVertexArray(current);
        glClear(0x4000);
        if(i>=2 && i<10) qIndexedBase(4,6,0x1403,NULL,4);
        else indexed.base(4,6,0x1403,NULL,4);
        glReadPixels(0,0,8,8,0x1908,0x1401,pixels);
        if(i<2) memcpy(reference[k],pixels,256);
        assert(pixels[2]==(k?120:255) && !memcmp(pixels,reference[k],256));
        cloud.integer(0x8894,&bound); assert(bound==0);
        cloud.integer(0x85B5,&bound); assert((unsigned)bound==current);
        cloud.integer(0x8895,&bound); assert((unsigned)bound==v[1]);
    }
    assert(indexed.logged==6);
    LOG("GUI base vertex pixel and state checks OK");
}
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
    const char *terrainSrc="#version 330\nuniform usamplerBuffer terrainData;\n"
        "uvec4 decode(usamplerBuffer vertexBuffer,int i){return texelFetch(vertexBuffer,i);}\n"
        "void main(){gl_Position=vec4(decode(terrainData,gl_VertexID));}";
    id=qgl.createShader(0x8B31);
    qSource(id,1,&terrainSrc,NULL);
    qgl.compile(id);
    qgl.status(id,0x8B81,&ok);
    assert(ok && terrain.enabled);
    qgl.deleteShader(id);
    int limit=0;
    qLimits(QMaxTexels,&limit);
    assert(limit==1024*1024);
    unsigned raw[4100],pixels[8192];
    for(int i=0;i<4100;i++) raw[i]=i*71;
    cloud.buffer(0x8F37,b[0]);
    data(0x8F37,sizeof raw,raw,0x88E4);
    qCloudBuffer(QBufferTexture,QRgba32ui,b[0]);
    qCloudBuffer(QBufferTexture,QRgba32ui,b[0]);
    assert(terrain.uploads==1);
    readback(QArrayTexture,0,0x8D99,0x1405,pixels);
    assert(!error() && !memcmp(raw,pixels,sizeof raw));
    raw[4099]=123;
    void (*sub)(unsigned,ptrdiff_t,ptrdiff_t,const void *)=dlsym(lib,"glBufferSubData");
    sub(0x8F37,4099*4,4,raw+4099);
    qMarkWrite(0x8F37,4099*4,4);
    qCloudBuffer(QBufferTexture,QRgba32ui,b[0]);
    readback(QArrayTexture,0,0x8D99,0x1405,pixels);
    assert(!error() && !memcmp(raw,pixels,sizeof raw) && terrain.uploads==2);
    qReleaseBuffers(1,b);
    assert(!terrain.head);
    LOG("Terrain shader, upload, cache and partial update OK");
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
    if(getenv("QUARTZ_TEST_CLOUD")) { testGui(lib); testCloud(lib); return 0; }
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
