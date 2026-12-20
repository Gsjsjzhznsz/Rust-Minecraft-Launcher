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
