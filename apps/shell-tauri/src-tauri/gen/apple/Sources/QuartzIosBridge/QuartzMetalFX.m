#import "QuartzMetalFX.h"
#import <objc/runtime.h>
#import <objc/message.h>
#import <QuartzCore/QuartzCore.h>
#import <UIKit/UIKit.h>
#import <stdatomic.h>
#import <stdio.h>
#import <stdlib.h>
#import <string.h>

#if __has_include(<MetalFX/MetalFX.h>)
#import <MetalFX/MetalFX.h>
#define QUARTZ_HAS_METALFX_HEADER 1
#else
#define QUARTZ_HAS_METALFX_HEADER 0
#endif

static void quartz_mfx_log(NSString *msg) {
    NSLog(@"%@", msg);
    fprintf(stderr, "%s\n", msg.UTF8String);
    fflush(stderr);
}

// ---------------------------------------------------------------------------
// 内嵌 Metal Compute 着色器：
// 1. quartz_spatial_rcas: 双线性 + RCAS 鲁棒对比度自适应锐化（兜底或非放大场景）
// 2. quartz_of_sad_flow: 块匹配亮度 SAD 光流估算（输出 RG16Float 像素位移）
// 3. quartz_fg_warp_blend: 双向光流 Warp + 遮挡检测回退插帧（通用 2x 帧生成）
// ---------------------------------------------------------------------------
static NSString * const kQuartzMetalFXShaderSource =
    @"#include <metal_stdlib>\n"
    "using namespace metal;\n"
    "\n"
    "struct QuartzScaleParams {\n"
    "    float2 inputSize;\n"
    "    float2 outputSize;\n"
    "    float sharpness;\n"
    "    float alpha;\n"
    "    float disoccThreshold;\n"
    "    int searchRadius;\n"
    "};\n"
    "\n"
    "static inline float qz_luma(float3 c) {\n"
    "    return dot(c, float3(0.299f, 0.587f, 0.114f));\n"
    "}\n"
    "\n"
    "// 1. 备用高质量双线性 + RCAS 锐化放大（低于 iOS 16 或 MetalFX 不可用时兜底）\n"
    "kernel void quartz_spatial_rcas(\n"
    "    texture2d<float, access::sample> srcTex [[texture(0)]],\n"
    "    texture2d<float, access::write>  dstTex [[texture(1)]],\n"
    "    constant QuartzScaleParams &p [[buffer(0)]],\n"
    "    uint2 gid [[thread_position_in_grid]])\n"
    "{\n"
    "    if (gid.x >= uint(p.outputSize.x) || gid.y >= uint(p.outputSize.y)) return;\n"
    "    constexpr sampler s(coord::normalized, address::clamp_to_edge, filter::linear);\n"
    "    float2 invOut = 1.0f / p.outputSize;\n"
    "    float2 uv = (float2(gid) + 0.5f) * invOut;\n"
    "    float2 stepUv = 1.0f / p.inputSize;\n"
    "\n"
    "    float3 e = srcTex.sample(s, uv).rgb;\n"
    "    float3 b = srcTex.sample(s, uv + float2(0.0f, -stepUv.y)).rgb;\n"
    "    float3 d = srcTex.sample(s, uv + float2(-stepUv.x, 0.0f)).rgb;\n"
    "    float3 f = srcTex.sample(s, uv + float2(stepUv.x, 0.0f)).rgb;\n"
    "    float3 h = srcTex.sample(s, uv + float2(0.0f, stepUv.y)).rgb;\n"
    "\n"
    "    float3 mn4 = min(min(b, d), min(f, h));\n"
    "    float3 mx4 = max(max(b, d), max(f, h));\n"
    "    float3 hitMin = mn4 / max(4.0f * mx4, float3(1e-4f));\n"
    "    float3 hitMax = (1.0f - mx4) / max(4.0f * mn4 - 4.0f, float3(-1e-4f));\n"
    "    float3 lobeRGB = max(-hitMin, hitMax);\n"
    "    float lobe = max(-0.1875f, min(max(lobeRGB.r, max(lobeRGB.g, lobeRGB.b)), 0.0f)) * clamp(p.sharpness, 0.0f, 1.0f);\n"
    "    float3 outRgb = clamp((lobe * (b + d + f + h) + e) / (4.0f * lobe + 1.0f), 0.0f, 1.0f);\n"
    "    dstTex.write(float4(outRgb, 1.0f), gid);\n"
    "}\n"
    "\n"
    "// 2. 块匹配亮度 SAD 光流（估算 prev - curr 像素位移，写入 RG16Float）\n"
    "kernel void quartz_of_sad_flow(\n"
    "    texture2d<float, access::read>  prevTex [[texture(0)]],\n"
    "    texture2d<float, access::read>  currTex [[texture(1)]],\n"
    "    texture2d<float, access::write> flowTex [[texture(2)]],\n"
    "    constant QuartzScaleParams &p [[buffer(0)]],\n"
    "    uint2 gid [[thread_position_in_grid]])\n"
    "{\n"
    "    uint w = flowTex.get_width();\n"
    "    uint h = flowTex.get_height();\n"
    "    if (gid.x >= w || gid.y >= h) return;\n"
    "\n"
    "    int2 maxC = int2(int(currTex.get_width()) - 1, int(currTex.get_height()) - 1);\n"
    "    int2 center = int2(int(gid.x * 4), int(gid.y * 4));\n"
    "    int radius = clamp(p.searchRadius, 2, 4);\n"
    "\n"
    "    float2 bestMv = float2(0.0f);\n"
    "    float bestSad = 1e9f;\n"
    "\n"
    "    for (int dy = -radius; dy <= radius; dy += 2) {\n"
    "        for (int dx = -radius; dx <= radius; dx += 2) {\n"
    "            float sad = 0.0f;\n"
    "            for (int by = -1; by <= 1; ++by) {\n"
    "                for (int bx = -1; bx <= 1; ++bx) {\n"
    "                    int2 pc = clamp(center + int2(bx * 3, by * 3), int2(0), maxC);\n"
    "                    int2 pp = clamp(pc + int2(dx * 2, dy * 2), int2(0), maxC);\n"
    "                    float lc = qz_luma(currTex.read(uint2(pc)).rgb);\n"
    "                    float lp = qz_luma(prevTex.read(uint2(pp)).rgb);\n"
    "                    sad += fabs(lc - lp);\n"
    "                }\n"
    "            }\n"
    "            sad += 0.004f * float(dx * dx + dy * dy);\n"
    "            if (sad < bestSad) {\n"
    "                bestSad = sad;\n"
    "                bestMv = float2(float(dx * 2), float(dy * 2));\n"
    "            }\n"
    "        }\n"
    "    }\n"
    "    flowTex.write(float4(bestMv, 0.0f, 0.0f), gid);\n"
    "}\n"
    "\n"
    "// 3. 双向光流 Warp + 遮挡检测回退插帧\n"
    "kernel void quartz_fg_warp_blend(\n"
    "    texture2d<float, access::sample> prevTex [[texture(0)]],\n"
    "    texture2d<float, access::sample> currTex [[texture(1)]],\n"
    "    texture2d<float, access::sample> flowTex [[texture(2)]],\n"
    "    texture2d<float, access::write>  dstTex  [[texture(3)]],\n"
    "    constant QuartzScaleParams &p [[buffer(0)]],\n"
    "    uint2 gid [[thread_position_in_grid]])\n"
    "{\n"
    "    uint w = dstTex.get_width();\n"
    "    uint h = dstTex.get_height();\n"
    "    if (gid.x >= w || gid.y >= h) return;\n"
    "\n"
    "    constexpr sampler s(coord::normalized, address::clamp_to_edge, filter::linear);\n"
    "    float2 invDim = 1.0f / float2(float(w), float(h));\n"
    "    float2 uv = (float2(gid) + 0.5f) * invDim;\n"
    "\n"
    "    float2 mvPx = flowTex.sample(s, uv).xy;\n"
    "    float2 mvUv = mvPx * invDim;\n"
    "    float a = clamp(p.alpha, 0.0f, 1.0f);\n"
    "\n"
    "    float2 uvPrev = clamp(uv + mvUv * (1.0f - a), float2(0.0f), float2(1.0f));\n"
    "    float2 uvCurr = clamp(uv - mvUv * a, float2(0.0f), float2(1.0f));\n"
    "\n"
    "    float3 cPrev = prevTex.sample(s, uvPrev).rgb;\n"
    "    float3 cCurr = currTex.sample(s, uvCurr).rgb;\n"
    "    float3 cOrig = currTex.sample(s, uv).rgb;\n"
    "\n"
    "    float diff = length(cPrev - cCurr);\n"
    "    float thresh = max(p.disoccThreshold, 0.14f);\n"
    "    float disocc = smoothstep(thresh * 0.45f, thresh, diff);\n"
    "    float3 blended = mix(cPrev, cCurr, a);\n"
    "    float3 outRgb = mix(blended, cOrig, disocc * 0.92f);\n"
    "    dstTex.write(float4(clamp(outRgb, 0.0f, 1.0f), 1.0f), gid);\n"
    "}\n";

typedef struct {
    float inputSize[2];
    float outputSize[2];
    float sharpness;
    float alpha;
    float disoccThreshold;
    int32_t searchRadius;
} QuartzScaleParams;

// ---------------------------------------------------------------------------
// 代理 Drawable：实现 CAMetalDrawable 协议，承载离屏低分 MTLTexture
// ---------------------------------------------------------------------------
@interface QuartzMetalFXProxyDrawable : NSObject <CAMetalDrawable>
@property (nonatomic, strong) id<MTLTexture> texture;
@property (nonatomic, weak) QuartzMetalFXLayer *ownerLayer;
@property (nonatomic, assign) NSUInteger drawableID;
@property (nonatomic, assign) CFTimeInterval presentedTime;
@end

@implementation QuartzMetalFXProxyDrawable

- (CAMetalLayer *)layer {
    return self.ownerLayer;
}

- (void)present {
    // 非命令缓冲区直呈极少触发，直接忽略避免崩溃
}

- (void)presentAtTime:(CFTimeInterval)presentationTime {
    (void)presentationTime;
}

- (void)presentAfterMinimumDuration:(CFTimeInterval)duration {
    (void)duration;
}

- (void)addPresentedHandler:(MTLDrawablePresentedHandler)block {
    if (block) {
        block(self);
    }
}

@end

// ---------------------------------------------------------------------------
// QuartzMetalFXLayer 实现
// ---------------------------------------------------------------------------
@interface QuartzMetalFXLayer () {
    NSMutableArray<id<MTLTexture>> *_offscreenPool;
    NSUInteger _poolCursor;
    NSUInteger _nextDrawableId;
    CGSize _offscreenSize;
    MTLPixelFormat _offscreenFormat;

    id<MTLComputePipelineState> _rcasPipe;
    id<MTLComputePipelineState> _flowPipe;
    id<MTLComputePipelineState> _warpPipe;
    BOOL _pipelinesBuilt;

#if QUARTZ_HAS_METALFX_HEADER
    id _spatialScaler; // id<MTLFXSpatialScaler> (iOS 16+)
#endif
    CGSize _scalerInSize;
    CGSize _scalerOutSize;
    MTLPixelFormat _scalerInFormat;
    MTLPixelFormat _scalerOutFormat;

    // 帧生成 3 槽位原生分辨率环形缓存（零额外拷贝 + 异步补呈安全）
    NSMutableArray<id<MTLTexture>> *_nativeRing;
    NSUInteger _nativeRingCursor;
    NSInteger _prevRingIdx;
    id<MTLTexture> _flowTexture;
    id<MTLCommandQueue> _fgCmdQueue;
    id<MTLEvent> _fgEvent;
    uint64_t _fgEventVal;
    NSInteger _displayMaxHz;
    dispatch_queue_t _fgPresentQueue;
    _Atomic uint64_t _fgGeneration;

    BOOL _nativeFrameInterpolatorChecked;
    BOOL _hasHistory;
    CFTimeInterval _lastPresentTs;
    double _emaDtSecs;
    NSUInteger _goodFrames;
    BOOL _firstFrameLogged;
    CGFloat _quartzNativeContentsScale;
}
- (void)quartzEncodePresentForProxy:(QuartzMetalFXProxyDrawable *)proxy
                    onCommandBuffer:(id<MTLCommandBuffer>)cmdBuf
                       origSelector:(SEL)origSel
                            timeArg:(CFTimeInterval)timeArg;
@end

// 保存原始 presentDrawable:* IMP
static void (*gOrigPresentDrawable)(id, SEL, id<MTLDrawable>) = NULL;
static void (*gOrigPresentDrawableAtTime)(id, SEL, id<MTLDrawable>, CFTimeInterval) = NULL;
static void (*gOrigPresentDrawableAfterMin)(id, SEL, id<MTLDrawable>, CFTimeInterval) = NULL;

static void quartz_swizzled_presentDrawable(id self, SEL _cmd, id<MTLDrawable> drawable) {
    if ([drawable isKindOfClass:[QuartzMetalFXProxyDrawable class]]) {
        QuartzMetalFXProxyDrawable *proxy = (QuartzMetalFXProxyDrawable *)drawable;
        QuartzMetalFXLayer *layer = proxy.ownerLayer;
        if (layer) {
            [layer quartzEncodePresentForProxy:proxy
                               onCommandBuffer:(id<MTLCommandBuffer>)self
                                  origSelector:_cmd
                                       timeArg:0.0];
            return;
        }
    }
    if (gOrigPresentDrawable) {
        gOrigPresentDrawable(self, _cmd, drawable);
    }
}

static void quartz_swizzled_presentDrawableAtTime(id self, SEL _cmd, id<MTLDrawable> drawable, CFTimeInterval t) {
    if ([drawable isKindOfClass:[QuartzMetalFXProxyDrawable class]]) {
        QuartzMetalFXProxyDrawable *proxy = (QuartzMetalFXProxyDrawable *)drawable;
        QuartzMetalFXLayer *layer = proxy.ownerLayer;
        if (layer) {
            [layer quartzEncodePresentForProxy:proxy
                               onCommandBuffer:(id<MTLCommandBuffer>)self
                                  origSelector:_cmd
                                       timeArg:t];
            return;
        }
    }
    if (gOrigPresentDrawableAtTime) {
        gOrigPresentDrawableAtTime(self, _cmd, drawable, t);
    }
}

static void quartz_swizzled_presentDrawableAfterMin(id self, SEL _cmd, id<MTLDrawable> drawable, CFTimeInterval d) {
    if ([drawable isKindOfClass:[QuartzMetalFXProxyDrawable class]]) {
        QuartzMetalFXProxyDrawable *proxy = (QuartzMetalFXProxyDrawable *)drawable;
        QuartzMetalFXLayer *layer = proxy.ownerLayer;
        if (layer) {
            [layer quartzEncodePresentForProxy:proxy
                               onCommandBuffer:(id<MTLCommandBuffer>)self
                                  origSelector:_cmd
                                       timeArg:d];
            return;
        }
    }
    if (gOrigPresentDrawableAfterMin) {
        gOrigPresentDrawableAfterMin(self, _cmd, drawable, d);
    }
}

void quartz_metalfx_install_hooks(void) {
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        id<MTLDevice> dev = MTLCreateSystemDefaultDevice();
        if (!dev) return;
        id<MTLCommandQueue> q = [dev newCommandQueue];
        id<MTLCommandBuffer> cb = [q commandBuffer];
        if (!cb) return;

        Class cls = object_getClass(cb);
        Method m1 = class_getInstanceMethod(cls, @selector(presentDrawable:));
        if (m1) {
            gOrigPresentDrawable = (void (*)(id, SEL, id<MTLDrawable>))method_setImplementation(m1, (IMP)quartz_swizzled_presentDrawable);
        }
        Method m2 = class_getInstanceMethod(cls, @selector(presentDrawable:atTime:));
        if (m2) {
            gOrigPresentDrawableAtTime = (void (*)(id, SEL, id<MTLDrawable>, CFTimeInterval))method_setImplementation(m2, (IMP)quartz_swizzled_presentDrawableAtTime);
        }
        Method m3 = class_getInstanceMethod(cls, @selector(presentDrawable:afterMinimumDuration:));
        if (m3) {
            gOrigPresentDrawableAfterMin = (void (*)(id, SEL, id<MTLDrawable>, CFTimeInterval))method_setImplementation(m3, (IMP)quartz_swizzled_presentDrawableAfterMin);
        }
        quartz_mfx_log([NSString stringWithFormat:@"[QuartzMetalFX] MTLCommandBuffer present hooks installed on %@", NSStringFromClass(cls)]);
    });
}

void quartz_ios_configure_upscale(
    const char * _Nullable backend,
    float render_scale,
    float sharpness,
    int frame_gen,
    int frame_gen_min_fps
) {
    if (backend && backend[0] != '\0') {
        setenv("QUARTZ_UPSCALE_BACKEND", backend, 1);
    } else {
        setenv("QUARTZ_UPSCALE_BACKEND", "off", 1);
    }
    char buf[32];
    snprintf(buf, sizeof(buf), "%.3f", render_scale);
    setenv("QUARTZ_UPSCALE_SCALE", buf, 1);
    snprintf(buf, sizeof(buf), "%.3f", sharpness);
    setenv("QUARTZ_UPSCALE_SHARPNESS", buf, 1);
    setenv("QUARTZ_FRAME_GEN", frame_gen ? "1" : "0", 1);
    snprintf(buf, sizeof(buf), "%d", frame_gen_min_fps > 0 ? frame_gen_min_fps : 35);
    setenv("QUARTZ_FRAME_GEN_MIN_FPS", buf, 1);
}

@implementation QuartzMetalFXLayer

- (instancetype)init {
    self = [super init];
    if (self) {
        _quartzRenderScale = 1.0;
        _quartzNativeContentsScale = 1.0;
        _quartzSharpness = 0.5f;
        _quartzFrameGenMinFps = 35;
        _emaDtSecs = 1.0 / 60.0;
        _offscreenPool = [NSMutableArray arrayWithCapacity:3];
        _nativeRing = [NSMutableArray arrayWithCapacity:3];
        _prevRingIdx = -1;
        _displayMaxHz = [NSThread isMainThread] ? [UIScreen mainScreen].maximumFramesPerSecond : 60;
        if (_displayMaxHz < 60) _displayMaxHz = 60;
        _fgPresentQueue = dispatch_queue_create("com.quartz.metalfx.fgpresent", DISPATCH_QUEUE_SERIAL);
        atomic_init(&_fgGeneration, 0);
        [self quartzReloadUpscaleConfigFromEnv];
    }
    return self;
}

- (void)quartzReloadUpscaleConfigFromEnv {
    const char *backend = getenv("QUARTZ_UPSCALE_BACKEND");
    BOOL active = (backend != NULL && (strcmp(backend, "metalfx") == 0 || strcmp(backend, "auto") == 0));
    const char *scaleStr = getenv("QUARTZ_UPSCALE_SCALE");
    CGFloat scale = (scaleStr && scaleStr[0]) ? strtod(scaleStr, NULL) : 0.67;
    if (scale < 0.50) scale = 0.50;
    if (scale > 1.00) scale = 1.00;

    const char *sharpStr = getenv("QUARTZ_UPSCALE_SHARPNESS");
    float sharp = (sharpStr && sharpStr[0]) ? strtof(sharpStr, NULL) : 0.5f;
    if (sharp < 0.0f) sharp = 0.0f;
    if (sharp > 1.0f) sharp = 1.0f;

    const char *fgStr = getenv("QUARTZ_FRAME_GEN");
    BOOL fg = active && (fgStr != NULL && strcmp(fgStr, "1") == 0);

    const char *minFpsStr = getenv("QUARTZ_FRAME_GEN_MIN_FPS");
    NSUInteger minFps = (minFpsStr && minFpsStr[0]) ? (NSUInteger)strtoul(minFpsStr, NULL, 10) : 35;
    if (minFps < 20) minFps = 20;
    if (minFps > 120) minFps = 120;

    self.quartzUpscaleEnabled = active;
    self.quartzRenderScale = active ? scale : 1.0;
    self.quartzSharpness = sharp;
    self.quartzFrameGenEnabled = fg;
    self.quartzFrameGenMinFps = minFps;

    if ([self quartzNeedsProxy]) {
        // MTLFXSpatialScaler 与 Compute Shader 均要求目标 Drawable 可写，
        // 必须强制 framebufferOnly = NO（MoltenVK/wgpu 默认会将其重置为 YES）。
        [super setFramebufferOnly:NO];
        quartz_metalfx_install_hooks();
        quartz_mfx_log([NSString stringWithFormat:@"[QuartzMetalFX] active backend=%s scale=%.2f sharpness=%.2f frameGen=%d minFps=%lu",
                        backend ? backend : "off", (double)self.quartzRenderScale, (double)self.quartzSharpness,
                        (int)self.quartzFrameGenEnabled, (unsigned long)self.quartzFrameGenMinFps]);
    }
    [self quartzResetUpscaleHistory];
}

- (void)quartzResetUpscaleHistory {
    atomic_fetch_add(&_fgGeneration, 1);
    _hasHistory = NO;
    _prevRingIdx = -1;
    _goodFrames = 0;
    _lastPresentTs = 0.0;
    _firstFrameLogged = NO;
}

- (BOOL)quartzNeedsProxy {
    if (!self.quartzUpscaleEnabled) return NO;
    return (self.quartzRenderScale < 0.999) || self.quartzFrameGenEnabled;
}

- (void)setFramebufferOnly:(BOOL)framebufferOnly {
    // 当超分或帧生成启用时，禁止渲染器（如 MoltenVK / wgpu）把层改回 framebufferOnly=YES，
    // 否则 MTLFXSpatialScaler / Compute Shader 写入 realDrawable.texture 会触发 Metal 断言或黑屏。
    if ([self quartzNeedsProxy]) {
        [super setFramebufferOnly:NO];
        return;
    }
    [super setFramebufferOnly:framebufferOnly];
}

- (CGSize)quartzScaledSizeForNative:(CGSize)nativeSize {
    if (![self quartzNeedsProxy] || nativeSize.width < 64 || nativeSize.height < 64) {
        return nativeSize;
    }
    NSUInteger rw = (NSUInteger)llround(nativeSize.width * self.quartzRenderScale);
    NSUInteger rh = (NSUInteger)llround(nativeSize.height * self.quartzRenderScale);
    rw = MAX((rw & ~(NSUInteger)1), (NSUInteger)64);
    rh = MAX((rh & ~(NSUInteger)1), (NSUInteger)64);
    return CGSizeMake((CGFloat)rw, (CGFloat)rh);
}

- (void)quartzSetNativeDrawableSize:(CGSize)nativeSize {
    if (nativeSize.width >= 64 && nativeSize.height >= 64) {
        _quartzNativeDrawableSize = nativeSize;
        [super setDrawableSize:nativeSize];
        [self quartzResetUpscaleHistory];
    }
}

- (void)setDrawableSize:(CGSize)drawableSize {
    // 宿主应优先调用 quartzSetNativeDrawableSize:；若外部渲染器试图把缩放后的尺寸写回 drawableSize，
    // 保留已知的物理原生尺寸，避免真实显示层被缩小。
    if (drawableSize.width >= 64 && drawableSize.height >= 64) {
        if (![self quartzNeedsProxy]) {
            _quartzNativeDrawableSize = drawableSize;
        } else if (_quartzNativeDrawableSize.width < 64) {
            CGSize b = self.bounds.size;
            CGFloat ns = _quartzNativeContentsScale > 0.0 ? _quartzNativeContentsScale : 0.0;
            if (b.width >= 32.0 && b.height >= 32.0 && ns > 0.0) {
                CGSize expectedNative = CGSizeMake(round(b.width * ns), round(b.height * ns));
                if (drawableSize.width < expectedNative.width * 0.95 &&
                    drawableSize.height < expectedNative.height * 0.95) {
                    _quartzNativeDrawableSize = expectedNative;
                } else {
                    _quartzNativeDrawableSize = drawableSize;
                }
            } else {
                _quartzNativeDrawableSize = drawableSize;
            }
        } else {
            CGSize curScaled = [self quartzScaledSizeForNative:_quartzNativeDrawableSize];
            BOOL isScaledEcho = (fabs(drawableSize.width - curScaled.width) <= 4.0 &&
                                 fabs(drawableSize.height - curScaled.height) <= 4.0);
            if (!isScaledEcho) {
                _quartzNativeDrawableSize = drawableSize;
            }
        }
    }
    [super setDrawableSize:(_quartzNativeDrawableSize.width >= 64 ? _quartzNativeDrawableSize : drawableSize)];
}

- (CGSize)drawableSize {
    CGSize native = (_quartzNativeDrawableSize.width >= 64) ? _quartzNativeDrawableSize : [super drawableSize];
    return [self quartzScaledSizeForNative:native];
}

- (void)setContentsScale:(CGFloat)contentsScale {
    if (contentsScale > 0.0) {
        if (![self quartzNeedsProxy] || _quartzNativeContentsScale <= 0.0) {
            _quartzNativeContentsScale = contentsScale;
        } else {
            CGFloat curScaled = [self contentsScale];
            BOOL isScaledEcho = (fabs(contentsScale - curScaled) <= 0.02);
            if (!isScaledEcho) {
                _quartzNativeContentsScale = contentsScale;
            }
        }
        [super setContentsScale:_quartzNativeContentsScale];
    } else {
        [super setContentsScale:contentsScale];
    }
}

- (CGFloat)contentsScale {
    CGFloat nativeScale = (_quartzNativeContentsScale > 0.0) ? _quartzNativeContentsScale : [super contentsScale];
    if (![self quartzNeedsProxy]) {
        return nativeScale;
    }
    CGSize b = self.bounds.size;
    CGSize scaled = [self drawableSize];
    // ANGLE (Metal 后端) 通过 layer.bounds.size * layer.contentsScale 计算 EGL surface 高度以做 OpenGL Y 轴翻转。
    // 若仅缩小 drawableSize 而 contentsScale 仍返回 2.0，ANGLE 会按原生高度(1640)计算 originY = 1640 - 1098 = 542，
    // 导致代理离屏纹理(1580x1098)顶部出现 49.3% 纯黑条。此处返回与 drawableSize 精确对齐的缩放 contentsScale，
    // 同时底层 [super drawableSize] 仍维持物理原生分辨率供 MetalFX 输出。
    if (b.width >= 32.0 && scaled.width >= 64.0) {
        return scaled.width / b.width;
    }
    return nativeScale * self.quartzRenderScale;
}

- (void)quartzEnsurePipelines:(id<MTLDevice>)device {
    if (_pipelinesBuilt || !device) return;
    _pipelinesBuilt = YES;
    NSError *err = nil;
    id<MTLLibrary> lib = [device newLibraryWithSource:kQuartzMetalFXShaderSource options:nil error:&err];
    if (!lib) {
        quartz_mfx_log([NSString stringWithFormat:@"[QuartzMetalFX] compute shader compile failed: %@", err]);
        return;
    }
    id<MTLFunction> fRcas = [lib newFunctionWithName:@"quartz_spatial_rcas"];
    id<MTLFunction> fFlow = [lib newFunctionWithName:@"quartz_of_sad_flow"];
    id<MTLFunction> fWarp = [lib newFunctionWithName:@"quartz_fg_warp_blend"];
    if (fRcas) _rcasPipe = [device newComputePipelineStateWithFunction:fRcas error:nil];
    if (fFlow) _flowPipe = [device newComputePipelineStateWithFunction:fFlow error:nil];
    if (fWarp) _warpPipe = [device newComputePipelineStateWithFunction:fWarp error:nil];
}

- (void)quartzEnsureOffscreenPool:(id<MTLDevice>)device size:(CGSize)sz format:(MTLPixelFormat)fmt {
    if (_offscreenPool.count == 3 &&
        CGSizeEqualToSize(_offscreenSize, sz) &&
        _offscreenFormat == fmt) {
        return;
    }
    [_offscreenPool removeAllObjects];
    _offscreenSize = sz;
    _offscreenFormat = fmt;
    _poolCursor = 0;

    MTLTextureDescriptor *desc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:fmt
                                                                                    width:(NSUInteger)sz.width
                                                                                   height:(NSUInteger)sz.height
                                                                                mipmapped:NO];
    // MoltenVK/wgpu 会对 swapchain 纹理创建 sRGB/linear TextureView 或执行 Storage Write，
    // 必须包含 ShaderWrite | PixelFormatView，否则 MC 26.3+（Vulkan）会触发 Metal 验证异常/闪退。
    desc.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead | MTLTextureUsageShaderWrite | MTLTextureUsagePixelFormatView;
    desc.storageMode = MTLStorageModePrivate;
    for (int i = 0; i < 3; ++i) {
        id<MTLTexture> tex = [device newTextureWithDescriptor:desc];
        if (tex) [_offscreenPool addObject:tex];
    }
    [self quartzResetUpscaleHistory];
}

- (void)quartzEnsureSpatialScaler:(id<MTLDevice>)device
                           inSize:(CGSize)inSz
                          outSize:(CGSize)outSz
                         inFormat:(MTLPixelFormat)inFmt
                        outFormat:(MTLPixelFormat)outFmt {
#if QUARTZ_HAS_METALFX_HEADER
    if (@available(iOS 16.0, *)) {
        if (outSz.width < inSz.width || outSz.height < inSz.height) {
            _spatialScaler = nil;
            return;
        }
        if (_spatialScaler &&
            CGSizeEqualToSize(_scalerInSize, inSz) &&
            CGSizeEqualToSize(_scalerOutSize, outSz) &&
            _scalerInFormat == inFmt &&
            _scalerOutFormat == outFmt) {
            return;
        }
        _spatialScaler = nil;
        if (![MTLFXSpatialScalerDescriptor supportsDevice:device]) {
            return;
        }
        MTLFXSpatialScalerDescriptor *d = [[MTLFXSpatialScalerDescriptor alloc] init];
        d.inputWidth = (NSUInteger)inSz.width;
        d.inputHeight = (NSUInteger)inSz.height;
        d.outputWidth = (NSUInteger)outSz.width;
        d.outputHeight = (NSUInteger)outSz.height;
        d.colorTextureFormat = inFmt;
        d.outputTextureFormat = outFmt;
        d.colorProcessingMode = MTLFXSpatialScalerColorProcessingModePerceptual;
        _spatialScaler = [d newSpatialScalerWithDevice:device];
        _scalerInSize = inSz;
        _scalerOutSize = outSz;
        _scalerInFormat = inFmt;
        _scalerOutFormat = outFmt;
        if (_spatialScaler) {
            quartz_mfx_log([NSString stringWithFormat:@"[QuartzMetalFX] MTLFXSpatialScaler ready %lux%lu -> %lux%lu",
                            (unsigned long)d.inputWidth, (unsigned long)d.inputHeight,
                            (unsigned long)d.outputWidth, (unsigned long)d.outputHeight]);
        }
    }
#else
    (void)device; (void)inSz; (void)outSz; (void)inFmt; (void)outFmt;
#endif
}

- (void)quartzEnsureFrameGenTextures:(id<MTLDevice>)device outSize:(CGSize)outSz format:(MTLPixelFormat)fmt {
    NSUInteger w = (NSUInteger)outSz.width;
    NSUInteger h = (NSUInteger)outSz.height;
    if (_nativeRing.count == 3 &&
        _nativeRing[0].width == w &&
        _nativeRing[0].height == h &&
        _nativeRing[0].pixelFormat == fmt) {
        return;
    }
    [_nativeRing removeAllObjects];
    _nativeRingCursor = 0;

    MTLTextureDescriptor *cDesc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:fmt width:w height:h mipmapped:NO];
    cDesc.usage = MTLTextureUsageShaderRead | MTLTextureUsageShaderWrite | MTLTextureUsageRenderTarget;
    cDesc.storageMode = MTLStorageModePrivate;
    for (int i = 0; i < 3; ++i) {
        id<MTLTexture> t = [device newTextureWithDescriptor:cDesc];
        if (t) [_nativeRing addObject:t];
    }

    MTLTextureDescriptor *fDesc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRG16Float
                                                                                     width:MAX(w / 4, (NSUInteger)1)
                                                                                    height:MAX(h / 4, (NSUInteger)1)
                                                                                 mipmapped:NO];
    fDesc.usage = MTLTextureUsageShaderRead | MTLTextureUsageShaderWrite;
    fDesc.storageMode = MTLStorageModePrivate;
    _flowTexture = [device newTextureWithDescriptor:fDesc];

    if (!_fgCmdQueue) {
        _fgCmdQueue = [device newCommandQueue];
    }
    if (!_fgEvent) {
        _fgEvent = [device newEvent];
    }

    if (!_nativeFrameInterpolatorChecked) {
        _nativeFrameInterpolatorChecked = YES;
        Class descCls = NSClassFromString(@"MTLFXFrameInterpolatorDescriptor");
        if (descCls && [descCls respondsToSelector:@selector(supportsDevice:)]) {
            BOOL (*supFn)(id, SEL, id) = (BOOL (*)(id, SEL, id))objc_msgSend;
            if (supFn(descCls, @selector(supportsDevice:), device)) {
                quartz_mfx_log(@"[QuartzMetalFX] iOS 26+ native MTLFXFrameInterpolator supported by device");
            }
        }
    }
    [self quartzResetUpscaleHistory];
}

- (nullable id<CAMetalDrawable>)nextDrawable {
    if (![self quartzNeedsProxy]) {
        return [super nextDrawable];
    }
    id<MTLDevice> device = self.device ?: MTLCreateSystemDefaultDevice();
    if (!device) {
        return [super nextDrawable];
    }
    CGSize scaled = [self drawableSize];
    if (scaled.width < 64 || scaled.height < 64) {
        return [super nextDrawable];
    }
    // 防御：确保底层真实 CAMetalLayer 的 framebufferOnly 始终为 NO
    if (self.framebufferOnly) {
        [super setFramebufferOnly:NO];
    }
    [self quartzEnsureOffscreenPool:device size:scaled format:self.pixelFormat];
    if (_offscreenPool.count == 0) {
        return [super nextDrawable];
    }
    id<MTLTexture> tex = _offscreenPool[_poolCursor % _offscreenPool.count];
    _poolCursor++;

    QuartzMetalFXProxyDrawable *proxy = [[QuartzMetalFXProxyDrawable alloc] init];
    proxy.texture = tex;
    proxy.ownerLayer = self;
    proxy.drawableID = ++_nextDrawableId;
    return proxy;
}

- (void)quartzEncodeUpscaleFrom:(id<MTLTexture>)src
                             to:(id<MTLTexture>)dst
                onCommandBuffer:(id<MTLCommandBuffer>)cmdBuf
                         device:(id<MTLDevice>)device {
    if (!src || !dst || src.width == 0 || src.height == 0 || dst.width == 0 || dst.height == 0) {
        return;
    }
    if (src.width == dst.width && src.height == dst.height &&
        src.pixelFormat == dst.pixelFormat && self.quartzSharpness <= 0.01f) {
        id<MTLBlitCommandEncoder> blit = [cmdBuf blitCommandEncoder];
        [blit copyFromTexture:src
                  sourceSlice:0
                  sourceLevel:0
                 sourceOrigin:MTLOriginMake(0, 0, 0)
                   sourceSize:MTLSizeMake(src.width, src.height, 1)
                    toTexture:dst
             destinationSlice:0
             destinationLevel:0
            destinationOrigin:MTLOriginMake(0, 0, 0)];
        [blit endEncoding];
        return;
    }

#if QUARTZ_HAS_METALFX_HEADER
    if (@available(iOS 16.0, *)) {
        if (dst.width >= src.width && dst.height >= src.height) {
            [self quartzEnsureSpatialScaler:device
                                     inSize:CGSizeMake(src.width, src.height)
                                    outSize:CGSizeMake(dst.width, dst.height)
                                   inFormat:src.pixelFormat
                                  outFormat:dst.pixelFormat];
            if (_spatialScaler) {
                id<MTLFXSpatialScaler> scaler = (id<MTLFXSpatialScaler>)_spatialScaler;
                scaler.colorTexture = src;
                scaler.inputContentWidth = src.width;
                scaler.inputContentHeight = src.height;
                scaler.outputTexture = dst;
                [scaler encodeToCommandBuffer:cmdBuf];
                return;
            }
        }
    }
#endif

    // 兜底：内嵌双线性 + RCAS Compute Shader
    [self quartzEnsurePipelines:device];
    if (_rcasPipe) {
        id<MTLComputeCommandEncoder> enc = [cmdBuf computeCommandEncoder];
        [enc setComputePipelineState:_rcasPipe];
        [enc setTexture:src atIndex:0];
        [enc setTexture:dst atIndex:1];
        QuartzScaleParams params = {
            .inputSize = { (float)src.width, (float)src.height },
            .outputSize = { (float)dst.width, (float)dst.height },
            .sharpness = self.quartzSharpness,
            .alpha = 0.5f,
            .disoccThreshold = 0.25f,
            .searchRadius = 4,
        };
        [enc setBytes:&params length:sizeof(params) atIndex:0];
        MTLSize tg = MTLSizeMake(8, 8, 1);
        MTLSize grid = MTLSizeMake((dst.width + 7) / 8, (dst.height + 7) / 8, 1);
        [enc dispatchThreadgroups:grid threadsPerThreadgroup:tg];
        [enc endEncoding];
    }
}

- (void)quartzEncodePresentForProxy:(QuartzMetalFXProxyDrawable *)proxy
                    onCommandBuffer:(id<MTLCommandBuffer>)cmdBuf
                       origSelector:(SEL)origSel
                            timeArg:(CFTimeInterval)timeArg {
    id<MTLDevice> device = cmdBuf.device ?: self.device;
    if (!device) return;
    if (self.framebufferOnly) {
        [super setFramebufferOnly:NO];
    }
    // 关键约束：单个 CommandBuffer 最多只获取一个真实 CAMetalDrawable，
    // 避免在 maximumDrawableCount=3 的交换链上同时持双 Drawable 触发 1s 超时卡死/死锁。
    id<CAMetalDrawable> realDrawable = [super nextDrawable];
    if (!realDrawable) {
        return;
    }
    id<MTLTexture> src = proxy.texture;
    id<MTLTexture> dst = realDrawable.texture;
    if (!src || !dst) {
        return;
    }
    if (!_firstFrameLogged) {
        _firstFrameLogged = YES;
        CGRect b = self.bounds;
        quartz_mfx_log([NSString stringWithFormat:
            @"[QuartzMetalFX] frame1 src=%lux%lu(fmt=%lu) dst=%lux%lu(fmt=%lu) bounds=%.0fx%.0f scale=%.2f native=%.0fx%.0f fbOnly=%d fg=%d scaler=%d",
            (unsigned long)src.width, (unsigned long)src.height, (unsigned long)src.pixelFormat,
            (unsigned long)dst.width, (unsigned long)dst.height, (unsigned long)dst.pixelFormat,
            b.size.width, b.size.height, (double)self.contentsScale,
            (double)_quartzNativeDrawableSize.width, (double)_quartzNativeDrawableSize.height,
            (int)self.framebufferOnly, (int)self.quartzFrameGenEnabled,
#if QUARTZ_HAS_METALFX_HEADER
            (int)(_spatialScaler != nil)
#else
            0
#endif
        ]);
    }

    if (!self.quartzFrameGenEnabled) {
        // Tier 1：纯超分直出真实帧
        [self quartzEncodeUpscaleFrom:src to:dst onCommandBuffer:cmdBuf device:device];
        [self quartzCallOrigPresent:realDrawable onCommandBuffer:cmdBuf origSelector:origSel timeArg:timeArg];
        return;
    }

    // Tier 2：超分 + 实验性光流 2x 帧生成（附 FPS 门控与卡顿熔断 + 异步补呈防死锁）
    [self quartzEnsurePipelines:device];
    [self quartzEnsureFrameGenTextures:device outSize:CGSizeMake(dst.width, dst.height) format:dst.pixelFormat];
    if (_nativeRing.count < 3) {
        [self quartzEncodeUpscaleFrom:src to:dst onCommandBuffer:cmdBuf device:device];
        [self quartzCallOrigPresent:realDrawable onCommandBuffer:cmdBuf origSelector:origSel timeArg:timeArg];
        return;
    }

    NSUInteger currIdx = _nativeRingCursor % _nativeRing.count;
    _nativeRingCursor++;
    id<MTLTexture> currTex = _nativeRing[currIdx];
    id<MTLTexture> prevTex = (_hasHistory && _prevRingIdx >= 0 && (NSUInteger)_prevRingIdx < _nativeRing.count)
                                 ? _nativeRing[(NSUInteger)_prevRingIdx]
                                 : nil;

    // 1) 将当前低分帧超分写入环形槽 currTex
    [self quartzEncodeUpscaleFrom:src to:currTex onCommandBuffer:cmdBuf device:device];

    CFTimeInterval now = CACurrentMediaTime();
    BOOL shouldInterp = NO;
    double halfFrameDelay = 0.00833;
    if (_hasHistory && prevTex && _lastPresentTs > 0.0) {
        double dt = now - _lastPresentTs;
        if (dt < 0.001) dt = 0.001;
        if (dt > 1.0) dt = 1.0;
        double prevEma = _emaDtSecs;
        _emaDtSecs = prevEma * 0.85 + dt * 0.15;

        BOOL isHitch = (dt >= 0.080) || (dt > prevEma * 2.0 && dt > 0.025);
        double maxAllowedDt = 1.0 / (double)MAX(self.quartzFrameGenMinFps, (NSUInteger)20);
        // 关键：当实际帧率已接近屏幕刷新率（如 60Hz 屏上已跑 >43fps，或 120Hz 屏上已跑 >86fps）时，
        // 强行每帧双提交会打爆 3-drawable VSync 队列导致反降帧卡顿，且用合成帧覆盖原生清晰帧。
        // 仅在帧率介于 [minFps, displayMaxHz * 0.72] 区间时启用插帧。
        double displayHz = (double)MAX(_displayMaxHz, (NSInteger)60);
        double minInterpDt = 1.0 / (displayHz * 0.72);
        if (isHitch) {
            _goodFrames = 0;
        } else if (_emaDtSecs <= maxAllowedDt && _emaDtSecs >= minInterpDt) {
            _goodFrames++;
            if (_goodFrames >= 3) {
                shouldInterp = YES;
                halfFrameDelay = _emaDtSecs * 0.5;
                double minDelay = 0.5 / displayHz;
                if (halfFrameDelay < minDelay) halfFrameDelay = minDelay;
                if (halfFrameDelay > 0.01667) halfFrameDelay = 0.01667;
            }
        } else {
            _goodFrames = 0;
        }
    }
    _lastPresentTs = now;
    _prevRingIdx = (NSInteger)currIdx;
    _hasHistory = YES;

    uint64_t myGen = atomic_fetch_add(&_fgGeneration, 1) + 1;

    if (shouldInterp && prevTex && _flowPipe && _warpPipe && _flowTexture && _fgCmdQueue) {
        QuartzScaleParams params = {
            .inputSize = { (float)currTex.width, (float)currTex.height },
            .outputSize = { (float)dst.width, (float)dst.height },
            .sharpness = self.quartzSharpness,
            .alpha = 0.5f,
            .disoccThreshold = 0.25f,
            .searchRadius = 4,
        };
        // Pass A: 估算半分辨率光流
        id<MTLComputeCommandEncoder> encFlow = [cmdBuf computeCommandEncoder];
        [encFlow setComputePipelineState:_flowPipe];
        [encFlow setTexture:prevTex atIndex:0];
        [encFlow setTexture:currTex atIndex:1];
        [encFlow setTexture:_flowTexture atIndex:2];
        [encFlow setBytes:&params length:sizeof(params) atIndex:0];
        [encFlow dispatchThreadgroups:MTLSizeMake((_flowTexture.width + 7) / 8, (_flowTexture.height + 7) / 8, 1)
                threadsPerThreadgroup:MTLSizeMake(8, 8, 1)];
        [encFlow endEncoding];

        // Pass B: 双向光流 Warp 生成中间帧直接写入 realDrawable（本 cmdBuf 仅持此 1 个 Drawable）
        id<MTLComputeCommandEncoder> encWarp = [cmdBuf computeCommandEncoder];
        [encWarp setComputePipelineState:_warpPipe];
        [encWarp setTexture:prevTex atIndex:0];
        [encWarp setTexture:currTex atIndex:1];
        [encWarp setTexture:_flowTexture atIndex:2];
        [encWarp setTexture:dst atIndex:3];
        [encWarp setBytes:&params length:sizeof(params) atIndex:0];
        [encWarp dispatchThreadgroups:MTLSizeMake((dst.width + 7) / 8, (dst.height + 7) / 8, 1)
                threadsPerThreadgroup:MTLSizeMake(8, 8, 1)];
        [encWarp endEncoding];

        // 跨队列 GPU 同步：确保 cb2 读取 currTex 前 cmdBuf 已完成 MTLFXSpatialScaler 写入
        uint64_t evVal = ++_fgEventVal;
        id<MTLEvent> fgEv = _fgEvent;
        if (fgEv) {
            [cmdBuf encodeSignalEvent:fgEv value:evVal];
        }

        // 先呈插值帧
        [self quartzCallOrigPresent:realDrawable onCommandBuffer:cmdBuf origSelector:origSel timeArg:timeArg];

        // 当本 cmdBuf 完成调度后，在独立串行队列上异步补呈真实帧 currTex：
        // 若期间已有新帧抵达（_fgGeneration 变化），直接跳过过期补呈，绝不阻塞游戏渲染线程。
        __weak QuartzMetalFXLayer *weakSelf = self;
        id<MTLCommandQueue> fgQueue = _fgCmdQueue;
        dispatch_queue_t presentQ = _fgPresentQueue;
        double delaySecs = halfFrameDelay;
        [cmdBuf addScheduledHandler:^(id<MTLCommandBuffer> _Nonnull scheduledBuf) {
            (void)scheduledBuf;
            dispatch_async(presentQ, ^{
                QuartzMetalFXLayer *strongSelf = weakSelf;
                if (!strongSelf || !strongSelf.quartzFrameGenEnabled) return;
                if (atomic_load(&strongSelf->_fgGeneration) != myGen) return;

                id<CAMetalDrawable> d2 = [strongSelf quartzNextRealDrawable];
                if (!d2) return;
                if (atomic_load(&strongSelf->_fgGeneration) != myGen) return;

                id<MTLTexture> d2Tex = d2.texture;
                if (!d2Tex || d2Tex.width != currTex.width || d2Tex.height != currTex.height) return;

                id<MTLCommandBuffer> cb2 = [fgQueue commandBuffer];
                if (!cb2) return;
                if (fgEv) {
                    [cb2 encodeWaitForEvent:fgEv value:evVal];
                }
                id<MTLBlitCommandEncoder> blit2 = [cb2 blitCommandEncoder];
                [blit2 copyFromTexture:currTex
                           sourceSlice:0 sourceLevel:0 sourceOrigin:MTLOriginMake(0, 0, 0)
                            sourceSize:MTLSizeMake(currTex.width, currTex.height, 1)
                             toTexture:d2Tex destinationSlice:0 destinationLevel:0 destinationOrigin:MTLOriginMake(0, 0, 0)];
                [blit2 endEncoding];
                if (gOrigPresentDrawableAfterMin) {
                    gOrigPresentDrawableAfterMin(cb2, @selector(presentDrawable:afterMinimumDuration:), d2, delaySecs);
                } else if (gOrigPresentDrawable) {
                    gOrigPresentDrawable(cb2, @selector(presentDrawable:), d2);
                }
                [cb2 commit];
            });
        }];
        return;
    }

    // 直出真实帧
    id<MTLBlitCommandEncoder> blit = [cmdBuf blitCommandEncoder];
    [blit copyFromTexture:currTex
              sourceSlice:0 sourceLevel:0 sourceOrigin:MTLOriginMake(0, 0, 0)
               sourceSize:MTLSizeMake(dst.width, dst.height, 1)
                toTexture:dst destinationSlice:0 destinationLevel:0 destinationOrigin:MTLOriginMake(0, 0, 0)];
    [blit endEncoding];
    [self quartzCallOrigPresent:realDrawable onCommandBuffer:cmdBuf origSelector:origSel timeArg:timeArg];
}

- (nullable id<CAMetalDrawable>)quartzNextRealDrawable {
    return [super nextDrawable];
}

- (void)quartzCallOrigPresent:(id<CAMetalDrawable>)drawable
              onCommandBuffer:(id<MTLCommandBuffer>)cmdBuf
                 origSelector:(SEL)origSel
                      timeArg:(CFTimeInterval)timeArg {
    if (origSel == @selector(presentDrawable:atTime:) && gOrigPresentDrawableAtTime) {
        gOrigPresentDrawableAtTime(cmdBuf, origSel, drawable, timeArg);
    } else if (origSel == @selector(presentDrawable:afterMinimumDuration:) && gOrigPresentDrawableAfterMin) {
        gOrigPresentDrawableAfterMin(cmdBuf, origSel, drawable, timeArg);
    } else if (gOrigPresentDrawable) {
        gOrigPresentDrawable(cmdBuf, @selector(presentDrawable:), drawable);
    }
}

@end
