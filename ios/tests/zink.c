// Linux headless integration test. Pass a llvmpipe-capable libOSMesa.so.8.
#include "QuartzFrame.h"
#include "QuartzInput.h"
#include <assert.h>
#include <stdio.h>
#include <string.h>
void quartzRenderLog(const char *line){puts(line);}
void quartzCheckGameLogs(int frame){}
int quartzDrain(QuartzEvent *out,double timeout){return 0;}
void pojavRewindEvents(void){}
int quartz_input_snapshot(const uint64_t **events){return 0;}
static int show(void *v,const void *pixels,int w,int h) {
    const unsigned char *p=pixels;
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
    unsigned tex,raw[256],result[256];
    gen(1,&tex);
    bind(0x0DE1,tex);
    image(0x0DE1,0,0x8058,16,16,0,0x1908,0x1401,NULL);
    for(int i=0;i<2048;i++){
        memset(raw,i&255,sizeof raw);
        sub(0x0DE1,0,0,0,16,16,0x1908,0x1401,raw);
    }
    get(0x0DE1,0,0x1908,0x1401,result);
    assert(!error() && !memcmp(raw,result,sizeof raw));
    puts("2048 ordered texture uploads OK");
    for(int i=0;i<4;i++){
        const uint64_t *events=NULL;
        assert(f->poll(f,&events)==0);
        color(0,0,1,1); clear(0x4000);
        assert(f->present(f));
    }
    return 1;
}
int main(int argc,char **argv) {
    assert(argc==2);
    return quartzRunOSMesa("llvmpipe",argv,127,63,60,argv[1],show,run,NULL)!=1;
}
