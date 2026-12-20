#pragma once
#include <stdlib.h>
// Original path: leave Metal's default per-buffer decision and user overrides
// untouched. No staging pool, shadow copies or additional GL calls in Quartz.
static inline const char *quartzLegacyUploads(void) {
    const char *enabled=getenv("ANGLE_FEATURE_OVERRIDES_ENABLED");
    const char *disabled=getenv("ANGLE_FEATURE_OVERRIDES_DISABLED");
    if((enabled && *enabled) || (disabled && *disabled)) return "external-default";
    return "driver-default";
}
