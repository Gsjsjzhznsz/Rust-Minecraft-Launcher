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
/// - 同时拦截 MTLCommandBuffer.presentDrawable:（含 unretainedReferences 子类）与
///   CAMetalDrawable.present 直呈路径，自动执行：
///   - Tier 1: MTLFXSpatialScaler（iOS 16+）空间超分（或 Metal 双线性/RCAS 回退）；
///   - Tier 2: 两阶段由粗到精光流 + 3x3 空间滤波 + 静态 UI 保护双向 Warp 插帧，
///     单 CommandBuffer 仅持有一个 CAMetalDrawable，真实帧在独立队列经 MTLEvent 异步补呈；
///   - 可选实时 FX 监测叠加层（QUARTZ_UPSCALE_OVERLAY=1），显示超分倍率、原生/输出 FPS 与 FG 门控状态。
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

/// 帧生成最低原生 FPS 熔断阈值（默认 30）。
@property (nonatomic, assign) NSUInteger quartzFrameGenMinFps;

/// 是否显示 FX 实时监测叠加层（默认 NO）。
@property (nonatomic, assign) BOOL quartzOverlayEnabled;

/// 高级微调参数（由 QUARTZ_METALFX_* / QUARTZ_FSR_* / QUARTZ_FG_* 环境变量同步）。
@property (nonatomic, assign) NSInteger quartzColorProcessingMode; // 0=perceptual, 1=linear, 2=hdr
@property (nonatomic, assign) BOOL quartzRcasDenoise;
@property (nonatomic, assign) float quartzFgAntiJelly;
@property (nonatomic, assign) float quartzFgFlowSmoothness;
@property (nonatomic, assign) float quartzFgDisoccThreshold;
@property (nonatomic, assign) float quartzFgHudProtection;
@property (nonatomic, assign) float quartzFgMaxMotionPx;

/// 宿主窗口显式更新真实屏幕物理像素尺寸（支持横竖屏旋转，不受缩放回写启发式拦截）。
- (void)quartzSetNativeDrawableSize:(CGSize)nativeSize;

/// 从当前进程环境变量（QUARTZ_UPSCALE_* / QUARTZ_FRAME_GEN*）同步配置。
- (void)quartzReloadUpscaleConfigFromEnv;

/// 场景切换或前后台恢复时重置帧生成历史缓存。
- (void)quartzResetUpscaleHistory;

@end

/// 安装 MTLCommandBuffer.presentDrawable: 拦截钩子（幂等，覆盖标准与 unretainedReferences 子类）。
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
