#pragma once
#include <stdint.h>
#include <string.h>
#include <stdlib.h>


// Upload policy is independent of the launch catalog and Java/SDL versions.
// Parse the numeric release family, including builds like 26.1-pre-1.
static inline int quartzStageTarget(const char *version) {
    if(!version || *version<'1' || *version>'9') return 0;
    unsigned major=0;
    const char *p=version;
    while(*p>='0' && *p<='9') {
        if(major<26) major=major*10+(unsigned)(*p-'0');
        ++p;
    }
    return major>=26 && (!*p || (*p=='.' && p[1]>='0' && p[1]<='9'));
}

// ANGLE 6024e9c05548 BufferMtl::setSubDataImpl. Let ANGLE's buffer manager
// order copies and handle busy buffers, unaligned writes and resource lifetime.
#define QUARTZ_STAGE_FEATURE "alwaysUseStagedBufferUpdates"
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

// ANGLE parses colon-separated lists. Preserve unrelated flags and only
// replace the staging feature itself. Copy both lists before changing environ.
static inline char *qStageList(const char *list,int enable) {
    const char *feature=QUARTZ_STAGE_FEATURE;
    size_t len=strlen(feature);
    char *out=malloc((list?strlen(list):0)+len+2);
    if(!out) return NULL;
    char *w=out;
    for(const char *p=list;p && *p;) {
        size_t n=strcspn(p,":");
        if(n && (n!=len || memcmp(p,feature,n))) {
            if(w!=out) *w++=':';
            memcpy(w,p,n); w+=n;
        }
        p+=n;
        if(*p) ++p;
    }
    if(enable) {
        if(w!=out) *w++=':';
        memcpy(w,feature,len); w+=len;
    }
    *w=0;
    return out;
}
static inline const char *quartzAngleUploads(const char *version) {
    const char *on="ANGLE_FEATURE_OVERRIDES_ENABLED", *off="ANGLE_FEATURE_OVERRIDES_DISABLED";
    if(!quartzStageTarget(version)) {
        const char *enabled=getenv(on), *disabled=getenv(off);
        return ((enabled && *enabled) || (disabled && *disabled))?"external-default":"driver-default";
    }
    char *enabled=qStageList(getenv(on),1), *disabled=qStageList(getenv(off),0);
    int ok=enabled && disabled && !setenv(on,enabled,1) &&
        !(*disabled?setenv(off,disabled,1):unsetenv(off));
    free(enabled); free(disabled);
    return ok?"staged-requested":"stage-config-failed";
}
