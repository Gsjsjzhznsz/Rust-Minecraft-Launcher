#pragma once
#ifdef __cplusplus
extern "C" {
#endif
void quartzLogStart(const char *directory);
void quartzGameLogPaths(const char *docs,const char *game);
void quartzCheckGameLogs(int frame);
void quartzRenderLog(const char *message);
void quartz_probe_install(void);
#ifdef __cplusplus
}
#endif
#ifdef __OBJC__
#import <Foundation/Foundation.h>
static inline void quartz_probe_event(NSString *message) {
    quartzRenderLog(message.UTF8String);
}
#endif
