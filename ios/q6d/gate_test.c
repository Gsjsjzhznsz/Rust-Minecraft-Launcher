#include <assert.h>
#include "QuartzLaunchGate.h"
int main(void) {
    for (int major=14;major<=18;major++) assert(!quartzUsesMirror(major));
    assert(!quartzUsesMirror(25));
    for (int major=26;major<=40;major++) {
        assert(quartzUsesMirror(major));
        assert(quartz_gate(quartzUsesMirror(major),1,0)==QDisconnected);
        assert(quartz_gate(quartzUsesMirror(major),1,1)==QReady);
    }
    for(int attached=-1;attached<=1;attached++){
        assert(quartz_gate(0,1,attached)==QReady);
        assert(quartz_gate(0,0,attached)==QWait);
    }
    for(int jit=0;jit<=1;jit++){
        assert(quartz_gate(1,jit,-1)==(jit?QUnknown:QWait));
        assert(quartz_gate(1,jit,0)==(jit?QDisconnected:QWait));
    }
    assert(quartz_gate(1,0,1)==QWait);
    assert(quartz_gate(1,1,1)==QReady);
    return 0;
}
