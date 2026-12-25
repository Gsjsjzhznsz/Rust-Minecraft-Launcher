#include "QuartzInputBatch.h"
#include <assert.h>
int main(void) {
    QuartzInputBatch q=QUARTZ_INPUT_INIT;
    const uint64_t *batch;
    quartzInputPush(&q,10,20,1,NULL);
    quartzInputPush(&q,30,40,0,NULL);
    quartzInputPush(&q,55,60,1,NULL);
    assert(quartzInputSnapshot(&q,&batch)==3);
    assert(batch[0]==((1ULL<<32)|(10<<16)|20));
    assert(batch[1]==((1ULL<<32)|(30<<16)|40));
    assert(batch[2]>>32==2);
    quartzInputPush(&q,80,90,1,NULL);
    assert(quartzInputSnapshot(&q,&batch)==3);
    quartzInputRewind(&q);
    assert(quartzInputSnapshot(&q,&batch)==1 && batch[0]>>32==3);
    quartzInputRewind(&q);
    for(int i=0;i<QuartzMaxInput;i++) quartzInputPush(&q,i,i,0,NULL);
    quartzInputPush(&q,99,99,1,NULL);
    assert(quartzInputSnapshot(&q,&batch)==QuartzMaxInput && q.overflow==1);
    assert(batch[QuartzMaxInput-1]>>32==4);
    quartzInputReset(&q);
    assert(quartzInputSnapshot(&q,&batch)==0 && q.overflow==0);
    return 0;
}
