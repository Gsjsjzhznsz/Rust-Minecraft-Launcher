#pragma once
#include <string.h>

// Accept canonical 26.x and 26.x.y releases. The asset index and digest
// come from the matching version JSON, never from the Java major.
typedef struct { int java,lwjgl341,sdl; } QuartzTarget;
static inline QuartzTarget quartzTarget(const char *version,int major) {
    if(major==17 && !strcmp(version,"1.20.1")) return (QuartzTarget){17,0,0};
    if(major==21 && !strcmp(version,"1.21.11")) return (QuartzTarget){21,0,0};
    if(major!=25 || strncmp(version,"26.",3)) return (QuartzTarget){0};
    const char *minor=version+3;
    size_t n=strspn(minor,"0123456789");
    if(!n || *minor=='0') return (QuartzTarget){0};
    const char *tail=minor+n;
    if(*tail && (*tail!='.' || !tail[1] || tail[1+strspn(tail+1,"0123456789")]))
        return (QuartzTarget){0};
    return (QuartzTarget){25,1,n>1 || *minor>='3'};
}
