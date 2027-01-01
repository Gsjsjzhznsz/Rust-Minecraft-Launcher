#import <Foundation/Foundation.h>

NS_ASSUME_NONNULL_BEGIN

/// Posted when the app enters background so GPU layers (MetalFX / FG / Sunrise)
/// immediately suspend command buffer submissions and avoid iOS background SIGKILL.
FOUNDATION_EXTERN NSNotificationName const QuartzIosDidEnterBackgroundNotification;

/// Posted when the app returns to foreground so GPU layers reset frame history
/// and resume rendering cleanly.
FOUNDATION_EXTERN NSNotificationName const QuartzIosDidReturnToForegroundNotification;

/// Idempotently installs AVAudioSession + UIApplication lifecycle observers.
FOUNDATION_EXTERN void quartz_ios_lifecycle_install(void);

/// Re-applies the AVAudioSession playback category (safe to call from any thread).
FOUNDATION_EXTERN void quartz_ios_audio_session_configure(void);

/// Lock-free check (safe on render/Metal threads): returns 1 while app is in background.
FOUNDATION_EXTERN int quartz_ios_is_in_background(void);

/// Blocks non-main render threads until the app returns to foreground so
/// Metal/MoltenVK never submits forbidden background GPU command buffers.
/// Always returns immediately on the main thread.
FOUNDATION_EXTERN void quartz_ios_wait_for_foreground(void);

NS_ASSUME_NONNULL_END
