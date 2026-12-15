#include "QuartzMemory.h"
#include "QuartzInput.h"
#include <assert.h>
#include <math.h>
static int reserve(int mb) { return mb<=1200; }
static int accept(int mb) { return mb!=2048; }
static int reject(int mb) { return -1; }
int main(void) {
    assert(quartzHeap(0,4096,0,0,0,0,reserve,reject)==1024);
    assert(quartzHeap(1400,4096,0,0,0,0,reserve,reject)==1024);
    assert(quartzHeap(0,4096,896,800,1,0,reserve,reject)==512);
    assert(quartzHeap(0,4096,896,800,1,0,reserve,accept)==1024);
    assert(quartzHeap(0,4096,32,0,0,1,reserve,reject)==256);
    assert(quartzHeap(768,4096,4096,640,0,1,reserve,reject)==640);
    const uint64_t *events;
    quartzSurfaceActive(1);
    quartzPointer(NAN,0,1,1,1);
    quartzPointer(-1,999,100,100,1);
    quartzPointer(50,50,100,100,1);
    assert(quartz_input_snapshot(&events)==2);
    assert(events[0]==UINT64_C(0x10000ffff) && events[1]==UINT64_C(0x280008000));
    pojavRewindEvents();
    quartzSurfaceActive(0);
    quartzPointer(0,0,1,1,1);
    assert(!quartzSurfaceReady() && !quartzOverflow() && !quartz_input_snapshot(&events));
}
