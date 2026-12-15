#include "QuartzInput.h"
#include "QuartzInputBatch.h"
#include <stdatomic.h>
#include <math.h>

static QuartzInputBatch queue=QUARTZ_INPUT_INIT;
static atomic_int ready;

void quartzSurfaceActive(int active) {
    if(active) quartzInputReset(&queue);
    atomic_store(&ready,active);
}
int quartzSurfaceReady(void) { return atomic_load(&ready); }
static uint16_t normalize(double value,double extent) {
    if(value<=0) return 0;
    if(value>=extent) return 65535;
    return (uint16_t)(value/extent*65536);
}
void quartzPointer(double x,double y,double width,double height,int transition) {
    if(!quartzSurfaceReady() || !(width>0 && height>0) || !isfinite(x) || !isfinite(y)) return;
    quartzInputPush(&queue,normalize(x,width),normalize(y,height),transition);
}
int quartzOverflow(void) {
    pthread_mutex_lock(&queue.lock);
    int count=queue.overflow;
    pthread_mutex_unlock(&queue.lock);
    return count;
}
int quartz_input_snapshot(const uint64_t **events) {
    return quartzInputSnapshot(&queue,events);
}
__attribute__((visibility("default"),used))
void pojavRewindEvents(void) { quartzInputRewind(&queue); }
