#pragma once
#include <string.h>
typedef struct {
    const char *version, *assetIndex;
    int lwjgl341, sdl, java;
} QuartzTarget;
static inline QuartzTarget quartzTarget(const char *version,int major) {
    static const QuartzTarget targets[]={
        {"1.20.1","5",0,0,17},{"1.21.11","29",0,0,21},
        {"26.1","30",1,0,25},{"26.2","32",1,0,25},{"26.3","34",1,1,25}
    };
    for(unsigned i=0;version && i<sizeof targets/sizeof *targets;i++)
        if(major==targets[i].java && !strcmp(version,targets[i].version)) return targets[i];
    return (QuartzTarget){0};
}
