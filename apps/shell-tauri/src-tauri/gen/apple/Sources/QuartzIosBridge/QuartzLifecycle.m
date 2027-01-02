#import "QuartzLifecycle.h"
#import <AVFoundation/AVFoundation.h>
#import <UIKit/UIKit.h>
#include <stdatomic.h>
#include <stdint.h>
#include <string.h>
#include <pthread.h>
#include <sys/time.h>

NSNotificationName const QuartzIosDidEnterBackgroundNotification = @"QuartzIosDidEnterBackgroundNotification";
NSNotificationName const QuartzIosDidReturnToForegroundNotification = @"QuartzIosDidReturnToForegroundNotification";

static atomic_int gQuartzIosInBackground = 0;
static atomic_int gQuartzLifecycleAbortWait = 0;
static pthread_mutex_t gQuartzBgMutex = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t gQuartzBgCond = PTHREAD_COND_INITIALIZER;

static void quartz_ios_set_background_state(int inBg) {
    pthread_mutex_lock(&gQuartzBgMutex);
    atomic_store_explicit(&gQuartzIosInBackground, inBg, memory_order_release);
    if (!inBg) {
        atomic_store_explicit(&gQuartzLifecycleAbortWait, 0, memory_order_release);
        pthread_cond_broadcast(&gQuartzBgCond);
    }
    pthread_mutex_unlock(&gQuartzBgMutex);
}

void quartz_ios_lifecycle_wake_waiters(void) {
    pthread_mutex_lock(&gQuartzBgMutex);
    atomic_store_explicit(&gQuartzLifecycleAbortWait, 1, memory_order_release);
    pthread_cond_broadcast(&gQuartzBgCond);
    pthread_mutex_unlock(&gQuartzBgMutex);
}

int quartz_ios_is_in_background(void) {
    return atomic_load_explicit(&gQuartzIosInBackground, memory_order_acquire);
}

void quartz_ios_wait_for_foreground(void) {
    if (atomic_load_explicit(&gQuartzIosInBackground, memory_order_acquire) == 0) return;
    if (atomic_load_explicit(&gQuartzLifecycleAbortWait, memory_order_acquire) != 0) return;
    if ([NSThread isMainThread]) return;
    pthread_mutex_lock(&gQuartzBgMutex);
    while (atomic_load_explicit(&gQuartzIosInBackground, memory_order_acquire) != 0 &&
           atomic_load_explicit(&gQuartzLifecycleAbortWait, memory_order_acquire) == 0) {
        // Bounded 250ms wait slices prevent permanent deadlock if stop_game or
        // process teardown interrupts the render thread while backgrounded.
        struct timeval tv;
        gettimeofday(&tv, NULL);
        struct timespec ts;
        ts.tv_sec = tv.tv_sec;
        ts.tv_nsec = (long)tv.tv_usec * 1000L + 250000000L;
        if (ts.tv_nsec >= 1000000000L) {
            ts.tv_sec += 1;
            ts.tv_nsec -= 1000000000L;
        }
        pthread_cond_timedwait(&gQuartzBgCond, &gQuartzBgMutex, &ts);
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

/// Generates a 200ms 44100Hz 16-bit mono silent PCM WAV buffer purely in memory
/// (44-byte RIFF/WAVE header + 17,640 bytes of zeroed PCM samples, no external asset).
/// Ported from Prisma 2 SilentAudioPlayer.m.
static NSData *quartz_ios_build_silent_wav_data(void) {
    const uint32_t sampleRate = 44100;
    const uint16_t numChannels = 1;
    const uint16_t bitsPerSample = 16;
    const uint32_t numSamples = sampleRate / 5; // 200ms = 8,820 samples
    const uint32_t dataSize = numSamples * numChannels * (bitsPerSample / 8); // 17,640 bytes
    const uint32_t riffChunkSize = 36 + dataSize;
    const uint32_t fmtChunkSize = 16;
    const uint16_t audioFormat = 1; // PCM
    const uint32_t byteRate = sampleRate * numChannels * (bitsPerSample / 8);
    const uint16_t blockAlign = numChannels * (bitsPerSample / 8);

    NSMutableData *wav = [NSMutableData dataWithLength:(44 + dataSize)];
    uint8_t *buf = (uint8_t *)wav.mutableBytes;

    memcpy(buf + 0, "RIFF", 4);
    uint32_t leRiffSize = CFSwapInt32HostToLittle(riffChunkSize);
    memcpy(buf + 4, &leRiffSize, 4);
    memcpy(buf + 8, "WAVE", 4);

    memcpy(buf + 12, "fmt ", 4);
    uint32_t leFmtSize = CFSwapInt32HostToLittle(fmtChunkSize);
    memcpy(buf + 16, &leFmtSize, 4);
    uint16_t leAudioFormat = CFSwapInt16HostToLittle(audioFormat);
    memcpy(buf + 20, &leAudioFormat, 2);
    uint16_t leChannels = CFSwapInt16HostToLittle(numChannels);
    memcpy(buf + 22, &leChannels, 2);
    uint32_t leSampleRate = CFSwapInt32HostToLittle(sampleRate);
    memcpy(buf + 24, &leSampleRate, 4);
    uint32_t leByteRate = CFSwapInt32HostToLittle(byteRate);
    memcpy(buf + 28, &leByteRate, 4);
    uint16_t leBlockAlign = CFSwapInt16HostToLittle(blockAlign);
    memcpy(buf + 32, &leBlockAlign, 2);
    uint16_t leBitsPerSample = CFSwapInt16HostToLittle(bitsPerSample);
    memcpy(buf + 34, &leBitsPerSample, 2);

    memcpy(buf + 36, "data", 4);
    uint32_t leDataSize = CFSwapInt32HostToLittle(dataSize);
    memcpy(buf + 40, &leDataSize, 4);
    // Remaining `dataSize` bytes are already zeroed by +[NSMutableData dataWithLength:].

    return wav;
}

@interface QuartzLifecycleManager : NSObject
+ (instancetype)shared;
- (void)install;
- (void)startMultiplayerKeepAlive;
- (void)stopMultiplayerKeepAlive;
@end

@implementation QuartzLifecycleManager {
    BOOL _installed;
    BOOL _mpKeepAliveActive;
    AVAudioPlayer *_mpKeepAlivePlayer;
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

- (void)startMultiplayerKeepAlive {
    @autoreleasepool {
        @synchronized(self) {
            _mpKeepAliveActive = YES;
            quartz_ios_audio_session_configure();

            if (!_mpKeepAlivePlayer) {
                NSData *wavData = quartz_ios_build_silent_wav_data();
                NSError *err = nil;
                AVAudioPlayer *player = [[AVAudioPlayer alloc] initWithData:wavData
                                                               fileTypeHint:AVFileTypeWAVE
                                                                      error:&err];
                if (!player || err) {
                    NSLog(@"[QuartzLifecycle] Failed to create silent keep-alive player: %@", err);
                    return;
                }
                player.numberOfLoops = -1;
                // Keep volume at 0.01f rather than 0.0f so iOS does not optimize away
                // the background audio session while switching apps to share invite codes.
                player.volume = 0.01f;
                [player prepareToPlay];
                _mpKeepAlivePlayer = player;
            }

            if (![_mpKeepAlivePlayer isPlaying]) {
                BOOL started = [_mpKeepAlivePlayer play];
                NSLog(@"[QuartzLifecycle] Multiplayer silent audio keep-alive started=%d", started ? 1 : 0);
            }
        }
    }
}

- (void)stopMultiplayerKeepAlive {
    @autoreleasepool {
        @synchronized(self) {
            _mpKeepAliveActive = NO;
            if (_mpKeepAlivePlayer) {
                if ([_mpKeepAlivePlayer isPlaying]) {
                    [_mpKeepAlivePlayer stop];
                }
                _mpKeepAlivePlayer = nil;
                NSLog(@"[QuartzLifecycle] Multiplayer silent audio keep-alive stopped");
            }
        }
    }
}

- (void)resumeKeepAliveIfNeeded {
    @synchronized(self) {
        if (!_mpKeepAliveActive) return;
        if (_mpKeepAlivePlayer && ![_mpKeepAlivePlayer isPlaying]) {
            [_mpKeepAlivePlayer play];
            NSLog(@"[QuartzLifecycle] Multiplayer silent audio keep-alive resumed");
        }
    }
}

- (void)onDidFinishLaunching:(NSNotification *)note {
    (void)note;
    quartz_ios_set_background_state(0);
    quartz_ios_audio_session_configure();
}

- (void)onWillResignActive:(NSNotification *)note {
    (void)note;
    // Do NOT freeze render threads on WillResignActive: transient system sheets
    // (Control Center, Face ID, Local Network permission alerts) fire WillResignActive
    // without entering background. GPU submission suspension is enforced on
    // DidEnterBackground so foreground overlays cannot stall or deadlock rendering.
}

- (void)onDidEnterBackground:(NSNotification *)note {
    (void)note;
    quartz_ios_set_background_state(1);
    [[NSNotificationCenter defaultCenter] postNotificationName:QuartzIosDidEnterBackgroundNotification
                                                        object:nil];
    NSLog(@"[QuartzLifecycle] App entered background — GPU presentation suspended (mpKeepAlive=%d)",
          _mpKeepAliveActive ? 1 : 0);
}

- (void)onWillEnterForeground:(NSNotification *)note {
    (void)note;
    quartz_ios_set_background_state(0);
    quartz_ios_audio_session_configure();
    [self resumeKeepAliveIfNeeded];
    [[NSNotificationCenter defaultCenter] postNotificationName:QuartzIosDidReturnToForegroundNotification
                                                        object:nil];
    NSLog(@"[QuartzLifecycle] App returning to foreground — GPU presentation resumed");
}

- (void)onDidBecomeActive:(NSNotification *)note {
    (void)note;
    quartz_ios_set_background_state(0);
    quartz_ios_audio_session_configure();
    [self resumeKeepAliveIfNeeded];
}

- (void)onAudioInterruption:(NSNotification *)note {
    NSDictionary *info = note.userInfo;
    NSUInteger type = [info[AVAudioSessionInterruptionTypeKey] unsignedIntegerValue];
    if (type == AVAudioSessionInterruptionTypeEnded) {
        quartz_ios_audio_session_configure();
        [self resumeKeepAliveIfNeeded];
        NSLog(@"[QuartzLifecycle] AVAudioSession interruption ended — reactivated");
    }
}

- (void)onAudioRouteChange:(NSNotification *)note {
    NSDictionary *info = note.userInfo;
    NSUInteger reason = [info[AVAudioSessionRouteChangeReasonKey] unsignedIntegerValue];
    if (reason == AVAudioSessionRouteChangeReasonNewDeviceAvailable ||
        reason == AVAudioSessionRouteChangeReasonOldDeviceUnavailable) {
        quartz_ios_audio_session_configure();
        [self resumeKeepAliveIfNeeded];
    }
}

@end

void quartz_ios_lifecycle_install(void) {
    [[QuartzLifecycleManager shared] install];
}

void quartz_ios_mp_keepalive_start(void) {
    [[QuartzLifecycleManager shared] startMultiplayerKeepAlive];
}

void quartz_ios_mp_keepalive_stop(void) {
    [[QuartzLifecycleManager shared] stopMultiplayerKeepAlive];
}
