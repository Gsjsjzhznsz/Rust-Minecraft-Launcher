#include "QuartzWindow.h"
#include <assert.h>
static int sink(void *user,int kind,int a,int b) {
    int *n=user;
    if(!kind) assert(a==30 && b==15);
    else assert(a==((++*n)&1));
    return 1;
}
int main(void) {
    assert(quartzFramebufferEvent(UINT64_C(0x1ffffffff),440,956)==((UINT64_C(1)<<32)|(439<<16)|955));
    assert(quartzFramebufferEvent(0x80008000,956,440)==((478<<16)|220));
    assert(quartzFramebufferEvent(0,1,1)==0);
    QuartzWindow w={0};
    quartzDefaultHints(&w);
    assert(quartzHint(&w,0x22002,3) && quartzHint(&w,0x22003,2));
    assert(quartzHint(&w,0x22008,0x32001));
    assert(!quartzOpen(&w,640,480,3,1,1));
    assert(!quartzOpen(&w,640,480,3,3,0));
    assert(quartzOpen(&w,640,480,3,3,1));
    assert(!quartzOpen(&w,640,480,3,3,1));
    int count=0;
    uint64_t event=((uint64_t)4<<32)|(30<<16)|15;
    assert(quartzDispatch(&w,event,sink,&count));
    assert(quartzDispatch(&w,event,sink,&count));
    assert(count==4 && w.transitions==4);
}
