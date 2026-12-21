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
// 2. quartz_of_coarse_flow: 第一阶段粗搜索光流（±24px 范围 + 静态 HUD 早停）
// 3. quartz_of_refine_flow: 第二阶段精细搜索（±3px 逐像素 + 3x3 空间中值平滑）
// 4. quartz_fg_warp_blend: 双向光流 Warp + 散度/颜色遮挡检测 + 静态 UI 保护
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
    "static inline float qz_color_cost(float3 a, float3 b) {\n"
    "    float3 d = fabs(a - b);\n"
    "    return d.r * 0.35f + d.g * 0.50f + d.b * 0.15f;\n"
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
    "// 2A. 第一阶段粗搜索光流（1/4 分辨率，±24px 有效搜索范围 + 静态 HUD 早停）\n"
    "kernel void quartz_of_coarse_flow(\n"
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
    "    int2 center = int2(int(gid.x * 4) + 2, int(gid.y * 4) + 2);\n"
    "\n"
    "    // 静态区域 / HUD 保护：若 3x3 采样点几乎无变化，直接输出零位移避免准星/快捷栏抖动\n"
    "    float zeroSad = 0.0f;\n"
    "    float maxDelta = 0.0f;\n"
    "    for (int by = -1; by <= 1; ++by) {\n"
    "        for (int bx = -1; bx <= 1; ++bx) {\n"
    "            int2 pc = clamp(center + int2(bx * 3, by * 3), int2(0), maxC);\n"
    "            float3 cc = currTex.read(uint2(pc)).rgb;\n"
    "            float3 cp = prevTex.read(uint2(pc)).rgb;\n"
    "            float cost = qz_color_cost(cc, cp);\n"
    "            zeroSad += cost;\n"
    "            maxDelta = max(maxDelta, cost);\n"
    "        }\n"
    "    }\n"
    "    if (maxDelta < 0.015f) {\n"
    "        flowTex.write(float4(0.0f, 0.0f, 0.0f, 0.0f), gid);\n"
    "        return;\n"
    "    }\n"
    "\n"
    "    float2 bestMv = float2(0.0f);\n"
    "    float bestSad = zeroSad;\n"
    "    int radius = clamp(p.searchRadius, 4, 6);\n"
    "\n"
    "    // 步长 4px，覆盖 ±24px（适应快速视角旋转）\n"
    "    for (int dy = -radius; dy <= radius; dy += 2) {\n"
    "        for (int dx = -radius; dx <= radius; dx += 2) {\n"
    "            if (dx == 0 && dy == 0) continue;\n"
    "            int2 off = int2(dx * 4, dy * 4);\n"
    "            float sad = 0.0f;\n"
    "            for (int by = -1; by <= 1; ++by) {\n"
    "                for (int bx = -1; bx <= 1; ++bx) {\n"
    "                    int2 pc = clamp(center + int2(bx * 3, by * 3), int2(0), maxC);\n"
    "                    int2 pp = clamp(pc + off, int2(0), maxC);\n"
    "                    float3 cc = currTex.read(uint2(pc)).rgb;\n"
    "                    float3 cp = prevTex.read(uint2(pp)).rgb;\n"
    "                    sad += qz_color_cost(cc, cp);\n"
    "                }\n"
    "            }\n"
    "            // 轻微偏向小位移，减少平坦天空/草地误匹配\n"
    "            sad += 0.0022f * float(dx * dx + dy * dy);\n"
    "            if (sad < bestSad) {\n"
    "                bestSad = sad;\n"
    "                bestMv = float2(float(off.x), float(off.y));\n"
    "            }\n"
    "        }\n"
    "    }\n"
    "    flowTex.write(float4(bestMv, 0.0f, 0.0f), gid);\n"
    "}\n"
    "\n"
    "// 2B. 第二阶段精细搜索 + 3x3 空间平滑（消除块状噪声并提升边缘运动精度）\n"
    "kernel void quartz_of_refine_flow(\n"
    "    texture2d<float, access::read>  prevTex   [[texture(0)]],\n"
    "    texture2d<float, access::read>  currTex   [[texture(1)]],\n"
    "    texture2d<float, access::read>  coarseTex [[texture(2)]],\n"
    "    texture2d<float, access::write> smoothTex [[texture(3)]],\n"
    "    constant QuartzScaleParams &p [[buffer(0)]],\n"
    "    uint2 gid [[thread_position_in_grid]])\n"
    "{\n"
    "    uint w = smoothTex.get_width();\n"
    "    uint h = smoothTex.get_height();\n"
    "    if (gid.x >= w || gid.y >= h) return;\n"
    "\n"
    "    int2 maxF = int2(int(w) - 1, int(h) - 1);\n"
    "    int2 maxC = int2(int(currTex.get_width()) - 1, int(currTex.get_height()) - 1);\n"
    "    int2 center = int2(int(gid.x * 4) + 2, int(gid.y * 4) + 2);\n"
    "\n"
    "    // 计算 3x3 邻域粗光流均值作为空间正则基准\n"
    "    float2 sumMv = float2(0.0f);\n"
    "    float2 selfMv = coarseTex.read(gid).xy;\n"
    "    for (int ny = -1; ny <= 1; ++ny) {\n"
    "        for (int nx = -1; nx <= 1; ++nx) {\n"
    "            int2 np = clamp(int2(gid) + int2(nx, ny), int2(0), maxF);\n"
    "            sumMv += coarseTex.read(uint2(np)).xy;\n"
    "        }\n"
    "    }\n"
    "    float2 avgMv = sumMv / 9.0f;\n"
    "    // 若当前块是孤立噪点（与邻域差过大），回拉到邻域均值作为精细搜索起点\n"
    "    float2 baseMv = (length(selfMv - avgMv) > 10.0f) ? avgMv : selfMv;\n"
    "    int2 baseInt = int2(round(baseMv));\n"
    "\n"
    "    float2 bestMv = baseMv;\n"
    "    float bestSad = 1e9f;\n"
    "    for (int dy = -2; dy <= 2; ++dy) {\n"
    "        for (int dx = -2; dx <= 2; ++dx) {\n"
    "            int2 off = baseInt + int2(dx, dy);\n"
    "            float sad = 0.0f;\n"
    "            for (int by = -1; by <= 1; ++by) {\n"
    "                for (int bx = -1; bx <= 1; ++bx) {\n"
    "                    int2 pc = clamp(center + int2(bx * 2, by * 2), int2(0), maxC);\n"
    "                    int2 pp = clamp(pc + off, int2(0), maxC);\n"
    "                    float lc = qz_luma(currTex.read(uint2(pc)).rgb);\n"
    "                    float lp = qz_luma(prevTex.read(uint2(pp)).rgb);\n"
    "                    sad += fabs(lc - lp);\n"
    "                }\n"
    "            }\n"
    "            float reg = 0.0015f * length(float2(off) - avgMv);\n"
    "            if (sad + reg < bestSad) {\n"
    "                bestSad = sad + reg;\n"
    "                bestMv = float2(float(off.x), float(off.y));\n"
    "            }\n"
    "        }\n"
    "    }\n"
    "    // 与邻域轻度融合以抑制块边界撕裂\n"
    "    float2 finalMv = mix(bestMv, avgMv, 0.25f);\n"
    "    smoothTex.write(float4(finalMv, 0.0f, 0.0f), gid);\n"
    "}\n"
    "\n"
    "// 3. 双向光流 Warp + 散度/颜色遮挡检测 + 静态 UI 保护插帧\n"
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
    "    float3 cOrigCurr = currTex.sample(s, uv).rgb;\n"
    "    float3 cOrigPrev = prevTex.sample(s, uv).rgb;\n"
    "    // 全分辨率静态像素/HUD 保护：准星、快捷栏、聊天文字直接输出零重影\n"
    "    if (length(cOrigCurr - cOrigPrev) < 0.014f) {\n"
    "        dstTex.write(float4(cOrigCurr, 1.0f), gid);\n"
    "        return;\n"
    "    }\n"
    "\n"
    "    float2 mvPx = flowTex.sample(s, uv).xy;\n"
    "    // 估算局部光流散度，识别运动物体边缘遮挡区\n"
    "    float2 fStep = float2(4.0f) * invDim;\n"
    "    float2 mvL = flowTex.sample(s, uv - float2(fStep.x, 0.0f)).xy;\n"
    "    float2 mvR = flowTex.sample(s, uv + float2(fStep.x, 0.0f)).xy;\n"
    "    float2 mvU = flowTex.sample(s, uv - float2(0.0f, fStep.y)).xy;\n"
    "    float2 mvD = flowTex.sample(s, uv + float2(0.0f, fStep.y)).xy;\n"
    "    float flowDiv = (length(mvR - mvL) + length(mvD - mvU)) * 0.03f;\n"
    "\n"
    "    float2 mvUv = mvPx * invDim;\n"
    "    float a = clamp(p.alpha, 0.0f, 1.0f);\n"
    "\n"
    "    float2 uvPrev = clamp(uv + mvUv * (1.0f - a), float2(0.0f), float2(1.0f));\n"
    "    float2 uvCurr = clamp(uv - mvUv * a, float2(0.0f), float2(1.0f));\n"
    "\n"
    "    float3 cPrev = prevTex.sample(s, uvPrev).rgb;\n"
    "    float3 cCurr = currTex.sample(s, uvCurr).rgb;\n"
    "\n"
    "    float colorDiff = length(cPrev - cCurr);\n"
    "    float thresh = max(p.disoccThreshold, 0.14f);\n"
    "    float disocc = clamp(smoothstep(thresh * 0.40f, thresh, colorDiff + flowDiv * 0.12f), 0.0f, 1.0f);\n"
    "    float3 blended = mix(cPrev, cCurr, a);\n"
    "    float3 outRgb = mix(blended, cOrigCurr, disocc * 0.90f);\n"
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

typedef NS_ENUM(int32_t, QuartzFgReason) {
    QuartzFgReasonOff = 0,
    QuartzFgReasonActive = 1,
    QuartzFgReasonHiFps = 2,
    QuartzFgReasonLoFps = 3,
    QuartzFgReasonHitch = 4,
    QuartzFgReasonWarmup = 5,
};

@interface QuartzMetalFXLayer ()
- (void)quartzPresentProxyStandalone:(id<CAMetalDrawable>)proxy
                        origSelector:(SEL)origSel
                             timeArg:(CFTimeInterval)timeArg;
@end

// ---------------------------------------------------------------------------
// 代理 Drawable：实现 CAMetalDrawable 协议，承载离屏低分 MTLTexture
// ---------------------------------------------------------------------------
@interface QuartzMetalFXProxyDrawable : NSObject <CAMetalDrawable>
@property (nonatomic, strong) id<MTLTexture> texture;
@property (nonatomic, weak) QuartzMetalFXLayer *ownerLayer;
@property (nonatomic, assign) NSUInteger drawableID;
@property (nonatomic, assign) CFTimeInterval presentedTime;
@property (nonatomic, assign) BOOL presented;
@end

@implementation QuartzMetalFXProxyDrawable

- (CAMetalLayer *)layer {
    return self.ownerLayer;
}

- (void)present {
    if (self.presented) return;
    self.presented = YES;
    QuartzMetalFXLayer *layer = self.ownerLayer;
    if (layer) {
        [layer quartzPresentProxyStandalone:self origSelector:@selector(presentDrawable:) timeArg:0.0];
    }
}

- (void)presentAtTime:(CFTimeInterval)presentationTime {
    if (self.presented) return;
    self.presented = YES;
    QuartzMetalFXLayer *layer = self.ownerLayer;
    if (layer) {
        [layer quartzPresentProxyStandalone:self origSelector:@selector(presentDrawable:atTime:) timeArg:presentationTime];
    }
}

- (void)presentAfterMinimumDuration:(CFTimeInterval)duration {
    if (self.presented) return;
    self.presented = YES;
    QuartzMetalFXLayer *layer = self.ownerLayer;
    if (layer) {
        [layer quartzPresentProxyStandalone:self origSelector:@selector(presentDrawable:afterMinimumDuration:) timeArg:duration];
    }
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
    id<MTLComputePipelineState> _coarseFlowPipe;
    id<MTLComputePipelineState> _refineFlowPipe;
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
    id<MTLTexture> _flowCoarseTex;
    id<MTLTexture> _flowSmoothTex;
    id<MTLCommandQueue> _fgCmdQueue;
    id<MTLEvent> _fgEvent;
    uint64_t _fgEventVal;
    NSInteger _displayMaxHz;
    dispatch_queue_t _fgPresentQueue;
    _Atomic uint64_t _fgGeneration;

    BOOL _nativeFrameInterpolatorChecked;
    BOOL _hasHistory;
    BOOL _fgWasActive;
    CFTimeInterval _lastPresentTs;
    double _emaDtSecs;
    NSUInteger _goodFrames;
    BOOL _firstFrameLogged;
    CGFloat _quartzNativeContentsScale;

    // 实时监测统计（原子计数器，主线程 4Hz 定时读取刷新 HUD）
    _Atomic uint64_t _statNativeFrames;
    _Atomic uint64_t _statInterpFrames;
    _Atomic int32_t _statFgReason;
    _Atomic uint32_t _statSrcW;
    _Atomic uint32_t _statSrcH;
    _Atomic uint32_t _statDstW;
    _Atomic uint32_t _statDstH;
    _Atomic int32_t _statUsingMetalFx;

    UILabel *_overlayLabel;
    dispatch_source_t _overlayTimer;
    uint64_t _lastOverlayNative;
    uint64_t _lastOverlayInterp;
    CFTimeInterval _lastOverlayTs;
}
- (void)quartzEncodePresentForProxy:(QuartzMetalFXProxyDrawable *)proxy
                    onCommandBuffer:(id<MTLCommandBuffer>)cmdBuf
                       origSelector:(SEL)origSel
                            timeArg:(CFTimeInterval)timeArg;
@end

// ---------------------------------------------------------------------------
// 多子类安全的 MTLCommandBuffer presentDrawable:* 钩子表
// （同时覆盖标准 commandBuffer 与 MoltenVK 常用的 commandBufferWithUnretainedReferences）
// ---------------------------------------------------------------------------
typedef struct {
    Class cls;
    void (*origPresent)(id, SEL, id<MTLDrawable>);
    void (*origPresentAtTime)(id, SEL, id<MTLDrawable>, CFTimeInterval);
    void (*origPresentAfterMin)(id, SEL, id<MTLDrawable>, CFTimeInterval);
} QuartzCmdBufHookEntry;

static QuartzCmdBufHookEntry gCmdBufHooks[8];
static int gCmdBufHookCount = 0;

static const QuartzCmdBufHookEntry *quartz_find_hook_entry(id obj) {
    Class c = object_getClass(obj);
    for (int i = 0; i < gCmdBufHookCount; ++i) {
        if (gCmdBufHooks[i].cls == c) return &gCmdBufHooks[i];
    }
    return gCmdBufHookCount > 0 ? &gCmdBufHooks[0] : NULL;
}

static void quartz_swizzled_presentDrawable(id self, SEL _cmd, id<MTLDrawable> drawable) {
    if ([drawable isKindOfClass:[QuartzMetalFXProxyDrawable class]]) {
        QuartzMetalFXProxyDrawable *proxy = (QuartzMetalFXProxyDrawable *)drawable;
        proxy.presented = YES;
        QuartzMetalFXLayer *layer = proxy.ownerLayer;
        if (layer) {
            [layer quartzEncodePresentForProxy:proxy
                               onCommandBuffer:(id<MTLCommandBuffer>)self
                                  origSelector:_cmd
                                       timeArg:0.0];
            return;
        }
    }
    const QuartzCmdBufHookEntry *e = quartz_find_hook_entry(self);
    if (e && e->origPresent) {
        e->origPresent(self, _cmd, drawable);
    }
}

static void quartz_swizzled_presentDrawableAtTime(id self, SEL _cmd, id<MTLDrawable> drawable, CFTimeInterval t) {
    if ([drawable isKindOfClass:[QuartzMetalFXProxyDrawable class]]) {
        QuartzMetalFXProxyDrawable *proxy = (QuartzMetalFXProxyDrawable *)drawable;
        proxy.presented = YES;
        QuartzMetalFXLayer *layer = proxy.ownerLayer;
        if (layer) {
            [layer quartzEncodePresentForProxy:proxy
                               onCommandBuffer:(id<MTLCommandBuffer>)self
                                  origSelector:_cmd
                                       timeArg:t];
            return;
        }
    }
    const QuartzCmdBufHookEntry *e = quartz_find_hook_entry(self);
    if (e && e->origPresentAtTime) {
        e->origPresentAtTime(self, _cmd, drawable, t);
    }
}

static void quartz_swizzled_presentDrawableAfterMin(id self, SEL _cmd, id<MTLDrawable> drawable, CFTimeInterval d) {
    if ([drawable isKindOfClass:[QuartzMetalFXProxyDrawable class]]) {
        QuartzMetalFXProxyDrawable *proxy = (QuartzMetalFXProxyDrawable *)drawable;
        proxy.presented = YES;
        QuartzMetalFXLayer *layer = proxy.ownerLayer;
        if (layer) {
            [layer quartzEncodePresentForProxy:proxy
                               onCommandBuffer:(id<MTLCommandBuffer>)self
                                  origSelector:_cmd
                                       timeArg:d];
            return;
        }
    }
    const QuartzCmdBufHookEntry *e = quartz_find_hook_entry(self);
    if (e && e->origPresentAfterMin) {
        e->origPresentAfterMin(self, _cmd, drawable, d);
    }
}

static void quartz_hook_cmdbuf_class(Class cls) {
    if (!cls || gCmdBufHookCount >= 8) return;
    for (int i = 0; i < gCmdBufHookCount; ++i) {
        if (gCmdBufHooks[i].cls == cls) return;
    }
    QuartzCmdBufHookEntry entry = {0};
    entry.cls = cls;

    Method m1 = class_getInstanceMethod(cls, @selector(presentDrawable:));
    if (m1) {
        IMP cur = method_getImplementation(m1);
        if (cur != (IMP)quartz_swizzled_presentDrawable) {
            entry.origPresent = (void (*)(id, SEL, id<MTLDrawable>))method_setImplementation(m1, (IMP)quartz_swizzled_presentDrawable);
        }
    }
    Method m2 = class_getInstanceMethod(cls, @selector(presentDrawable:atTime:));
    if (m2) {
        IMP cur = method_getImplementation(m2);
        if (cur != (IMP)quartz_swizzled_presentDrawableAtTime) {
            entry.origPresentAtTime = (void (*)(id, SEL, id<MTLDrawable>, CFTimeInterval))method_setImplementation(m2, (IMP)quartz_swizzled_presentDrawableAtTime);
        }
    }
    Method m3 = class_getInstanceMethod(cls, @selector(presentDrawable:afterMinimumDuration:));
    if (m3) {
        IMP cur = method_getImplementation(m3);
        if (cur != (IMP)quartz_swizzled_presentDrawableAfterMin) {
            entry.origPresentAfterMin = (void (*)(id, SEL, id<MTLDrawable>, CFTimeInterval))method_setImplementation(m3, (IMP)quartz_swizzled_presentDrawableAfterMin);
        }
    }
    if (entry.origPresent || entry.origPresentAtTime || entry.origPresentAfterMin) {
        gCmdBufHooks[gCmdBufHookCount++] = entry;
        quartz_mfx_log([NSString stringWithFormat:@"[QuartzMetalFX] MTLCommandBuffer present hooks installed on %@", NSStringFromClass(cls)]);
    }
}

void quartz_metalfx_install_hooks(void) {
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        id<MTLDevice> dev = MTLCreateSystemDefaultDevice();
        if (!dev) return;
        id<MTLCommandQueue> q = [dev newCommandQueue];
        if (!q) return;
        id<MTLCommandBuffer> cb1 = [q commandBuffer];
        if (cb1) quartz_hook_cmdbuf_class(object_getClass(cb1));
        id<MTLCommandBuffer> cb2 = [q commandBufferWithUnretainedReferences];
        if (cb2) quartz_hook_cmdbuf_class(object_getClass(cb2));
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
    snprintf(buf, sizeof(buf), "%d", frame_gen_min_fps > 0 ? frame_gen_min_fps : 30);
    setenv("QUARTZ_FRAME_GEN_MIN_FPS", buf, 1);
}

static UIWindow *quartz_find_key_window(void) {
    for (UIScene *scene in [UIApplication sharedApplication].connectedScenes) {
        if (scene.activationState != UISceneActivationStateForegroundActive) continue;
        if (![scene isKindOfClass:[UIWindowScene class]]) continue;
        UIWindowScene *ws = (UIWindowScene *)scene;
        for (UIWindow *w in ws.windows) {
            if (w.isKeyWindow && !w.hidden) return w;
        }
        if (ws.windows.firstObject) return ws.windows.firstObject;
    }
    return nil;
}

@implementation QuartzMetalFXLayer

- (instancetype)init {
    self = [super init];
    if (self) {
        _quartzRenderScale = 1.0;
        _quartzNativeContentsScale = 1.0;
        _quartzSharpness = 0.5f;
        _quartzFrameGenMinFps = 30;
        _emaDtSecs = 1.0 / 60.0;
        _offscreenPool = [NSMutableArray arrayWithCapacity:3];
        _nativeRing = [NSMutableArray arrayWithCapacity:3];
        _prevRingIdx = -1;
        _displayMaxHz = [NSThread isMainThread] ? [UIScreen mainScreen].maximumFramesPerSecond : 60;
        if (_displayMaxHz < 60) _displayMaxHz = 60;
        _fgPresentQueue = dispatch_queue_create("com.quartz.metalfx.fgpresent", DISPATCH_QUEUE_SERIAL);
        atomic_init(&_fgGeneration, 0);
        atomic_init(&_statNativeFrames, 0);
        atomic_init(&_statInterpFrames, 0);
        atomic_init(&_statFgReason, QuartzFgReasonOff);
        atomic_init(&_statSrcW, 0);
        atomic_init(&_statSrcH, 0);
        atomic_init(&_statDstW, 0);
        atomic_init(&_statDstH, 0);
        atomic_init(&_statUsingMetalFx, 0);
        [self quartzReloadUpscaleConfigFromEnv];
    }
    return self;
}

- (void)dealloc {
    [self quartzStopOverlay];
}

- (void)quartzStopOverlay {
    if (_overlayTimer) {
        dispatch_source_cancel(_overlayTimer);
        _overlayTimer = nil;
    }
    UILabel *lbl = _overlayLabel;
    _overlayLabel = nil;
    if (lbl) {
        dispatch_async(dispatch_get_main_queue(), ^{
            [lbl removeFromSuperview];
        });
    }
}

- (void)quartzStartOrUpdateOverlay {
    if (!self.quartzOverlayEnabled || ![self quartzNeedsProxy]) {
        [self quartzStopOverlay];
        return;
    }
    if (_overlayTimer) return;

    _lastOverlayNative = atomic_load(&_statNativeFrames);
    _lastOverlayInterp = atomic_load(&_statInterpFrames);
    _lastOverlayTs = CACurrentMediaTime();

    __weak QuartzMetalFXLayer *weakSelf = self;
    dispatch_source_t timer = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, 0, dispatch_get_main_queue());
    dispatch_source_set_timer(timer, dispatch_time(DISPATCH_TIME_NOW, (int64_t)(0.25 * NSEC_PER_SEC)),
                              (uint64_t)(0.25 * NSEC_PER_SEC), (uint64_t)(0.05 * NSEC_PER_SEC));
    dispatch_source_set_event_handler(timer, ^{
        QuartzMetalFXLayer *strongSelf = weakSelf;
        if (!strongSelf) return;
        [strongSelf quartzRefreshOverlayOnMainThread];
    });
    _overlayTimer = timer;
    dispatch_resume(timer);
}

- (void)quartzRefreshOverlayOnMainThread {
    if (!self.quartzOverlayEnabled || ![self quartzNeedsProxy]) {
        [self quartzStopOverlay];
        return;
    }
    NSInteger hz = [UIScreen mainScreen].maximumFramesPerSecond;
    if (hz >= 60) _displayMaxHz = hz;

    UIWindow *win = quartz_find_key_window();
    if (!win) return;

    if (!_overlayLabel) {
        UILabel *lbl = [[UILabel alloc] initWithFrame:CGRectZero];
        lbl.numberOfLines = 2;
        lbl.textAlignment = NSTextAlignmentCenter;
        lbl.font = [UIFont monospacedSystemFontOfSize:11.0 weight:UIFontWeightSemibold];
        lbl.textColor = [UIColor colorWithRed:0.86 green:0.98 blue:0.90 alpha:0.96];
        lbl.backgroundColor = [UIColor colorWithWhite:0.05 alpha:0.72];
        lbl.layer.cornerRadius = 8.0;
        lbl.layer.masksToBounds = YES;
        lbl.layer.borderWidth = 0.75;
        lbl.layer.borderColor = [UIColor colorWithRed:0.35 green:0.88 blue:0.65 alpha:0.45].CGColor;
        lbl.layer.zPosition = 9999.0;
        lbl.userInteractionEnabled = NO;
        _overlayLabel = lbl;
    }
    if (_overlayLabel.superview != win) {
        [_overlayLabel removeFromSuperview];
        [win addSubview:_overlayLabel];
    }

    CFTimeInterval now = CACurrentMediaTime();
    double dt = now - _lastOverlayTs;
    if (dt < 0.1) dt = 0.25;
    uint64_t curN = atomic_load(&_statNativeFrames);
    uint64_t curI = atomic_load(&_statInterpFrames);
    uint64_t dN = curN - _lastOverlayNative;
    uint64_t dI = curI - _lastOverlayInterp;
    _lastOverlayNative = curN;
    _lastOverlayInterp = curI;
    _lastOverlayTs = now;

    double nativeFps = (double)dN / dt;
    double outFps = (double)(dN + dI) / dt;
    int hitPct = (dN > 0) ? (int)llround(100.0 * (double)dI / (double)dN) : 0;
    if (hitPct > 100) hitPct = 100;

    uint32_t sw = atomic_load(&_statSrcW);
    uint32_t sh = atomic_load(&_statSrcH);
    uint32_t dw = atomic_load(&_statDstW);
    uint32_t dh = atomic_load(&_statDstH);
    BOOL mfx = atomic_load(&_statUsingMetalFx) != 0;
    int32_t reason = atomic_load(&_statFgReason);

    NSString *fgStatus = @"FG 关";
    if (self.quartzFrameGenEnabled) {
        switch (reason) {
            case QuartzFgReasonActive: fgStatus = [NSString stringWithFormat:@"FG 开(%d%%)", hitPct]; break;
            case QuartzFgReasonHiFps:  fgStatus = @"FG 暂停(近满帧)"; break;
            case QuartzFgReasonLoFps:  fgStatus = @"FG 暂停(低帧率)"; break;
            case QuartzFgReasonHitch:  fgStatus = @"FG 熔断(卡顿)"; break;
            case QuartzFgReasonWarmup: fgStatus = @"FG 预热"; break;
            default:                   fgStatus = @"FG 待机"; break;
        }
    }

    NSString *line1 = [NSString stringWithFormat:@"%@ %ux%u→%ux%u (%.0f%%) · %ldHz",
                       mfx ? @"MetalFX" : @"RCAS",
                       sw, sh, dw, dh,
                       (double)self.quartzRenderScale * 100.0,
                       (long)_displayMaxHz];
    NSString *line2 = [NSString stringWithFormat:@"FPS %.0f→%.0f · %@", nativeFps, outFps, fgStatus];
    _overlayLabel.text = [NSString stringWithFormat:@"%@\n%@", line1, line2];

    CGSize fit = [_overlayLabel sizeThatFits:CGSizeMake(win.bounds.size.width - 32.0, 60.0)];
    CGFloat w = ceil(fit.width) + 20.0;
    CGFloat h = ceil(fit.height) + 10.0;
    CGFloat topInset = win.safeAreaInsets.top;
    CGFloat y = MAX(topInset + 6.0, 10.0);
    _overlayLabel.frame = CGRectMake(floor((win.bounds.size.width - w) * 0.5), y, w, h);
    [win bringSubviewToFront:_overlayLabel];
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
    NSUInteger minFps = (minFpsStr && minFpsStr[0]) ? (NSUInteger)strtoul(minFpsStr, NULL, 10) : 30;
    if (minFps < 20) minFps = 20;
    if (minFps > 120) minFps = 120;

    const char *overlayStr = getenv("QUARTZ_UPSCALE_OVERLAY");
    BOOL overlay = active && (overlayStr != NULL && strcmp(overlayStr, "1") == 0);

    self.quartzUpscaleEnabled = active;
    self.quartzRenderScale = active ? scale : 1.0;
    self.quartzSharpness = sharp;
    self.quartzFrameGenEnabled = fg;
    self.quartzFrameGenMinFps = minFps;
    self.quartzOverlayEnabled = overlay;

    if ([self quartzNeedsProxy]) {
        [super setFramebufferOnly:NO];
        quartz_metalfx_install_hooks();
        quartz_mfx_log([NSString stringWithFormat:@"[QuartzMetalFX] active backend=%s scale=%.2f sharpness=%.2f frameGen=%d minFps=%lu overlay=%d hooks=%d",
                        backend ? backend : "off", (double)self.quartzRenderScale, (double)self.quartzSharpness,
                        (int)self.quartzFrameGenEnabled, (unsigned long)self.quartzFrameGenMinFps,
                        (int)self.quartzOverlayEnabled, gCmdBufHookCount]);
        if (self.quartzOverlayEnabled) {
            dispatch_async(dispatch_get_main_queue(), ^{
                [self quartzStartOrUpdateOverlay];
            });
        } else {
            [self quartzStopOverlay];
        }
    } else {
        [self quartzStopOverlay];
    }
    [self quartzResetUpscaleHistory];
}

- (void)quartzResetUpscaleHistory {
    atomic_fetch_add(&_fgGeneration, 1);
    _hasHistory = NO;
    _fgWasActive = NO;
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
    if (fRcas) _rcasPipe = [device newComputePipelineStateWithFunction:fRcas error:&err];

    id<MTLFunction> fCoarse = [lib newFunctionWithName:@"quartz_of_coarse_flow"];
    if (fCoarse) _coarseFlowPipe = [device newComputePipelineStateWithFunction:fCoarse error:&err];

    id<MTLFunction> fRefine = [lib newFunctionWithName:@"quartz_of_refine_flow"];
    if (fRefine) _refineFlowPipe = [device newComputePipelineStateWithFunction:fRefine error:&err];

    id<MTLFunction> fWarp = [lib newFunctionWithName:@"quartz_fg_warp_blend"];
    if (fWarp) _warpPipe = [device newComputePipelineStateWithFunction:fWarp error:&err];
}

- (void)quartzEnsureOffscreenPool:(id<MTLDevice>)device size:(CGSize)sz format:(MTLPixelFormat)fmt {
    NSUInteger w = (NSUInteger)sz.width;
    NSUInteger h = (NSUInteger)sz.height;
    if (w < 64 || h < 64) return;
    if (_offscreenPool.count == 3 &&
        (NSUInteger)_offscreenSize.width == w &&
        (NSUInteger)_offscreenSize.height == h &&
        _offscreenFormat == fmt) {
        return;
    }
    [_offscreenPool removeAllObjects];
    _poolCursor = 0;
    _offscreenSize = CGSizeMake(w, h);
    _offscreenFormat = fmt;

    MTLTextureDescriptor *desc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:fmt
                                                                                    width:w
                                                                                   height:h
                                                                                mipmapped:NO];
    desc.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead | MTLTextureUsageShaderWrite;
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
    _flowCoarseTex = [device newTextureWithDescriptor:fDesc];
    _flowSmoothTex = [device newTextureWithDescriptor:fDesc];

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
    proxy.presented = NO;
    return proxy;
}

- (void)quartzPresentProxyStandalone:(id<CAMetalDrawable>)proxy
                        origSelector:(SEL)origSel
                             timeArg:(CFTimeInterval)timeArg {
    if (![proxy isKindOfClass:[QuartzMetalFXProxyDrawable class]]) return;
    id<MTLDevice> device = self.device ?: MTLCreateSystemDefaultDevice();
    if (!device) return;
    if (!_fgCmdQueue) {
        _fgCmdQueue = [device newCommandQueue];
    }
    id<MTLCommandBuffer> cb = [_fgCmdQueue commandBuffer];
    if (!cb) return;
    [self quartzEncodePresentForProxy:(QuartzMetalFXProxyDrawable *)proxy
                      onCommandBuffer:cb
                         origSelector:origSel
                              timeArg:timeArg];
    [cb commit];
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
        atomic_store(&_statUsingMetalFx, 0);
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
                atomic_store(&_statUsingMetalFx, 1);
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

    atomic_store(&_statUsingMetalFx, 0);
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
            .disoccThreshold = 0.22f,
            .searchRadius = 6,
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
    id<CAMetalDrawable> realDrawable = [super nextDrawable];
    if (!realDrawable) {
        return;
    }
    id<MTLTexture> src = proxy.texture;
    id<MTLTexture> dst = realDrawable.texture;
    if (!src || !dst) {
        return;
    }

    atomic_fetch_add(&_statNativeFrames, 1);
    atomic_store(&_statSrcW, (uint32_t)src.width);
    atomic_store(&_statSrcH, (uint32_t)src.height);
    atomic_store(&_statDstW, (uint32_t)dst.width);
    atomic_store(&_statDstH, (uint32_t)dst.height);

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
        atomic_store(&_statFgReason, QuartzFgReasonOff);
        [self quartzEncodeUpscaleFrom:src to:dst onCommandBuffer:cmdBuf device:device];
        [self quartzCallOrigPresent:realDrawable onCommandBuffer:cmdBuf origSelector:origSel timeArg:timeArg];
        return;
    }

    // Tier 2：超分 + 两阶段光流 2x 帧生成（带迟滞自适应刷新率门控与 MTLEvent 跨队列同步）
    [self quartzEnsurePipelines:device];
    [self quartzEnsureFrameGenTextures:device outSize:CGSizeMake(dst.width, dst.height) format:dst.pixelFormat];
    if (_nativeRing.count < 3) {
        atomic_store(&_statFgReason, QuartzFgReasonOff);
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
    int32_t fgReason = QuartzFgReasonWarmup;
    double halfFrameDelay = 0.00833;
    if (_hasHistory && prevTex && _lastPresentTs > 0.0) {
        double dt = now - _lastPresentTs;
        if (dt < 0.001) dt = 0.001;
        if (dt > 1.0) dt = 1.0;
        double prevEma = _emaDtSecs;
        _emaDtSecs = prevEma * 0.82 + dt * 0.18;

        BOOL isHitch = (dt >= 0.120) || (dt > prevEma * 2.6 && dt > 0.048);
        // 允许低至 15fps 仍触发补帧（Sunrise + 光影常见 20~35fps），避免 60Hz 下 [35,48] 窗口过窄
        double effectiveMinFps = (double)MAX(MIN(self.quartzFrameGenMinFps, (NSUInteger)25), (NSUInteger)15);
        double maxAllowedDt = 1.0 / effectiveMinFps;
        double displayHz = (double)MAX(_displayMaxHz, (NSInteger)60);
        // 迟滞上限：未激活时低于 88% 刷新率（60Hz≈53fps, 120Hz≈106fps）即激活；已激活后放宽到 93% 防抖动
        double upperRatio = _fgWasActive ? 0.93 : 0.88;
        double minInterpDt = 1.0 / (displayHz * upperRatio);

        if (isHitch) {
            _goodFrames = 0;
            _fgWasActive = NO;
            fgReason = QuartzFgReasonHitch;
        } else if (_emaDtSecs > maxAllowedDt) {
            _goodFrames = 0;
            _fgWasActive = NO;
            fgReason = QuartzFgReasonLoFps;
        } else if (_emaDtSecs < minInterpDt) {
            _goodFrames = 0;
            _fgWasActive = NO;
            fgReason = QuartzFgReasonHiFps;
        } else {
            _goodFrames++;
            if (_goodFrames >= 2) {
                shouldInterp = YES;
                _fgWasActive = YES;
                fgReason = QuartzFgReasonActive;
                halfFrameDelay = _emaDtSecs * 0.5;
                double minDelay = 0.5 / displayHz;
                if (halfFrameDelay < minDelay) halfFrameDelay = minDelay;
                if (halfFrameDelay > 0.01667) halfFrameDelay = 0.01667;
            } else {
                fgReason = QuartzFgReasonWarmup;
            }
        }
    }
    atomic_store(&_statFgReason, fgReason);
    _lastPresentTs = now;
    _prevRingIdx = (NSInteger)currIdx;
    _hasHistory = YES;

    uint64_t myGen = atomic_fetch_add(&_fgGeneration, 1) + 1;

    if (shouldInterp && prevTex && _coarseFlowPipe && _refineFlowPipe && _warpPipe &&
        _flowCoarseTex && _flowSmoothTex && _fgCmdQueue) {
        atomic_fetch_add(&_statInterpFrames, 1);

        QuartzScaleParams params = {
            .inputSize = { (float)currTex.width, (float)currTex.height },
            .outputSize = { (float)dst.width, (float)dst.height },
            .sharpness = self.quartzSharpness,
            .alpha = 0.5f,
            .disoccThreshold = 0.22f,
            .searchRadius = 6,
        };
        // Pass A1: 粗搜索光流（±24px + 静态 HUD 早停）
        id<MTLComputeCommandEncoder> encCoarse = [cmdBuf computeCommandEncoder];
        [encCoarse setComputePipelineState:_coarseFlowPipe];
        [encCoarse setTexture:prevTex atIndex:0];
        [encCoarse setTexture:currTex atIndex:1];
        [encCoarse setTexture:_flowCoarseTex atIndex:2];
        [encCoarse setBytes:&params length:sizeof(params) atIndex:0];
        [encCoarse dispatchThreadgroups:MTLSizeMake((_flowCoarseTex.width + 7) / 8, (_flowCoarseTex.height + 7) / 8, 1)
                  threadsPerThreadgroup:MTLSizeMake(8, 8, 1)];
        [encCoarse endEncoding];

        // Pass A2: 精细光流 + 3x3 邻域平滑
        id<MTLComputeCommandEncoder> encRefine = [cmdBuf computeCommandEncoder];
        [encRefine setComputePipelineState:_refineFlowPipe];
        [encRefine setTexture:prevTex atIndex:0];
        [encRefine setTexture:currTex atIndex:1];
        [encRefine setTexture:_flowCoarseTex atIndex:2];
        [encRefine setTexture:_flowSmoothTex atIndex:3];
        [encRefine setBytes:&params length:sizeof(params) atIndex:0];
        [encRefine dispatchThreadgroups:MTLSizeMake((_flowSmoothTex.width + 7) / 8, (_flowSmoothTex.height + 7) / 8, 1)
                  threadsPerThreadgroup:MTLSizeMake(8, 8, 1)];
        [encRefine endEncoding];

        // Pass B: 双向光流 Warp + 散度/颜色遮挡检测 + 静态 UI 保护
        id<MTLComputeCommandEncoder> encWarp = [cmdBuf computeCommandEncoder];
        [encWarp setComputePipelineState:_warpPipe];
        [encWarp setTexture:prevTex atIndex:0];
        [encWarp setTexture:currTex atIndex:1];
        [encWarp setTexture:_flowSmoothTex atIndex:2];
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

        // 独立队列异步补呈真实帧 currTex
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
                const QuartzCmdBufHookEntry *e2 = quartz_find_hook_entry(cb2);
                if (e2 && e2->origPresentAfterMin) {
                    e2->origPresentAfterMin(cb2, @selector(presentDrawable:afterMinimumDuration:), d2, delaySecs);
                } else if (e2 && e2->origPresent) {
                    e2->origPresent(cb2, @selector(presentDrawable:), d2);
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
    const QuartzCmdBufHookEntry *e = quartz_find_hook_entry(cmdBuf);
    if (!e) return;
    if (origSel == @selector(presentDrawable:atTime:) && e->origPresentAtTime) {
        e->origPresentAtTime(cmdBuf, origSel, drawable, timeArg);
    } else if (origSel == @selector(presentDrawable:afterMinimumDuration:) && e->origPresentAfterMin) {
        e->origPresentAfterMin(cmdBuf, origSel, drawable, timeArg);
    } else if (e->origPresent) {
        e->origPresent(cmdBuf, @selector(presentDrawable:), drawable);
    }
}

@end
