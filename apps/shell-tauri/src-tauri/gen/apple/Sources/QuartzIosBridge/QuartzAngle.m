#import "QuartzLog.h"
#import <UIKit/UIKit.h>
#import <QuartzCore/CAMetalLayer.h>
#include <dlfcn.h>
#include <unistd.h>

#import "QuartzIosBridge.h"
int quartzThermalState(void) { return (int)NSProcessInfo.processInfo.thermalState; }
extern CAMetalLayer *quartz_probe_game_begin(void);
extern void quartz_probe_result(int result);
extern void quartz_probe_game_end(CAMetalLayer *layer);

#define LOG(...) quartz_probe_event([NSString stringWithFormat:__VA_ARGS__])
#include "QuartzFrame.h"
#include "QuartzPacing.h"
#include "QuartzInput.h"
#import <Metal/Metal.h>
#include "QuartzDisplay.h"
#include <pthread.h>
#include <time.h>

// One surface per process. No file I/O, object captures or GPU waits in callbacks.
static pthread_mutex_t displayLock=PTHREAD_MUTEX_INITIALIZER;
static QuartzDisplayTrace displayTrace;
QuartzDisplayTrace quartzDisplaySnapshot(void) {
    pthread_mutex_lock(&displayLock);
    QuartzDisplayTrace result=quartzTakeDisplay(&displayTrace);
    pthread_mutex_unlock(&displayLock);
    // Convert Core Animation time to the same uptime basis as SUBMIT_PEAK.
    if(result.at>0) {
        struct timespec ts;
        if(!clock_gettime(CLOCK_MONOTONIC,&ts))
            result.at+=ts.tv_sec+ts.tv_nsec/1e9-CACurrentMediaTime();
    }
    return result;
}
int quartz_ios_renderer(int value) {
    NSUserDefaults *prefs=NSUserDefaults.standardUserDefaults;
    if(value>=QuartzANGLE && value<=QuartzMG) [prefs setInteger:value forKey:@"QuartzRenderer"];
    if(![prefs objectForKey:@"QuartzRenderer"]) return [prefs boolForKey:@"QuartzUseZink"]?QuartzZink:QuartzANGLE;
    NSInteger saved=[prefs integerForKey:@"QuartzRenderer"];
    return saved>=QuartzANGLE && saved<=QuartzMG ? (int)saved : QuartzANGLE;
}
static int launchRenderer;
int quartzLaunchRenderer(void) { return launchRenderer; }
int quartzSelectForLaunch(void) { return launchRenderer=quartz_ios_renderer(-1); }

// Keep a pair of shared staging buffers. Never overwrite a pending GPU copy.
@interface QuartzBlit : NSObject {
@public
    CAMetalLayer *layer;
    id<MTLCommandQueue> queue;
    id<MTLBuffer> slots[2];
    id<MTLCommandBuffer> pending[2];
    unsigned next;
}
@end
@implementation QuartzBlit
@end
static int quartzShowPixels(void *opaque,const void *src,int w,int h,int bottomUp) {
    @autoreleasepool {
        QuartzBlit *blit=(__bridge QuartzBlit *)opaque;
        unsigned slot=blit->next++%2;
        id<MTLCommandBuffer> last=blit->pending[slot];
        [last waitUntilCompleted];
        if(last.status==MTLCommandBufferStatusError){
            LOG(@"Q14E ZINK_BLIT %@",last.error);
            return 0;
        }
        NSUInteger row=(NSUInteger)w*4, stride=(row+255)&~(NSUInteger)255;
        if(!blit->slots[slot])
            blit->slots[slot]=[blit->layer.device newBufferWithLength:stride*h options:MTLResourceStorageModeShared];
        id<MTLBuffer> buffer=blit->slots[slot];
        if(!buffer) return 0;
        unsigned char *dst=buffer.contents;
        if(!bottomUp && row==stride) memcpy(dst,src,row*h);
        else for(int y=0;y<h;y++) memcpy(dst+y*stride,(const unsigned char *)src+(bottomUp?h-1-y:y)*row,row);
        id<CAMetalDrawable> drawable=[blit->layer nextDrawable];
        if(!drawable) {
            pthread_mutex_lock(&displayLock);
            displayTrace.missing++;
            pthread_mutex_unlock(&displayLock);
            return 1;
        }
        if(drawable.texture.width!=(NSUInteger)w || drawable.texture.height!=(NSUInteger)h) {
            LOG(@"Q14E ZINK_SIZE drawable mismatch");
            return 0;
        }
        id<MTLCommandBuffer> command=[blit->queue commandBuffer];
        id<MTLBlitCommandEncoder> encoder=[command blitCommandEncoder];
        if(!encoder) return 0;
        [encoder copyFromBuffer:buffer sourceOffset:0 sourceBytesPerRow:stride sourceBytesPerImage:stride*h
             sourceSize:MTLSizeMake(w,h,1) toTexture:drawable.texture destinationSlice:0 destinationLevel:0
             destinationOrigin:MTLOriginMake(0,0,0)];
        [encoder endEncoding];
        [drawable addPresentedHandler:^(id<MTLDrawable> shown) {
            double at=shown.presentedTime;
            pthread_mutex_lock(&displayLock);
            quartzRecordDisplay(&displayTrace,at);
            pthread_mutex_unlock(&displayLock);
        }];
        [command presentDrawable:drawable];
        [command commit];
        blit->pending[slot]=command;
        return 1;
    }
}
static int startZink(CAMetalLayer *layer,int refresh,NSString *dir,QuartzGLCheck check,void *user) {
    NSString *file=[dir stringByAppendingPathComponent:@"libMoltenVK.dylib"];
    void *vk=dlopen(file.fileSystemRepresentation,RTLD_NOW|RTLD_LOCAL);
    if(!vk || !dlsym(vk,"vkGetInstanceProcAddr")){
        LOG(@"Q14E ZINK_DEP MoltenVK %s",dlerror());return -47;
    }
    __attribute__((objc_precise_lifetime)) QuartzBlit *blit=[QuartzBlit new];
    blit->layer=layer;
    blit->queue=[layer.device newCommandQueue];
    if(!blit->queue) return -48;
    CGSize size=layer.drawableSize;
    NSString *path=[dir stringByAppendingPathComponent:@"libOSMesa.8.dylib"];
    return quartzRunOSMesa("zink",(__bridge void *)blit,(int)size.width,(int)size.height,refresh,
        path.fileSystemRepresentation,quartzShowPixels,check,user);
}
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
        NSString *gl=[dir stringByAppendingPathComponent:[NSString stringWithUTF8String:quartzGLLibrary(launchRenderer)]];
        NSString *egl=[dir stringByAppendingPathComponent:@"libEGL.framework/libEGL"];
        int result=launchRenderer==QuartzZink?startZink(layer,refresh,dir,check,user):quartzRunAngle((__bridge void *)layer,launchRenderer==QuartzMG?QuartzMGGL:QuartzCoreGL,refresh,gl.fileSystemRepresentation,
            egl.fileSystemRepresentation,check,user);
        __block int disposed=0;
        dispatch_semaphore_t finished=dispatch_semaphore_create(0);
        dispatch_async(dispatch_get_main_queue(), ^{
            quartz_probe_result(result);
            quartz_probe_game_end(layer);
            disposed=!quartzSurfaceReady();
            LOG(@"Q6 disposed ready=%d",quartzSurfaceReady());
            dispatch_semaphore_signal(finished);
        });
        if(dispatch_semaphore_wait(finished,dispatch_time(DISPATCH_TIME_NOW,5*NSEC_PER_SEC))) return -14;
        return disposed ? result : -15;
    }
}
