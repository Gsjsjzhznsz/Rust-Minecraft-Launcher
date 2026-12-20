#pragma once
#include "QuartzUploadLegacy.h"
#include "QuartzUploadStaged.h"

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
