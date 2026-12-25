// Linux headless integration test. Pass a llvmpipe-capable libOSMesa.so.8.
#include "QuartzFrame.h"
#include "QuartzPacing.h"
#include "QuartzInput.h"
#include <assert.h>
#include <stddef.h>
#include <stdio.h>
#include <string.h>
static int admitted,direct,firstSamples,windows;
void quartzRenderLog(const char *line){
    if(strstr(line,"ATLAS_ACTIVE")) admitted++;
    if(strstr(line,"ZINK_PBO n=1 ")) firstSamples++;
    if(strstr(line,"ZINK_PBO n=120 ")) windows++;
    puts(line);
}
void quartzCheckGameLogs(int frame){}
int quartzDrain(QuartzEvent *out,double timeout){return 0;}
void pojavRewindEvents(void){}
int quartz_input_snapshot(const uint64_t **events){return 0;}
static int shown;
static int show(void *v,const void *pixels,int w,int h,int bottomUp) {
    const unsigned char *p=pixels;
    assert(bottomUp);shown++;
    assert(p[1]==(shown%2?0:255));
    assert(w==127 && h==63 && p[0]==255 && p[2]==0 && p[3]==255);
    return 1;
}
static int run(void *user,QuartzFrame *f) {
    assert(f->current()==f->ctx);
    void (*color)(float,float,float,float)=f->resolve("glClearColor",NULL);
    void (*clear)(unsigned)=f->resolve("glClear",NULL);
    assert(color && clear);
    void (*gen)(int,unsigned *)=f->resolve("glGenTextures",NULL);
    void (*bind)(unsigned,unsigned)=f->resolve("glBindTexture",NULL);
    void (*image)(unsigned,int,int,int,int,int,unsigned,unsigned,const void *)=f->resolve("glTexImage2D",NULL);
    void (*sub)(unsigned,int,int,int,int,int,unsigned,unsigned,const void *)=f->resolve("glTexSubImage2D",NULL);
    void (*get)(unsigned,int,unsigned,unsigned,void *)=f->resolve("glGetTexImage",NULL);
    unsigned (*error)(void)=f->resolve("glGetError",NULL);
    assert(gen && bind && image && sub && get && error);
    void (*create)(int,unsigned *)=f->resolve("glCreateBuffers",NULL);
    void (*storage)(unsigned,ptrdiff_t,const void *,unsigned)=f->resolve("glNamedBufferStorage",NULL);
    void (*update)(unsigned,ptrdiff_t,ptrdiff_t,const void *)=f->resolve("glNamedBufferSubData",NULL);
    void (*copy)(unsigned,unsigned,ptrdiff_t,ptrdiff_t,ptrdiff_t)=f->resolve("glCopyNamedBufferSubData",NULL);
    void *(*map)(unsigned,ptrdiff_t,ptrdiff_t,unsigned)=f->resolve("glMapNamedBufferRange",NULL);
    unsigned char (*unmap)(unsigned)=f->resolve("glUnmapNamedBuffer",NULL);
    void (*drop)(int,const unsigned *)=f->resolve("glDeleteBuffers",NULL);
    assert(create && storage && update && copy && map && unmap && drop);
    unsigned ids[2],pattern=0x13245768;
    create(2,ids);
    storage(ids[0],32,NULL,0x0100);
    storage(ids[1],32,NULL,1);
    update(ids[0],4,4,&pattern);
    copy(ids[0],ids[1],4,8,4);
    void *mapped=map(ids[1],8,4,1);
    assert(mapped && !memcmp(mapped,&pattern,4));
    assert(unmap(ids[1]));
    drop(2,ids);
    assert(!error());
    void (*genBuf)(int,unsigned *)=f->resolve("glGenBuffers",NULL);
    void (*genVao)(int,unsigned *)=f->resolve("glGenVertexArrays",NULL);
    void (*delVao)(int,const unsigned *)=f->resolve("glDeleteVertexArrays",NULL);
    void (*data)(unsigned,ptrdiff_t,const void *,unsigned)=f->resolve("glNamedBufferData",NULL);
    assert(genBuf && genVao && delVao && data);
    unsigned vao;
    genVao(1,&vao);
    genBuf(2,ids);
    drop(2,ids);
    delVao(1,&vao);
    create(1,ids);
    data(ids[0],4,&pattern,0x88E4);
    mapped=map(ids[0],0,4,1);
    assert(mapped && !memcmp(mapped,&pattern,4) && unmap(ids[0]));
    drop(1,ids);
    assert(!error());
    unsigned tex,raw[256],result[256];
    unsigned cold[4];
    gen(4,cold);
    for(int i=0;i<4;i++){
        bind(0x0DE1,cold[i]);
        image(0x0DE1,0,0x8058,1024,1024,0,0x1908,0x1401,NULL);
    }
    gen(1,&tex);
    bind(0x0DE1,tex);
    image(0x0DE1,0,0x8058,16,16,0,0x1908,0x1401,NULL);
    image(0x0DE1,1,0x8058,8,8,0,0x1908,0x1401,NULL);
    memset(raw,23,sizeof raw);
    for(int i=0;i<32;i++) sub(0x0DE1,0,0,0,16,16,0x1908,0x1401,raw);
    assert(!admitted);
    color(0,0,1,1);clear(0x4000);
    assert(f->present(f));
    sub(0x0DE1,0,0,0,1,1,0x1908,0x1401,raw);
    get(0x0DE1,0,0x1908,0x1401,result);
    assert(admitted==(direct?0:1) && !memcmp(raw,result,sizeof raw));
    for(int i=0;i<2048;i++){
        memset(raw,i&255,sizeof raw);
        sub(0x0DE1,0,0,0,16,16,0x1908,0x1401,raw);
    }
    get(0x0DE1,0,0x1908,0x1401,result);
    assert(!error() && !memcmp(raw,result,sizeof raw));
    puts("2048 ordered texture uploads OK");
    void (*store)(unsigned,int)=f->resolve("glPixelStorei",NULL);
    void (*integer)(unsigned,int *)=f->resolve("glGetIntegerv",NULL);
    void (*remove)(int,const unsigned *)=f->resolve("glDeleteTextures",NULL);
    unsigned src[16];
    for(int k=0;k<16;k++) src[k]=0x12340000+k;
    store(0x0CF2,4);store(0x0CF3,1);store(0x0CF4,1);store(0x0CF5,8);
    sub(0x0DE1,0,0,0,2,2,0x1908,0x1401,src);
    sub(0x0DE1,1,1,1,2,2,0x1908,0x1401,src);
    sub(0x0DE1,0,14,14,2,2,0x1908,0x1401,src);
    get(0x0DE1,0,0x1908,0x1401,result);
    assert(!error() && result[0]==src[5] && result[17]==src[10]);
    assert(result[128]==raw[128] && result[255]==src[10]);
    get(0x0DE1,1,0x1908,0x1401,result);
    assert(!error() && result[9]==src[5] && result[18]==src[10]);
    int value=0;
    integer(0x0CF2,&value);assert(value==4);
    integer(0x0CF5,&value);assert(value==8);
    integer(0x0CF4,&value);assert(value==1);
    integer(0x0CF3,&value);assert(value==1);
    assert(admitted==(direct?0:2));
    remove(1,&tex);
    remove(4,cold);
    puts("Disjoint atlas writes, mip levels and unpack state OK");
    for(int i=0;i<244;i++){
        const uint64_t *events=NULL;
        assert(f->poll(f,&events)==0);
        color(0,i%2?0:1,1,1); clear(0x4000);
        store(0x0D02,139);store(0x0D03,1);store(0x0D04,2);store(0x0D05,8);
        assert(f->present(f));
        integer(0x0D02,&value);assert(value==139);
        integer(0x0D03,&value);assert(value==1);
        integer(0x0D04,&value);assert(value==2);
        integer(0x0D05,&value);assert(value==8);
        assert(!error());
    }
    assert(shown==244 && firstSamples==1 && windows==2);
    return 1;
}
int main(int argc,char **argv) {
    assert(argc==2 || argc==3);
    direct=argc==3;
    if(direct) quartzConfigureZink("26.4.1");
    return quartzRunOSMesa("llvmpipe",argv,127,63,60,argv[1],show,run,NULL)!=1;
}
