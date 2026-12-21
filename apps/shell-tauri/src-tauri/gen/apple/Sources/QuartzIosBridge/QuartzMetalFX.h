#import <Foundation/Foundation.h>
#import <QuartzCore/QuartzCore.h>
#import <Metal/Metal.h>

NS_ASSUME_NONNULL_BEGIN

/// Quartz 全渲染器 MetalFX 超分与实验性帧生成呈现代理层。
///
/// 架构：
/// - 继承自 CAMetalLayer，与 GL4ES / ANGLE / Zink / MoltenVK / VulkanMod / Sunrise wgpu 100% 兼容；
/// - 未启用时 nextDrawable 直接透传 [super nextDrawable]，零性能开销；
/// - 启用超分时向渲染器暴露缩放后的 drawableSize（如 0.67x），并下发离屏代理 Drawable；
/// - 拦截 MTLCommandBuffer.presentDrawable: 系列方法，自动执行：
///   - Tier 1: MTLFXSpatialScaler（iOS 16+）空间超分（或 Metal 双线性/RCAS 回退）；
///   - Tier 2: iOS 26+ MTLFXFrameInterpolator（运行时探测）或内嵌 Metal 光流双向 Warp 插帧，
///     单 CommandBuffer 仅持有一个 CAMetalDrawable，真实帧在独立队列异步补呈，彻底杜绝死锁。
@interface QuartzMetalFXLayer : CAMetalLayer

/// 真实屏幕物理像素尺寸（始终由宿主窗口更新，渲染器读取的 drawableSize 为缩放后尺寸）。
@property (nonatomic, assign) CGSize quartzNativeDrawableSize;

/// 是否启用超分（默认 NO）。
@property (nonatomic, assign) BOOL quartzUpscaleEnabled;

/// 内部渲染缩放比例（0.50..1.00，默认 1.0）。
@property (nonatomic, assign) CGFloat quartzRenderScale;

/// RCAS 锐化强度（0.0..1.0，默认 0.5）。
@property (nonatomic, assign) float quartzSharpness;

/// 实验性 2x 帧生成开关（默认 NO）。
@property (nonatomic, assign) BOOL quartzFrameGenEnabled;

/// 帧生成最低原生 FPS 熔断阈值（默认 35）。
@property (nonatomic, assign) NSUInteger quartzFrameGenMinFps;

/// 宿主窗口显式更新真实屏幕物理像素尺寸（支持横竖屏旋转，不受缩放回写启发式拦截）。
- (void)quartzSetNativeDrawableSize:(CGSize)nativeSize;

/// 从当前进程环境变量（QUARTZ_UPSCALE_* / QUARTZ_FRAME_GEN*）同步配置。
- (void)quartzReloadUpscaleConfigFromEnv;

/// 场景切换或前后台恢复时重置帧生成历史缓存。
- (void)quartzResetUpscaleHistory;

@end

/// 安装 MTLCommandBuffer.presentDrawable: 拦截钩子（幂等，仅执行一次）。
FOUNDATION_EXTERN void quartz_metalfx_install_hooks(void);

/// C ABI：供 Rust 侧在启动 Java MC / Sunrise 前写入超分与帧生成环境变量。
FOUNDATION_EXTERN void quartz_ios_configure_upscale(
    const char * _Nullable backend,
    float render_scale,
    float sharpness,
    int frame_gen,
    int frame_gen_min_fps
);

NS_ASSUME_NONNULL_END
