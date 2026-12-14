#import "QuartzRuntimeProbe.h"
#import <UIKit/UIKit.h>
#import <Metal/Metal.h>
#include <pthread.h>
#include <stdio.h>
#include <errno.h>
#include <dlfcn.h>

// Low-frequency milestones only. Never emit argv, account data or absolute paths.
void quartz_probe_event(NSString *event) {
    int saved = errno;
    @autoreleasepool {
        static NSString *path;
        static dispatch_once_t once;
        dispatch_once(&once, ^{
            NSString *dir = NSSearchPathForDirectoriesInDomains(NSDocumentDirectory, NSUserDomainMask, YES).firstObject;
            path = [dir stringByAppendingPathComponent:@"quartz-probe.log"];
            if ([NSFileManager.defaultManager attributesOfItemAtPath:path error:nil].fileSize > 512 * 1024) {
                NSString *old = [path stringByAppendingString:@".old"];
                [NSFileManager.defaultManager removeItemAtPath:old error:nil];
                [NSFileManager.defaultManager moveItemAtPath:path toPath:old error:nil];
            }
        });
        uint64_t tid = 0;
        pthread_threadid_np(NULL, &tid);
        FILE *out = path ? fopen(path.fileSystemRepresentation, "a") : NULL;
        if (out) {
            fprintf(out, "%.3f uptime=%.3f tid=%llu %s\n", NSDate.date.timeIntervalSince1970,
                    NSProcessInfo.processInfo.systemUptime, (unsigned long long)tid, event.UTF8String);
            fclose(out);
        } else {
            NSLog(@"[QuartzProbe] %@", event);
        }
    }
    errno = saved;
}

// Render a solid red 4x4 target without touching the game's layer or drawables.
static void probeMetal(void) {
    quartz_probe_event(@"METAL BEGIN");
    id<MTLDevice> device = MTLCreateSystemDefaultDevice();
    if (!device) { quartz_probe_event(@"METAL FAIL no_device"); return; }
    MTLTextureDescriptor *desc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA8Unorm
        width:4 height:4 mipmapped:NO];
    desc.storageMode = MTLStorageModeShared;
    desc.usage = MTLTextureUsageRenderTarget;
    id<MTLTexture> texture = [device newTextureWithDescriptor:desc];
    id<MTLCommandQueue> queue = [device newCommandQueue];
    id<MTLCommandBuffer> cmd = [queue commandBuffer];
    if (!texture || !cmd) { quartz_probe_event(@"METAL FAIL allocation"); return; }
    MTLRenderPassDescriptor *pass = [MTLRenderPassDescriptor renderPassDescriptor];
    pass.colorAttachments[0].texture = texture;
    pass.colorAttachments[0].loadAction = MTLLoadActionClear;
    pass.colorAttachments[0].storeAction = MTLStoreActionStore;
    pass.colorAttachments[0].clearColor = MTLClearColorMake(1, 0, 0, 1);
    id<MTLRenderCommandEncoder> enc = [cmd renderCommandEncoderWithDescriptor:pass];
    if (!enc) { quartz_probe_event(@"METAL FAIL encoder"); return; }
    [enc endEncoding];
    [cmd addCompletedHandler:^(id<MTLCommandBuffer> result) {
        if (result.status != MTLCommandBufferStatusCompleted) {
            quartz_probe_event([NSString stringWithFormat:@"METAL FAIL gpu=%ld", (long)result.error.code]);
            return;
        }
        uint8_t pixel[4] = {0};
        [texture getBytes:pixel bytesPerRow:4 fromRegion:MTLRegionMake2D(2,2,1,1) mipmapLevel:0];
        BOOL valid = pixel[0] == 255 && !pixel[1] && !pixel[2] && pixel[3] == 255;
        quartz_probe_event([NSString stringWithFormat:@"METAL %@ rgba=%u,%u,%u,%u",
                            valid ? @"OK" : @"FAIL", pixel[0], pixel[1], pixel[2], pixel[3]]);
    }];
    [cmd commit];
}

// Compare the running process with the ten names resolved by Amethyst GLFW.
// A missing name is evidence for comparison, not a reason to abort Quartz.
static void probeExports(void) {
    NSArray<NSString *> *names = @[@"pojavInit", @"pojavCreateContext",
        @"pojavGetCurrentContext", @"pojavMakeCurrent", @"pojavTerminate",
        @"pojavSetWindowHint", @"pojavSwapBuffers", @"pojavSwapInterval",
        @"pojavPumpEvents", @"pojavRewindEvents"];
    NSMutableArray *missing = [NSMutableArray array];
    for (NSString *name in names) {
        if (!dlsym(RTLD_DEFAULT, name.UTF8String)) [missing addObject:name];
        (void)dlerror();
    }
    quartz_probe_event([NSString stringWithFormat:@"GLFW visible=%lu/%lu missing=%@",
        (unsigned long)(names.count - missing.count), (unsigned long)names.count,
        [missing componentsJoinedByString:@","]]);
}

void quartz_angle_start(void);
void quartz_probe_install(void) {
    @autoreleasepool {
        quartz_probe_event([NSString stringWithFormat:@"SESSION Q2 base=2fc6d01 os=%@ bundled_jres=%d",
            NSProcessInfo.processInfo.operatingSystemVersionString,
            [NSBundle.mainBundle pathForResource:@"jres" ofType:nil] != nil]);
        [NSNotificationCenter.defaultCenter addObserverForName:UIApplicationDidBecomeActiveNotification
            object:nil queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *note) {
                static dispatch_once_t first;
                dispatch_once(&first, ^{
                    if ([NSBundle.mainBundle pathForResource:@"ANGLE-LICENSE" ofType:@"txt"]) quartz_angle_start();
                    dispatch_async(dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
                        @autoreleasepool { probeExports(); probeMetal(); }
                    });
                });
            }];
    }
}
