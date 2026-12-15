#import "QuartzRuntimeProbe.h"
#import <UIKit/UIKit.h>
#import <QuartzCore/CAMetalLayer.h>
#include <dlfcn.h>
#include <unistd.h>

#import "QuartzIosBridge.h"
extern CAMetalLayer *quartz_probe_game_begin(void);
extern void quartz_probe_result(int result);
extern void quartz_probe_game_end(CAMetalLayer *layer);

#define LOG(...) quartz_probe_event([NSString stringWithFormat:__VA_ARGS__])
#include "QuartzFrame.h"
void quartzRenderLog(const char *message) {
    quartz_probe_event([NSString stringWithUTF8String:message] ?: @"Invalid render log");
}
extern int quartz_native_surface_ready(void);

// JNI calls from a Java worker. Only UIKit operations go to the main queue.
__attribute__((visibility("default"),used))
int quartz_q6_render(QuartzGLCheck check, void *user) {
    @autoreleasepool {
        if (NSThread.isMainThread) return -11;
        LOG(@"Q6 Java thread requesting surface");
        dispatch_semaphore_t ready=dispatch_semaphore_create(0);
        __block CAMetalLayer *layer=nil;
        __block int refresh=0;
        dispatch_async(dispatch_get_main_queue(), ^{
            layer=quartz_probe_game_begin();
            refresh=(int)UIScreen.mainScreen.maximumFramesPerSecond;
            dispatch_semaphore_signal(ready);
        });
        if(dispatch_semaphore_wait(ready,dispatch_time(DISPATCH_TIME_NOW,5*NSEC_PER_SEC))){
            dispatch_async(dispatch_get_main_queue(), ^{quartz_probe_game_end(layer);});
            LOG(@"Q6 UIKit timeout");
            return -12;
        }
        if(!layer) return -13;
        usleep(250000);
        NSString *dir=NSBundle.mainBundle.privateFrameworksPath;
        NSString *gl=[dir stringByAppendingPathComponent:@"libGLESv2.framework/libGLESv2"];
        NSString *egl=[dir stringByAppendingPathComponent:@"libEGL.framework/libEGL"];
        int result=quartzRunAngle((__bridge void *)layer,1,refresh,gl.fileSystemRepresentation,
            egl.fileSystemRepresentation,check,user);
        __block int disposed=0;
        dispatch_semaphore_t finished=dispatch_semaphore_create(0);
        dispatch_async(dispatch_get_main_queue(), ^{
            quartz_probe_result(result);
            quartz_probe_game_end(layer);
            disposed=!quartz_native_surface_ready();
            LOG(@"Q6 disposed ready=%d",quartz_native_surface_ready());
            dispatch_semaphore_signal(finished);
        });
        if(dispatch_semaphore_wait(finished,dispatch_time(DISPATCH_TIME_NOW,5*NSEC_PER_SEC))) return -14;
        return disposed ? result : -15;
    }
}
