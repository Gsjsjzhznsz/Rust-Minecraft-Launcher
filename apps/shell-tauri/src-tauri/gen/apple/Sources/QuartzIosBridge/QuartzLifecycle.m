#import "QuartzLifecycle.h"
#import <AVFoundation/AVFoundation.h>
#import <UIKit/UIKit.h>
#include <stdatomic.h>
#include <pthread.h>

NSNotificationName const QuartzIosDidEnterBackgroundNotification = @"QuartzIosDidEnterBackgroundNotification";
NSNotificationName const QuartzIosDidReturnToForegroundNotification = @"QuartzIosDidReturnToForegroundNotification";

static atomic_int gQuartzIosInBackground = 0;
static pthread_mutex_t gQuartzBgMutex = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t gQuartzBgCond = PTHREAD_COND_INITIALIZER;

static void quartz_ios_set_background_state(int inBg) {
    pthread_mutex_lock(&gQuartzBgMutex);
    atomic_store_explicit(&gQuartzIosInBackground, inBg, memory_order_release);
    if (!inBg) {
        pthread_cond_broadcast(&gQuartzBgCond);
    }
    pthread_mutex_unlock(&gQuartzBgMutex);
}

int quartz_ios_is_in_background(void) {
    return atomic_load_explicit(&gQuartzIosInBackground, memory_order_acquire);
}

void quartz_ios_wait_for_foreground(void) {
    if (atomic_load_explicit(&gQuartzIosInBackground, memory_order_acquire) == 0) return;
    if ([NSThread isMainThread]) return;
    pthread_mutex_lock(&gQuartzBgMutex);
    while (atomic_load_explicit(&gQuartzIosInBackground, memory_order_acquire) != 0) {
        pthread_cond_wait(&gQuartzBgCond, &gQuartzBgMutex);
    }
    pthread_mutex_unlock(&gQuartzBgMutex);
}

void quartz_ios_audio_session_configure(void) {
    @autoreleasepool {
        AVAudioSession *session = [AVAudioSession sharedInstance];
        NSError *err = nil;
        // AVAudioSessionCategoryPlayback routes to Bluetooth A2DP / headphones by default.
        // Passing AllowBluetooth (HFP mic) with Playback is invalid and fails with OSStatus -50.
        AVAudioSessionCategoryOptions opts = AVAudioSessionCategoryOptionMixWithOthers;
        if (![session setCategory:AVAudioSessionCategoryPlayback
                             mode:AVAudioSessionModeDefault
                          options:opts
                            error:&err]) {
            NSLog(@"[QuartzLifecycle] AVAudioSession setCategory failed: %@", err);
        }
        err = nil;
        if (![session setActive:YES error:&err]) {
            NSLog(@"[QuartzLifecycle] AVAudioSession setActive(YES) failed: %@", err);
        }
    }
}

@interface QuartzLifecycleManager : NSObject
+ (instancetype)shared;
- (void)install;
@end

@implementation QuartzLifecycleManager {
    BOOL _installed;
}

+ (void)load {
    [[self shared] install];
}

+ (instancetype)shared {
    static QuartzLifecycleManager *inst = nil;
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        inst = [[QuartzLifecycleManager alloc] init];
    });
    return inst;
}

- (void)install {
    @synchronized(self) {
        if (_installed) return;
        _installed = YES;
    }

    NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
    [nc addObserver:self
           selector:@selector(onDidFinishLaunching:)
               name:UIApplicationDidFinishLaunchingNotification
             object:nil];
    [nc addObserver:self
           selector:@selector(onWillResignActive:)
               name:UIApplicationWillResignActiveNotification
             object:nil];
    [nc addObserver:self
           selector:@selector(onDidEnterBackground:)
               name:UIApplicationDidEnterBackgroundNotification
             object:nil];
    [nc addObserver:self
           selector:@selector(onWillEnterForeground:)
               name:UIApplicationWillEnterForegroundNotification
             object:nil];
    [nc addObserver:self
           selector:@selector(onDidBecomeActive:)
               name:UIApplicationDidBecomeActiveNotification
             object:nil];
    [nc addObserver:self
           selector:@selector(onAudioInterruption:)
               name:AVAudioSessionInterruptionNotification
             object:nil];
    [nc addObserver:self
           selector:@selector(onAudioRouteChange:)
               name:AVAudioSessionRouteChangeNotification
             object:nil];
}

- (void)onDidFinishLaunching:(NSNotification *)note {
    (void)note;
    quartz_ios_set_background_state(0);
    quartz_ios_audio_session_configure();
}

- (void)onWillResignActive:(NSNotification *)note {
    (void)note;
    // Mark backgrounded early on resign-active so MetalFX / FrameGen stops
    // scheduling new async interpolation command buffers before suspension.
    quartz_ios_set_background_state(1);
}

- (void)onDidEnterBackground:(NSNotification *)note {
    (void)note;
    quartz_ios_set_background_state(1);
    [[NSNotificationCenter defaultCenter] postNotificationName:QuartzIosDidEnterBackgroundNotification
                                                        object:nil];
    NSLog(@"[QuartzLifecycle] App entered background — GPU presentation suspended");
}

- (void)onWillEnterForeground:(NSNotification *)note {
    (void)note;
    quartz_ios_set_background_state(0);
    quartz_ios_audio_session_configure();
    [[NSNotificationCenter defaultCenter] postNotificationName:QuartzIosDidReturnToForegroundNotification
                                                        object:nil];
    NSLog(@"[QuartzLifecycle] App returning to foreground — GPU presentation resumed");
}

- (void)onDidBecomeActive:(NSNotification *)note {
    (void)note;
    quartz_ios_set_background_state(0);
    quartz_ios_audio_session_configure();
}

- (void)onAudioInterruption:(NSNotification *)note {
    NSDictionary *info = note.userInfo;
    NSUInteger type = [info[AVAudioSessionInterruptionTypeKey] unsignedIntegerValue];
    if (type == AVAudioSessionInterruptionTypeEnded) {
        quartz_ios_audio_session_configure();
        NSLog(@"[QuartzLifecycle] AVAudioSession interruption ended — reactivated");
    }
}

- (void)onAudioRouteChange:(NSNotification *)note {
    NSDictionary *info = note.userInfo;
    NSUInteger reason = [info[AVAudioSessionRouteChangeReasonKey] unsignedIntegerValue];
    if (reason == AVAudioSessionRouteChangeReasonNewDeviceAvailable ||
        reason == AVAudioSessionRouteChangeReasonOldDeviceUnavailable) {
        quartz_ios_audio_session_configure();
    }
}

@end

void quartz_ios_lifecycle_install(void) {
    [[QuartzLifecycleManager shared] install];
}
