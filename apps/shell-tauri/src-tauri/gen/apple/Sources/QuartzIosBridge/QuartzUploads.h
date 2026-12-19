#pragma once
#include <stdint.h>
#include <string.h>

// ANGLE 6024e9c05548 BufferMtl::setSubDataImpl. Let ANGLE's buffer manager
// order copies and handle busy buffers, unaligned writes and resource lifetime.
#define QUARTZ_STAGE_FEATURE "alwaysUseStagedBufferUpdates"
static inline int quartzStageTarget(const char *version) {
    return version && !strcmp(version,"26.2");
}
typedef unsigned (*QuartzQueryAttrib)(void *,int,intptr_t *);
typedef const char *(*QuartzQueryFeature)(void *,int,int);
static inline const char *quartzUploadStatus(void *display,QuartzQueryAttrib query,
                                           QuartzQueryFeature feature) {
    intptr_t n=0;
    if(!query || !feature || !query(display,0x3465,&n) || n<=0 || n>4096)
        return "unknown";
    for(int i=0;i<n;i++) {
        const char *name=feature(display,0x3460,i);
        if(name && !strcmp(name,QUARTZ_STAGE_FEATURE)) {
            const char *status=feature(display,0x3464,i);
            return status?status:"unknown";
        }
    }
    return "not-listed";
}
