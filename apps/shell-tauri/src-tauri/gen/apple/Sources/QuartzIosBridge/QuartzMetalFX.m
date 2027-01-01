#import "QuartzMetalFX.h"
#import "QuartzLifecycle.h"
#import <objc/runtime.h>
#import <objc/message.h>
#import <QuartzCore/QuartzCore.h>
#import <UIKit/UIKit.h>
#import <stdatomic.h>
#import <stdio.h>
#import <stdlib.h>
#import <string.h>
#include <unistd.h>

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
    "    int hasPrior;\n"
    "    float priorScale;\n"
    "    float flowScale;\n"
    "    float antiJelly;\n"
    "    float flowSmoothness;\n"
    "    float hudProtection;\n"
    "    float maxMotionPx;\n"
    "    int rcasDenoise;\n"
    "};\n"
    "\n"
    "static inline float qz_luma(float3 c) {\n"
    "    return dot(c, float3(0.299f, 0.587f, 0.114f));\n"
    "}\n"
    "\n"
    "// 零均值色度特征（中性灰为 0，清晰区分 MC 草地/泥土/水域/红砖等同亮度异色方块）\n"
    "static inline float qz_chroma(float3 c) {\n"
    "    return dot(c, float3(0.60f, -0.80f, 0.20f));\n"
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
    "    if (p.rcasDenoise != 0) {\n"
    "        float lB = qz_luma(b), lD = qz_luma(d), lE = qz_luma(e), lF = qz_luma(f), lH = qz_luma(h);\n"
    "        float nz = 0.25f * (lB + lD + lF + lH) - lE;\n"
    "        float rangeL = max(max(max(lB, lD), max(lF, lH)), lE) - min(min(min(lB, lD), min(lF, lH)), lE);\n"
    "        float noiseFactor = clamp(fabs(nz) / max(rangeL, 1e-4f), 0.0f, 1.0f);\n"
    "        lobe *= (1.0f - 0.5f * noiseFactor);\n"
    "    }\n"
    "    float3 outRgb = clamp((lobe * (b + d + f + h) + e) / (4.0f * lobe + 1.0f), 0.0f, 1.0f);\n"
    "    dstTex.write(float4(outRgb, 1.0f), gid);\n"
    "}\n"
    "\n"
    "// 2A. 特征金字塔底座（全分辨率 -> L1 1/4 分辨率：抗锯齿高斯亮度 + Sobel 结构梯度）\n"
    "// 消除像素风方块纹理混叠，且梯度对光影自动曝光/阴影亮度闪烁不敏感\n"
    "kernel void quartz_of_pyr_base(\n"
    "    texture2d<float, access::sample> srcTex [[texture(0)]],\n"
    "    texture2d<float, access::write>  dstPyr [[texture(1)]],\n"
    "    uint2 gid [[thread_position_in_grid]])\n"
    "{\n"
    "    uint w = dstPyr.get_width();\n"
    "    uint h = dstPyr.get_height();\n"
    "    if (gid.x >= w || gid.y >= h) return;\n"
    "\n"
    "    constexpr sampler s(coord::normalized, address::clamp_to_edge, filter::linear);\n"
    "    float2 invSrc = 1.0f / float2(float(srcTex.get_width()), float(srcTex.get_height()));\n"
    "    float2 uv = (float2(gid) + 0.5f) / float2(float(w), float(h));\n"
    "    float2 st = invSrc * 2.0f;\n"
    "\n"
    "    float3 c_tl = srcTex.sample(s, uv + float2(-st.x, -st.y)).rgb;\n"
    "    float3 c_tm = srcTex.sample(s, uv + float2( 0.0f, -st.y)).rgb;\n"
    "    float3 c_tr = srcTex.sample(s, uv + float2( st.x, -st.y)).rgb;\n"
    "    float3 c_ml = srcTex.sample(s, uv + float2(-st.x,  0.0f)).rgb;\n"
    "    float3 c_mc = srcTex.sample(s, uv).rgb;\n"
    "    float3 c_mr = srcTex.sample(s, uv + float2( st.x,  0.0f)).rgb;\n"
    "    float3 c_bl = srcTex.sample(s, uv + float2(-st.x,  st.y)).rgb;\n"
    "    float3 c_bm = srcTex.sample(s, uv + float2( 0.0f,  st.y)).rgb;\n"
    "    float3 c_br = srcTex.sample(s, uv + float2( st.x,  st.y)).rgb;\n"
    "\n"
    "    float tl = qz_luma(c_tl), tm = qz_luma(c_tm), tr = qz_luma(c_tr);\n"
    "    float ml = qz_luma(c_ml), mc = qz_luma(c_mc), mr = qz_luma(c_mr);\n"
    "    float bl = qz_luma(c_bl), bm = qz_luma(c_bm), br = qz_luma(c_br);\n"
    "    float luma = (tl + tr + bl + br + 2.0f * (tm + ml + mr + bm) + 4.0f * mc) * (1.0f / 16.0f);\n"
    "    float gx = ((tr + 2.0f * mr + br) - (tl + 2.0f * ml + bl)) * 0.25f;\n"
    "    float gy = ((bl + 2.0f * bm + br) - (tl + 2.0f * tm + tr)) * 0.25f;\n"
    "    float chroma = (qz_chroma(c_tl) + qz_chroma(c_tr) + qz_chroma(c_bl) + qz_chroma(c_br)\n"
    "                  + 2.0f * (qz_chroma(c_tm) + qz_chroma(c_ml) + qz_chroma(c_mr) + qz_chroma(c_bm))\n"
    "                  + 4.0f * qz_chroma(c_mc)) * (1.0f / 16.0f);\n"
    "    dstPyr.write(float4(luma, gx, gy, chroma), gid);\n"
    "}\n"
    "\n"
    "// 2B. 特征金字塔降采样（L1 -> L2 1/8, L2 -> L3 1/16）\n"
    "kernel void quartz_of_pyr_down(\n"
    "    texture2d<float, access::sample> srcPyr [[texture(0)]],\n"
    "    texture2d<float, access::write>  dstPyr [[texture(1)]],\n"
    "    uint2 gid [[thread_position_in_grid]])\n"
    "{\n"
    "    uint w = dstPyr.get_width();\n"
    "    uint h = dstPyr.get_height();\n"
    "    if (gid.x >= w || gid.y >= h) return;\n"
    "\n"
    "    constexpr sampler s(coord::normalized, address::clamp_to_edge, filter::linear);\n"
    "    float2 invSrc = 1.0f / float2(float(srcPyr.get_width()), float(srcPyr.get_height()));\n"
    "    float2 uv = (float2(gid) + 0.5f) / float2(float(w), float(h));\n"
    "\n"
    "    float4 s_tl = srcPyr.sample(s, uv + float2(-invSrc.x, -invSrc.y));\n"
    "    float4 s_tm = srcPyr.sample(s, uv + float2(     0.0f, -invSrc.y));\n"
    "    float4 s_tr = srcPyr.sample(s, uv + float2( invSrc.x, -invSrc.y));\n"
    "    float4 s_ml = srcPyr.sample(s, uv + float2(-invSrc.x,      0.0f));\n"
    "    float4 s_mc = srcPyr.sample(s, uv);\n"
    "    float4 s_mr = srcPyr.sample(s, uv + float2( invSrc.x,      0.0f));\n"
    "    float4 s_bl = srcPyr.sample(s, uv + float2(-invSrc.x,  invSrc.y));\n"
    "    float4 s_bm = srcPyr.sample(s, uv + float2(     0.0f,  invSrc.y));\n"
    "    float4 s_br = srcPyr.sample(s, uv + float2( invSrc.x,  invSrc.y));\n"
    "\n"
    "    float luma = (s_tl.r + s_tr.r + s_bl.r + s_br.r + 2.0f * (s_tm.r + s_ml.r + s_mr.r + s_bm.r) + 4.0f * s_mc.r) * (1.0f / 16.0f);\n"
    "    float chroma = (s_tl.a + s_tr.a + s_bl.a + s_br.a + 2.0f * (s_tm.a + s_ml.a + s_mr.a + s_bm.a) + 4.0f * s_mc.a) * (1.0f / 16.0f);\n"
    "    float gx = ((s_tr.r + 2.0f * s_mr.r + s_br.r) - (s_tl.r + 2.0f * s_ml.r + s_bl.r)) * 0.25f;\n"
    "    float gy = ((s_bl.r + 2.0f * s_bm.r + s_br.r) - (s_tl.r + 2.0f * s_tm.r + s_tr.r)) * 0.25f;\n"
    "    dstPyr.write(float4(luma, gx, gy, chroma), gid);\n"
    "}\n"
    "\n"
    "static inline float qz_patch_cost(\n"
    "    texture2d<float, access::sample> tgtPyr,\n"
    "    sampler sPoint,\n"
    "    float2 basePos,\n"
    "    float2 offset,\n"
    "    thread const float4 refPatch[9],\n"
    "    float refMeanLuma)\n"
    "{\n"
    "    float4 tgtPatch[9];\n"
    "    float tgtMean = 0.0f;\n"
    "    int idx = 0;\n"
    "    for (int by = -1; by <= 1; ++by) {\n"
    "        for (int bx = -1; bx <= 1; ++bx) {\n"
    "            float4 v = tgtPyr.sample(sPoint, basePos + offset + float2(float(bx), float(by)));\n"
    "            tgtPatch[idx++] = v;\n"
    "            tgtMean += v.x;\n"
    "        }\n"
    "    }\n"
    "    tgtMean *= (1.0f / 9.0f);\n"
    "\n"
    "    // 零均值亮度 ZSAD + 梯度 SAD + 色度 SAD：抗光影曝光闪烁并精准区分 MC 同亮度异色方块\n"
    "    float zsad = 0.0f;\n"
    "    float gsad = 0.0f;\n"
    "    float csad = 0.0f;\n"
    "    for (int i = 0; i < 9; ++i) {\n"
    "        zsad += fabs((refPatch[i].x - refMeanLuma) - (tgtPatch[i].x - tgtMean));\n"
    "        gsad += fabs(refPatch[i].y - tgtPatch[i].y) + fabs(refPatch[i].z - tgtPatch[i].z);\n"
    "        csad += fabs(refPatch[i].w - tgtPatch[i].w);\n"
    "    }\n"
    "    float meanDiff = fabs(refMeanLuma - tgtMean);\n"
    "    return (0.42f * zsad + 1.45f * gsad + 0.70f * meanDiff + 0.65f * csad) * (1.0f / 9.0f);\n"
    "}\n"
    "\n"
    "// 2C. 多尺度金字塔粗到精光流匹配（L3 ±80px -> L2 -> L1 + 抛物线亚像素细化）\n"
    "// 针对 MC 重复 16x16 方块纹理与低纹理天空/水面加入结构能量自适应正则\n"
    "kernel void quartz_of_match_level(\n"
    "    texture2d<float, access::sample> refPyr    [[texture(0)]],\n"
    "    texture2d<float, access::sample> tgtPyr    [[texture(1)]],\n"
    "    texture2d<float, access::sample> priorFlow [[texture(2)]],\n"
    "    texture2d<float, access::write>  outFlow   [[texture(3)]],\n"
    "    constant QuartzScaleParams &p [[buffer(0)]],\n"
    "    uint2 gid [[thread_position_in_grid]])\n"
    "{\n"
    "    uint w = outFlow.get_width();\n"
    "    uint h = outFlow.get_height();\n"
    "    if (gid.x >= w || gid.y >= h) return;\n"
    "\n"
    "    constexpr sampler sPoint(coord::pixel, address::clamp_to_edge, filter::nearest);\n"
    "    float2 basePos = float2(gid) + 0.5f;\n"
    "\n"
    "    float4 refPatch[9];\n"
    "    float refMean = 0.0f;\n"
    "    float refGradEnergy = 0.0f;\n"
    "    int idx = 0;\n"
    "    for (int by = -1; by <= 1; ++by) {\n"
    "        for (int bx = -1; bx <= 1; ++bx) {\n"
    "            float4 v = refPyr.sample(sPoint, basePos + float2(float(bx), float(by)));\n"
    "            refPatch[idx++] = v;\n"
    "            refMean += v.x;\n"
    "            refGradEnergy += fabs(v.y) + fabs(v.z);\n"
    "        }\n"
    "    }\n"
    "    refMean *= (1.0f / 9.0f);\n"
    "    refGradEnergy *= (1.0f / 9.0f);\n"
    "\n"
    "    // 先验流：用粗层级 5 邻域向量中值上采样，避免单个噪点向下传播\n"
    "    float2 priorMv = float2(0.0f);\n"
    "    if (p.hasPrior != 0) {\n"
    "        float2 pCoord = (float2(gid) + 0.5f) * 0.5f;\n"
    "        float2 candP[5];\n"
    "        candP[0] = priorFlow.sample(sPoint, pCoord).xy;\n"
    "        candP[1] = priorFlow.sample(sPoint, pCoord + float2(-1.0f,  0.0f)).xy;\n"
    "        candP[2] = priorFlow.sample(sPoint, pCoord + float2( 1.0f,  0.0f)).xy;\n"
    "        candP[3] = priorFlow.sample(sPoint, pCoord + float2( 0.0f, -1.0f)).xy;\n"
    "        candP[4] = priorFlow.sample(sPoint, pCoord + float2( 0.0f,  1.0f)).xy;\n"
    "        float bestDist = 1e9f;\n"
    "        int bestI = 0;\n"
    "        for (int i = 0; i < 5; ++i) {\n"
    "            float d = 0.0f;\n"
    "            for (int j = 0; j < 5; ++j) {\n"
    "                float2 diff = fabs(candP[i] - candP[j]);\n"
    "                d += diff.x + diff.y;\n"
    "            }\n"
    "            if (d < bestDist) { bestDist = d; bestI = i; }\n"
    "        }\n"
    "        priorMv = candP[bestI] * p.priorScale;\n"
    "    }\n"
    "\n"
    "    // 始终把零位移作为候选基准，确保静态 HUD/静态背景能立刻归零\n"
    "    float zeroCost = qz_patch_cost(tgtPyr, sPoint, basePos, float2(0.0f), refPatch, refMean);\n"
    "    if (zeroCost < 0.0075f) {\n"
    "        outFlow.write(float4(0.0f, 0.0f, 0.0f, 0.0f), gid);\n"
    "        return;\n"
    "    }\n"
    "\n"
    "    // 低纹理区（MC 天空/雾/纯色水面）增强先验约束，消除弱纹理区随机果冻抖动\n"
    "    float flatBoost = mix(2.6f, 1.0f, smoothstep(0.008f, 0.045f, refGradEnergy));\n"
    "    float2 bestMv = float2(0.0f);\n"
    "    float bestCost = zeroCost;\n"
    "    int2 centerOff = int2(round(priorMv));\n"
    "    int rad = clamp(p.searchRadius, 1, 5);\n"
    "\n"
    "    for (int dy = -rad; dy <= rad; ++dy) {\n"
    "        for (int dx = -rad; dx <= rad; ++dx) {\n"
    "            float2 cand = float2(float(centerOff.x + dx), float(centerOff.y + dy));\n"
    "            float c = qz_patch_cost(tgtPyr, sPoint, basePos, cand, refPatch, refMean);\n"
    "            float reg = (p.hasPrior != 0)\n"
    "                ? ((0.0055f * flatBoost) * length(cand - priorMv) + 0.0010f * length(cand))\n"
    "                : ((0.0034f * flatBoost) * length(cand));\n"
    "            if (c + reg < bestCost) {\n"
    "                bestCost = c + reg;\n"
    "                bestMv = cand;\n"
    "            }\n"
    "        }\n"
    "    }\n"
    "\n"
    "    // L1 层级启用抛物线亚像素细化，消除低速平移时的像素阶梯抖动\n"
    "    if (p.flowScale > 1.5f) {\n"
    "        float cC = qz_patch_cost(tgtPyr, sPoint, basePos, bestMv, refPatch, refMean);\n"
    "        float cL = qz_patch_cost(tgtPyr, sPoint, basePos, bestMv + float2(-1.0f,  0.0f), refPatch, refMean);\n"
    "        float cR = qz_patch_cost(tgtPyr, sPoint, basePos, bestMv + float2( 1.0f,  0.0f), refPatch, refMean);\n"
    "        float cU = qz_patch_cost(tgtPyr, sPoint, basePos, bestMv + float2( 0.0f, -1.0f), refPatch, refMean);\n"
    "        float cD = qz_patch_cost(tgtPyr, sPoint, basePos, bestMv + float2( 0.0f,  1.0f), refPatch, refMean);\n"
    "        float denomX = cL + cR - 2.0f * cC;\n"
    "        float denomY = cU + cD - 2.0f * cC;\n"
    "        float subX = (denomX > 1e-4f) ? clamp(0.5f * (cL - cR) / denomX, -0.5f, 0.5f) : 0.0f;\n"
    "        float subY = (denomY > 1e-4f) ? clamp(0.5f * (cU - cD) / denomY, -0.5f, 0.5f) : 0.0f;\n"
    "        bestMv += float2(subX, subY);\n"
    "    }\n"
    "\n"
    "    outFlow.write(float4(bestMv * p.flowScale, 0.0f, 0.0f), gid);\n"
    "}\n"
    "\n"
    "// 2D. 3x3 向量中值滤波 + 联合双边保边平滑 + 前后向一致性(FB)遮挡检测\n"
    "// 彻底消除内部果冻噪点，同时在前景(手持物/树干/UI)边缘保持锐利，不产生拖拽光环\n"
    "kernel void quartz_of_filter_consistency(\n"
    "    texture2d<float, access::sample> prevL1    [[texture(0)]],\n"
    "    texture2d<float, access::sample> currL1    [[texture(1)]],\n"
    "    texture2d<float, access::sample> flowBwdL1 [[texture(2)]],\n"
    "    texture2d<float, access::sample> flowFwdL1 [[texture(3)]],\n"
    "    texture2d<float, access::write>  smoothOut [[texture(4)]],\n"
    "    constant QuartzScaleParams &p [[buffer(0)]],\n"
    "    uint2 gid [[thread_position_in_grid]])\n"
    "{\n"
    "    uint w = smoothOut.get_width();\n"
    "    uint h = smoothOut.get_height();\n"
    "    if (gid.x >= w || gid.y >= h) return;\n"
    "\n"
    "    constexpr sampler sPoint(coord::pixel, address::clamp_to_edge, filter::nearest);\n"
    "    constexpr sampler sLinear(coord::normalized, address::clamp_to_edge, filter::linear);\n"
    "    float2 pos = float2(gid) + 0.5f;\n"
    "\n"
    "    // 静态区域 / HUD 锁定\n"
    "    float4 cFeat = currL1.sample(sPoint, pos);\n"
    "    float4 pFeat = prevL1.sample(sPoint, pos);\n"
    "    float featDiff = fabs(cFeat.x - pFeat.x) + fabs(cFeat.y - pFeat.y) + fabs(cFeat.z - pFeat.z) + fabs(cFeat.w - pFeat.w);\n"
    "    if (featDiff < 0.016f) {\n"
    "        smoothOut.write(float4(0.0f, 0.0f, 1.0f, 0.0f), gid);\n"
    "        return;\n"
    "    }\n"
    "\n"
    "    // Step 1: 3x3 空间向量中值滤波（剔除 MC 重复方块纹理导致的离群错配块，不模糊边界）\n"
    "    float2 mvs[9];\n"
    "    float lumas[9];\n"
    "    float chromas[9];\n"
    "    int idx = 0;\n"
    "    for (int ny = -1; ny <= 1; ++ny) {\n"
    "        for (int nx = -1; nx <= 1; ++nx) {\n"
    "            float2 np = pos + float2(float(nx), float(ny));\n"
    "            mvs[idx] = flowBwdL1.sample(sPoint, np).xy;\n"
    "            float4 pf = currL1.sample(sPoint, np);\n"
    "            lumas[idx] = pf.r;\n"
    "            chromas[idx] = pf.a;\n"
    "            idx++;\n"
    "        }\n"
    "    }\n"
    "    float bestSum = 1e9f;\n"
    "    int medIdx = 4;\n"
    "    for (int i = 0; i < 9; ++i) {\n"
    "        float s = 0.0f;\n"
    "        for (int j = 0; j < 9; ++j) {\n"
    "            float2 d = fabs(mvs[i] - mvs[j]);\n"
    "            s += d.x + d.y;\n"
    "        }\n"
    "        if (s < bestSum) { bestSum = s; medIdx = i; }\n"
    "    }\n"
    "    float2 mvMed = mvs[medIdx];\n"
    "    float cLuma = lumas[4];\n"
    "    float cChroma = chromas[4];\n"
    "\n"
    "    // Step 2: 13-tap (3x3 + 5x5 轴向扩展) 亮度+色度联合双边保边滤波（根除重复方块纹理果冻扭曲）\n"
    "    float smth = clamp(p.flowSmoothness, 0.0f, 1.0f);\n"
    "    float edgeK = mix(18.0f, 8.5f, smth);\n"
    "    float mvK = mix(0.28f, 0.11f, smth);\n"
    "    float2 mvSum = float2(0.0f);\n"
    "    float wSum = 0.0f;\n"
    "    for (int i = 0; i < 9; ++i) {\n"
    "        float dl = fabs(lumas[i] - cLuma) + 0.85f * fabs(chromas[i] - cChroma);\n"
    "        float dm = length(mvs[i] - mvMed);\n"
    "        float wt = exp(-dl * edgeK) * exp(-dm * mvK);\n"
    "        mvSum += mvs[i] * wt;\n"
    "        wSum += wt;\n"
    "    }\n"
    "    // 4 个 5x5 轴向远距采样：在大面积重复方块（草地/石头/树叶）上进一步拉平局部抖动\n"
    "    const float2 ringOff[4] = { float2(-2.0f, 0.0f), float2(2.0f, 0.0f), float2(0.0f, -2.0f), float2(0.0f, 2.0f) };\n"
    "    float ringW = 0.35f + 0.55f * smth;\n"
    "    for (int r = 0; r < 4; ++r) {\n"
    "        float2 rp = pos + ringOff[r];\n"
    "        float2 rmv = flowBwdL1.sample(sPoint, rp).xy;\n"
    "        float4 rpf = currL1.sample(sPoint, rp);\n"
    "        float dl = fabs(rpf.r - cLuma) + 0.85f * fabs(rpf.a - cChroma);\n"
    "        float dm = length(rmv - mvMed);\n"
    "        float wt = ringW * exp(-dl * edgeK) * exp(-dm * mvK);\n"
    "        mvSum += rmv * wt;\n"
    "        wSum += wt;\n"
    "    }\n"
    "    float2 mvSmooth = (wSum > 1e-4f) ? (mvSum / wSum) : mvMed;\n"
    "    // 单帧最大位移上限钳制（防快速甩视角或错配光流撕裂画面）\n"
    "    float maxM = max(p.maxMotionPx, 16.0f);\n"
    "    float mvLen = length(mvSmooth);\n"
    "    if (mvLen > maxM) {\n"
    "        mvSmooth *= (maxM / mvLen);\n"
    "    }\n"
    "\n"
    "    // Step 3: 前后向光流一致性 + 局部光流方差（防果冻核心度量）\n"
    "    float2 invOut = 1.0f / p.outputSize;\n"
    "    float2 uv = pos / float2(float(w), float(h));\n"
    "    float2 uvPrev = uv + mvSmooth * invOut;\n"
    "    float conf = 0.0f;\n"
    "    float div = (length(mvs[5] - mvs[3]) + length(mvs[7] - mvs[1])) * 0.25f;\n"
    "    float maxStep = max(max(length(mvs[5] - mvSmooth), length(mvs[3] - mvSmooth)),\n"
    "                        max(length(mvs[7] - mvSmooth), length(mvs[1] - mvSmooth)));\n"
    "    float flowVar = div * 0.6f + maxStep * 0.4f;\n"
    "    if (uvPrev.x >= 0.0f && uvPrev.x <= 1.0f && uvPrev.y >= 0.0f && uvPrev.y <= 1.0f) {\n"
    "        float2 mvFwd = flowFwdL1.sample(sLinear, uvPrev).xy;\n"
    "        float fbErr = length(mvSmooth + mvFwd);\n"
    "        float aj = clamp(p.antiJelly, 0.0f, 1.0f);\n"
    "        float errMetric = fbErr + div * mix(0.18f, 0.48f, aj) + maxStep * mix(0.06f, 0.22f, aj);\n"
    "        float hiCut = mix(6.2f, 3.4f, aj);\n"
    "        float loCut = mix(1.5f, 0.7f, aj);\n"
    "        conf = 1.0f - clamp(smoothstep(loCut, hiCut, errMetric), 0.0f, 1.0f);\n"
    "    }\n"
    "    smoothOut.write(float4(mvSmooth.x, mvSmooth.y, conf, flowVar), gid);\n"
    "}\n"
    "\n"
    "// 3. 中点重投影光流上采样 + 双向 Warp + 双向一致性单侧遮挡优选（消除方块边缘 30Hz 抖动）\n"
    "kernel void quartz_fg_warp_blend(\n"
    "    texture2d<float, access::sample> prevTex    [[texture(0)]],\n"
    "    texture2d<float, access::sample> currTex    [[texture(1)]],\n"
    "    texture2d<float, access::sample> currL1     [[texture(2)]],\n"
    "    texture2d<float, access::sample> flowTex    [[texture(3)]],\n"
    "    texture2d<float, access::write>  dstTex     [[texture(4)]],\n"
    "    texture2d<float, access::sample> fwdFlowTex [[texture(5)]],\n"
    "    constant QuartzScaleParams &p [[buffer(0)]],\n"
    "    uint2 gid [[thread_position_in_grid]])\n"
    "{\n"
    "    uint w = dstTex.get_width();\n"
    "    uint h = dstTex.get_height();\n"
    "    if (gid.x >= w || gid.y >= h) return;\n"
    "\n"
    "    constexpr sampler sLinear(coord::normalized, address::clamp_to_edge, filter::linear);\n"
    "    constexpr sampler sPoint(coord::pixel, address::clamp_to_edge, filter::nearest);\n"
    "    float2 invDim = 1.0f / float2(float(w), float(h));\n"
    "    float2 uv = (float2(gid) + 0.5f) * invDim;\n"
    "\n"
    "    float3 cOrigCurr = currTex.sample(sLinear, uv).rgb;\n"
    "    float3 cOrigPrev = prevTex.sample(sLinear, uv).rgb;\n"
    "\n"
    "    // 5 点十字全分辨率静态 HUD 保护（准星/快捷栏/文字零果冻零重影）\n"
    "    float3 cL = currTex.sample(sLinear, uv + float2(-invDim.x, 0.0f)).rgb;\n"
    "    float3 cR = currTex.sample(sLinear, uv + float2( invDim.x, 0.0f)).rgb;\n"
    "    float3 cU = currTex.sample(sLinear, uv + float2(0.0f, -invDim.y)).rgb;\n"
    "    float3 cD = currTex.sample(sLinear, uv + float2(0.0f,  invDim.y)).rgb;\n"
    "    float3 pL = prevTex.sample(sLinear, uv + float2(-invDim.x, 0.0f)).rgb;\n"
    "    float3 pR = prevTex.sample(sLinear, uv + float2( invDim.x, 0.0f)).rgb;\n"
    "    float3 pU = prevTex.sample(sLinear, uv + float2(0.0f, -invDim.y)).rgb;\n"
    "    float3 pD = prevTex.sample(sLinear, uv + float2(0.0f,  invDim.y)).rgb;\n"
    "    float maxStaticDiff = max(length(cOrigCurr - cOrigPrev),\n"
    "                              max(max(length(cL - pL), length(cR - pR)),\n"
    "                                  max(length(cU - pU), length(cD - pD))));\n"
    "    float hudProt = clamp(p.hudProtection, 0.0f, 1.0f);\n"
    "    float staticThresh = mix(0.008f, 0.036f, hudProt);\n"
    "    if (maxStaticDiff < staticThresh) {\n"
    "        dstTex.write(float4(cOrigCurr, 1.0f), gid);\n"
    "        return;\n"
    "    }\n"
    "\n"
    "    // MC 中心反色准星保护：准星随背景反色变化导致静态检测失效，直接锁定中心高对比十字像素防重影\n"
    "    float2 fromCenter = fabs(float2(gid) + 0.5f - float2(float(w), float(h)) * 0.5f);\n"
    "    float crosshairRadius = max(10.0f, float(h) * mix(0.008f, 0.016f, hudProt));\n"
    "    float lumaOrig = qz_luma(cOrigCurr);\n"
    "    if (hudProt > 0.05f && fromCenter.x <= crosshairRadius && fromCenter.y <= crosshairRadius) {\n"
    "        float lNbrAvg = 0.25f * (qz_luma(cL) + qz_luma(cR) + qz_luma(cU) + qz_luma(cD));\n"
    "        if (fabs(lumaOrig - lNbrAvg) > mix(0.18f, 0.07f, hudProt)) {\n"
    "            dstTex.write(float4(cOrigCurr, 1.0f), gid);\n"
    "            return;\n"
    "        }\n"
    "    }\n"
    "\n"
    "    float a = clamp(p.alpha, 0.0f, 1.0f);\n"
    "\n"
    "    // Step 1: 中点光流重投影 —— 将 t=1.0 的后向光流与 t=0.0 的前向光流投影对齐到 t=a 中间帧几何位置\n"
    "    // 避免把方块边缘钉死在 t=1.0 造成 30Hz 来回跳动\n"
    "    float4 flSeed = flowTex.sample(sLinear, uv);\n"
    "    float2 mvSeed = flSeed.xy;\n"
    "    float2 uvCurrMid = clamp(uv - mvSeed * (1.0f - a) * invDim, float2(0.0f), float2(1.0f));\n"
    "    float2 uvPrevMid = clamp(uv + mvSeed * a * invDim, float2(0.0f), float2(1.0f));\n"
    "\n"
    "    // 在重投影后的 t=1.0 坐标处做 4-tap 亮度+色度联合双边上采样（与 currL1 同空间对齐，不引入相位错位）\n"
    "    float3 cRefCurr = currTex.sample(sLinear, uvCurrMid).rgb;\n"
    "    float lumaRef = qz_luma(cRefCurr);\n"
    "    float chromaRef = qz_chroma(cRefCurr);\n"
    "    float2 fSize = float2(float(flowTex.get_width()), float(flowTex.get_height()));\n"
    "    float2 fCoord = uvCurrMid * fSize - 0.5f;\n"
    "    float2 fBase = floor(fCoord);\n"
    "    float2 fFrac = fCoord - fBase;\n"
    "\n"
    "    float2 mvBwd = float2(0.0f);\n"
    "    float conf = 0.0f;\n"
    "    float wTot = 0.0f;\n"
    "    for (int oy = 0; oy <= 1; ++oy) {\n"
    "        for (int ox = 0; ox <= 1; ++ox) {\n"
    "            float2 tap = fBase + float2(float(ox) + 0.5f, float(oy) + 0.5f);\n"
    "            float4 fl = flowTex.sample(sPoint, tap);\n"
    "            float4 feat1 = currL1.sample(sPoint, tap);\n"
    "            float bil = ((ox == 0) ? (1.0f - fFrac.x) : fFrac.x) *\n"
    "                        ((oy == 0) ? (1.0f - fFrac.y) : fFrac.y);\n"
    "            float edgeW = exp(-(fabs(lumaRef - feat1.r) * 16.0f + fabs(chromaRef - feat1.a) * 12.0f));\n"
    "            float wt = bil * edgeW * (0.20f + fl.z) + 1e-5f;\n"
    "            mvBwd += fl.xy * wt;\n"
    "            conf += fl.z * wt;\n"
    "            wTot += wt;\n"
    "        }\n"
    "    }\n"
    "    mvBwd /= wTot;\n"
    "    conf /= wTot;\n"
    "\n"
    "    // 结合已平滑过滤的 t=0.0 前向光流，防止单侧未过滤噪点引发果冻撕裂\n"
    "    float4 fwdSample = fwdFlowTex.sample(sLinear, uvPrevMid);\n"
    "    float2 mvFromFwd = -fwdSample.xy;\n"
    "    float fwdConf = fwdSample.z;\n"
    "    float totalConf = max(conf, fwdConf);\n"
    "    float bwdShare = (conf + 1e-4f) / (conf + fwdConf + 2e-4f);\n"
    "    float2 mvPx = mix(mvFromFwd, mvBwd, bwdShare);\n"
    "    float maxM = max(p.maxMotionPx, 16.0f);\n"
    "    float mvLen = length(mvPx);\n"
    "    if (mvLen > maxM) {\n"
    "        mvPx *= (maxM / mvLen);\n"
    "    }\n"
    "\n"
    "    // 防果冻阻尼：当局部光流方差大（树叶/水波/手持物边缘）或双向一致性低时平滑收敛位移，杜绝橡皮布拉扯\n"
    "    float aj = clamp(p.antiJelly, 0.0f, 1.0f);\n"
    "    float flowVar = max(flSeed.w, fwdSample.w);\n"
    "    float jellyRisk = clamp(smoothstep(1.2f, 5.5f, flowVar), 0.0f, 1.0f);\n"
    "    float confGate = smoothstep(0.08f, 0.48f, totalConf);\n"
    "    float warpDamp = mix(1.0f, confGate * (1.0f - 0.55f * jellyRisk), aj);\n"
    "    float2 mvUv = (mvPx * warpDamp) * invDim;\n"
    "\n"
    "    float2 rawPrev = uv + mvUv * a;\n"
    "    float2 rawCurr = uv - mvUv * (1.0f - a);\n"
    "    bool oobPrev = (rawPrev.x < 0.0f || rawPrev.x > 1.0f || rawPrev.y < 0.0f || rawPrev.y > 1.0f);\n"
    "    bool oobCurr = (rawCurr.x < 0.0f || rawCurr.x > 1.0f || rawCurr.y < 0.0f || rawCurr.y > 1.0f);\n"
    "\n"
    "    float2 clampedPrev = clamp(rawPrev, float2(0.0f), float2(1.0f));\n"
    "    float2 clampedCurr = clamp(rawCurr, float2(0.0f), float2(1.0f));\n"
    "    float3 cPrev = prevTex.sample(sLinear, clampedPrev).rgb;\n"
    "    float3 cCurr = currTex.sample(sLinear, clampedCurr).rgb;\n"
    "\n"
    "    float3 blended;\n"
    "    if (oobPrev && !oobCurr) {\n"
    "        blended = cCurr;\n"
    "    } else if (oobCurr && !oobPrev) {\n"
    "        blended = cPrev;\n"
    "    } else {\n"
    "        blended = mix(cPrev, cCurr, a);\n"
    "    }\n"
    "\n"
    "    // 双向一致性单侧遮挡优选\n"
    "    float colorDiff = length(cPrev - cCurr);\n"
    "    float thresh = clamp(p.disoccThreshold, 0.08f, 0.40f);\n"
    "    float photoDisocc = clamp(smoothstep(thresh * 0.45f, thresh * 1.15f, colorDiff), 0.0f, 1.0f);\n"
    "    if (!oobPrev && !oobCurr && photoDisocc > 0.05f) {\n"
    "        float2 flAtCurr = flowTex.sample(sLinear, clampedCurr).xy;\n"
    "        float2 flAtPrev = -fwdFlowTex.sample(sLinear, clampedPrev).xy;\n"
    "        float errCurr = length(flAtCurr - mvPx);\n"
    "        float errPrev = length(flAtPrev - mvPx);\n"
    "        float sideW = clamp(0.5f + (errPrev - errCurr) * 0.25f, 0.0f, 1.0f);\n"
    "        float3 singleSided = mix(cPrev, cCurr, sideW);\n"
    "        blended = mix(blended, singleSided, photoDisocc);\n"
    "    }\n"
    "\n"
    "    // 低置信度/高方差区平滑回退到无畸变混合或真实帧，彻底消灭边缘果冻拖尾\n"
    "    float unstableW = (1.0f - confGate) * max(photoDisocc, jellyRisk * 0.75f);\n"
    "    float sceneCut = clamp(unstableW * mix(0.55f, 1.0f, aj), 0.0f, 1.0f);\n"
    "    float3 outRgb = mix(blended, cOrigCurr, sceneCut);\n"
    "\n"
    "    // 防果冻双帧邻域颜色包络软钳制：阻止错位光流拉出不属于当前/上一帧邻域的虚假拉伸条纹\n"
    "    if (aj > 0.02f) {\n"
    "        float3 envMin = min(min(cOrigCurr, cOrigPrev), min(min(cL, cR), min(cU, cD)));\n"
    "        envMin = min(envMin, min(min(pL, pR), min(pU, pD)));\n"
    "        float3 envMax = max(max(cOrigCurr, cOrigPrev), max(max(cL, cR), max(cU, cD)));\n"
    "        envMax = max(envMax, max(max(pL, pR), max(pU, pD)));\n"
    "        float margin = mix(0.16f, 0.025f, aj);\n"
    "        float3 clampedOut = clamp(outRgb, envMin - margin, envMax + margin);\n"
    "        outRgb = mix(outRgb, clampedOut, aj * 0.85f);\n"
    "    }\n"
    "    dstTex.write(float4(clamp(outRgb, 0.0f, 1.0f), 1.0f), gid);\n"
    "}\n";

typedef struct {
    float inputSize[2];
    float outputSize[2];
    float sharpness;
    float alpha;
    float disoccThreshold;
    int32_t searchRadius;
    int32_t hasPrior;
    float priorScale;
    float flowScale;
    float antiJelly;
    float flowSmoothness;
    float hudProtection;
    float maxMotionPx;
    int32_t rcasDenoise;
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
    id<MTLComputePipelineState> _pyrBasePipe;
    id<MTLComputePipelineState> _pyrDownPipe;
    id<MTLComputePipelineState> _matchFlowPipe;
    id<MTLComputePipelineState> _filterFlowPipe;
    id<MTLComputePipelineState> _warpPipe;
    BOOL _pipelinesBuilt;

#if QUARTZ_HAS_METALFX_HEADER
    id _spatialScaler; // id<MTLFXSpatialScaler> (iOS 16+)
#endif
    CGSize _scalerInSize;
    CGSize _scalerOutSize;
    MTLPixelFormat _scalerInFormat;
    MTLPixelFormat _scalerOutFormat;
    NSInteger _scalerColorMode;

    // 帧生成 3 槽位原生分辨率环形缓存（零额外拷贝 + 异步补呈安全）
    NSMutableArray<id<MTLTexture>> *_nativeRing;
    NSUInteger _nativeRingCursor;
    NSInteger _prevRingIdx;
    NSMutableArray<id<MTLTexture>> *_pyrL1Ring;
    NSMutableArray<id<MTLTexture>> *_pyrL2Ring;
    NSMutableArray<id<MTLTexture>> *_pyrL3Ring;
    BOOL _pyrValid[3];
    id<MTLTexture> _flowL3Bwd;
    id<MTLTexture> _flowL3Fwd;
    id<MTLTexture> _flowL2Bwd;
    id<MTLTexture> _flowL2Fwd;
    id<MTLTexture> _flowL1Bwd;
    id<MTLTexture> _flowL1Fwd;
    id<MTLTexture> _flowSmoothTex;
    id<MTLTexture> _flowFwdSmoothTex;
    id<MTLCommandQueue> _fgCmdQueue;
    id<MTLEvent> _fgEvent;
    uint64_t _fgEventVal;
    NSInteger _displayMaxHz;
    dispatch_queue_t _fgPresentQueue;
    _Atomic uint64_t _fgGeneration;
    _Atomic uint64_t _fgRealDoneEvVal;
    _Atomic uint64_t _fgCb2InFlightSinceNs;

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
    void (*origCommit)(id, SEL);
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

static void quartz_swizzled_commit(id self, SEL _cmd) {
    // iOS forbids submitting any Metal command buffer while backgrounded
    // (kIOGPUCommandBufferCallbackErrorBackgroundExecutionNotPermitted -> MoltenVK VK_ERROR_DEVICE_LOST).
    // Park non-main render threads cleanly until foreground return before committing.
    if (quartz_ios_is_in_background() && ![NSThread isMainThread]) {
        quartz_ios_wait_for_foreground();
    }
    const QuartzCmdBufHookEntry *e = quartz_find_hook_entry(self);
    if (e && e->origCommit) {
        e->origCommit(self, _cmd);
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
    Method m4 = class_getInstanceMethod(cls, @selector(commit));
    if (m4) {
        IMP cur = method_getImplementation(m4);
        if (cur != (IMP)quartz_swizzled_commit) {
            entry.origCommit = (void (*)(id, SEL))method_setImplementation(m4, (IMP)quartz_swizzled_commit);
        }
    }
    if (entry.origPresent || entry.origPresentAtTime || entry.origPresentAfterMin || entry.origCommit) {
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

// Global single shared HUD label & active layer owner: prevents two overlapping
// MetalFX status bars when both the pre-JLI QuartzGameView and SDL_uikitmetalview
// instantiate a QuartzMetalFXLayer simultaneously.
static UILabel *gQuartzSharedOverlayLabel = nil;
static __weak QuartzMetalFXLayer *gQuartzActiveOverlayLayer = nil;

@implementation QuartzMetalFXLayer

- (instancetype)init {
    self = [super init];
    if (self) {
        _quartzRenderScale = 1.0;
        _quartzNativeContentsScale = 1.0;
        _quartzSharpness = 0.5f;
        _quartzFrameGenMinFps = 30;
        _quartzColorProcessingMode = 0;
        _quartzRcasDenoise = YES;
        _quartzFgAntiJelly = 0.70f;
        _quartzFgFlowSmoothness = 0.65f;
        _quartzFgDisoccThreshold = 0.18f;
        _quartzFgHudProtection = 0.65f;
        _quartzFgMaxMotionPx = 48.0f;
        _scalerColorMode = -1;
        _emaDtSecs = 1.0 / 60.0;
        _offscreenPool = [NSMutableArray arrayWithCapacity:3];
        _nativeRing = [NSMutableArray arrayWithCapacity:3];
        _pyrL1Ring = [NSMutableArray arrayWithCapacity:3];
        _pyrL2Ring = [NSMutableArray arrayWithCapacity:3];
        _pyrL3Ring = [NSMutableArray arrayWithCapacity:3];
        _prevRingIdx = -1;
    _pyrValid[0] = NO;
    _pyrValid[1] = NO;
    _pyrValid[2] = NO;
        _displayMaxHz = [NSThread isMainThread] ? [UIScreen mainScreen].maximumFramesPerSecond : 60;
        if (_displayMaxHz < 60) _displayMaxHz = 60;
        _fgPresentQueue = dispatch_queue_create("com.quartz.metalfx.fgpresent", DISPATCH_QUEUE_SERIAL);
        atomic_init(&_fgGeneration, 0);
        atomic_init(&_fgRealDoneEvVal, 0);
        atomic_init(&_fgCb2InFlightSinceNs, 0);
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
    __weak QuartzMetalFXLayer *weakSelf = self;
    dispatch_async(dispatch_get_main_queue(), ^{
        QuartzMetalFXLayer *strongSelf = weakSelf;
        if (gQuartzActiveOverlayLayer == nil || gQuartzActiveOverlayLayer == strongSelf) {
            if (gQuartzSharedOverlayLabel) {
                [gQuartzSharedOverlayLabel removeFromSuperview];
                gQuartzSharedOverlayLabel = nil;
            }
            if (gQuartzActiveOverlayLayer == strongSelf) {
                gQuartzActiveOverlayLayer = nil;
            }
        }
    });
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
    // Only the actively presenting layer owns the shared HUD label; idle/pre-JLI
    // layers must never spawn or overwrite a second status bar.
    QuartzMetalFXLayer *owner = gQuartzActiveOverlayLayer;
    if (owner != nil && owner != self) {
        return;
    }
    if (owner == nil && atomic_load(&_statNativeFrames) == 0) {
        return;
    }
    NSInteger hz = [UIScreen mainScreen].maximumFramesPerSecond;
    if (hz >= 60) _displayMaxHz = hz;

    UIWindow *win = quartz_find_key_window();
    if (!win) return;

    if (!gQuartzSharedOverlayLabel) {
        UILabel *lbl = [[UILabel alloc] initWithFrame:CGRectZero];
        lbl.numberOfLines = 2;
        lbl.textAlignment = NSTextAlignmentLeft;
        lbl.font = [UIFont monospacedSystemFontOfSize:11.0 weight:UIFontWeightSemibold];
        lbl.textColor = [UIColor colorWithRed:0.86 green:0.98 blue:0.90 alpha:0.96];
        lbl.backgroundColor = [UIColor colorWithWhite:0.05 alpha:0.72];
        lbl.layer.cornerRadius = 8.0;
        lbl.layer.masksToBounds = YES;
        lbl.layer.borderWidth = 0.75;
        lbl.layer.borderColor = [UIColor colorWithRed:0.35 green:0.88 blue:0.65 alpha:0.45].CGColor;
        lbl.layer.zPosition = 9999.0;
        lbl.userInteractionEnabled = NO;
        gQuartzSharedOverlayLabel = lbl;
    }
    UILabel *overlayLabel = gQuartzSharedOverlayLabel;
    if (overlayLabel.superview != win) {
        [overlayLabel removeFromSuperview];
        [win addSubview:overlayLabel];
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
    overlayLabel.text = [NSString stringWithFormat:@"%@\n%@", line1, line2];

    CGSize fit = [overlayLabel sizeThatFits:CGSizeMake(win.bounds.size.width - 32.0, 60.0)];
    CGFloat w = ceil(fit.width) + 20.0;
    CGFloat h = ceil(fit.height) + 10.0;
    CGFloat topInset = win.safeAreaInsets.top;
    CGFloat leftInset = win.safeAreaInsets.left;
    CGFloat x = MAX(leftInset + 12.0, 14.0);
    CGFloat y = MAX(topInset + 56.0, 60.0);
    overlayLabel.frame = CGRectMake(x, y, w, h);
    [win bringSubviewToFront:overlayLabel];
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

    const char *cmStr = getenv("QUARTZ_METALFX_COLOR_MODE");
    NSInteger colorMode = 0;
    if (cmStr) {
        if (strcasecmp(cmStr, "linear") == 0) colorMode = 1;
        else if (strcasecmp(cmStr, "hdr") == 0) colorMode = 2;
    }
    const char *denoiseStr = getenv("QUARTZ_FSR_RCAS_DENOISE");
    BOOL rcasDenoise = (denoiseStr == NULL || (strcmp(denoiseStr, "0") != 0 && strcasecmp(denoiseStr, "false") != 0));

    const char *ajStr = getenv("QUARTZ_FG_ANTI_JELLY");
    float antiJelly = (ajStr && ajStr[0]) ? strtof(ajStr, NULL) : 0.70f;
    if (antiJelly < 0.0f) antiJelly = 0.0f;
    if (antiJelly > 1.0f) antiJelly = 1.0f;

    const char *fsStr = getenv("QUARTZ_FG_FLOW_SMOOTHNESS");
    float flowSmooth = (fsStr && fsStr[0]) ? strtof(fsStr, NULL) : 0.65f;
    if (flowSmooth < 0.0f) flowSmooth = 0.0f;
    if (flowSmooth > 1.0f) flowSmooth = 1.0f;

    const char *dtStr = getenv("QUARTZ_FG_DISOCC_THRESHOLD");
    float disoccTh = (dtStr && dtStr[0]) ? strtof(dtStr, NULL) : 0.18f;
    if (disoccTh < 0.08f) disoccTh = 0.08f;
    if (disoccTh > 0.40f) disoccTh = 0.40f;

    const char *hpStr = getenv("QUARTZ_FG_HUD_PROTECTION");
    float hudProt = (hpStr && hpStr[0]) ? strtof(hpStr, NULL) : 0.65f;
    if (hudProt < 0.0f) hudProt = 0.0f;
    if (hudProt > 1.0f) hudProt = 1.0f;

    const char *mmStr = getenv("QUARTZ_FG_MAX_MOTION_PX");
    float maxMotion = (mmStr && mmStr[0]) ? strtof(mmStr, NULL) : 48.0f;
    if (maxMotion < 16.0f) maxMotion = 16.0f;
    if (maxMotion > 96.0f) maxMotion = 96.0f;

    self.quartzUpscaleEnabled = active;
    self.quartzRenderScale = active ? scale : 1.0;
    self.quartzSharpness = sharp;
    self.quartzFrameGenEnabled = fg;
    self.quartzFrameGenMinFps = minFps;
    self.quartzOverlayEnabled = overlay;
    self.quartzColorProcessingMode = colorMode;
    self.quartzRcasDenoise = rcasDenoise;
    self.quartzFgAntiJelly = antiJelly;
    self.quartzFgFlowSmoothness = flowSmooth;
    self.quartzFgDisoccThreshold = disoccTh;
    self.quartzFgHudProtection = hudProt;
    self.quartzFgMaxMotionPx = maxMotion;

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
    atomic_store(&_fgRealDoneEvVal, 0);
    atomic_store(&_fgCb2InFlightSinceNs, 0);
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
        BOOL changed = (fabs(_quartzNativeDrawableSize.width - nativeSize.width) > 1.0 ||
                        fabs(_quartzNativeDrawableSize.height - nativeSize.height) > 1.0);
        _quartzNativeDrawableSize = nativeSize;
        [super setDrawableSize:nativeSize];
        if (changed) {
            [self quartzResetUpscaleHistory];
        }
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

    id<MTLFunction> fPyrBase = [lib newFunctionWithName:@"quartz_of_pyr_base"];
    if (fPyrBase) _pyrBasePipe = [device newComputePipelineStateWithFunction:fPyrBase error:&err];

    id<MTLFunction> fPyrDown = [lib newFunctionWithName:@"quartz_of_pyr_down"];
    if (fPyrDown) _pyrDownPipe = [device newComputePipelineStateWithFunction:fPyrDown error:&err];

    id<MTLFunction> fMatch = [lib newFunctionWithName:@"quartz_of_match_level"];
    if (fMatch) _matchFlowPipe = [device newComputePipelineStateWithFunction:fMatch error:&err];

    id<MTLFunction> fFilter = [lib newFunctionWithName:@"quartz_of_filter_consistency"];
    if (fFilter) _filterFlowPipe = [device newComputePipelineStateWithFunction:fFilter error:&err];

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
            _scalerOutFormat == outFmt &&
            _scalerColorMode == self.quartzColorProcessingMode) {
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
        if (self.quartzColorProcessingMode == 1) {
            d.colorProcessingMode = MTLFXSpatialScalerColorProcessingModeLinear;
        } else if (self.quartzColorProcessingMode == 2) {
            d.colorProcessingMode = MTLFXSpatialScalerColorProcessingModeHDR;
        } else {
            d.colorProcessingMode = MTLFXSpatialScalerColorProcessingModePerceptual;
        }
        _spatialScaler = [d newSpatialScalerWithDevice:device];
        _scalerInSize = inSz;
        _scalerOutSize = outSz;
        _scalerInFormat = inFmt;
        _scalerOutFormat = outFmt;
        _scalerColorMode = self.quartzColorProcessingMode;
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

    [_pyrL1Ring removeAllObjects];
    [_pyrL2Ring removeAllObjects];
    [_pyrL3Ring removeAllObjects];

    NSUInteger w1 = MAX(w / 4, (NSUInteger)1), h1 = MAX(h / 4, (NSUInteger)1);
    NSUInteger w2 = MAX(w1 / 2, (NSUInteger)1), h2 = MAX(h1 / 2, (NSUInteger)1);
    NSUInteger w3 = MAX(w2 / 2, (NSUInteger)1), h3 = MAX(h2 / 2, (NSUInteger)1);

    MTLTextureDescriptor *p1Desc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA16Float width:w1 height:h1 mipmapped:NO];
    p1Desc.usage = MTLTextureUsageShaderRead | MTLTextureUsageShaderWrite;
    p1Desc.storageMode = MTLStorageModePrivate;
    MTLTextureDescriptor *p2Desc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA16Float width:w2 height:h2 mipmapped:NO];
    p2Desc.usage = MTLTextureUsageShaderRead | MTLTextureUsageShaderWrite;
    p2Desc.storageMode = MTLStorageModePrivate;
    MTLTextureDescriptor *p3Desc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA16Float width:w3 height:h3 mipmapped:NO];
    p3Desc.usage = MTLTextureUsageShaderRead | MTLTextureUsageShaderWrite;
    p3Desc.storageMode = MTLStorageModePrivate;
    for (int i = 0; i < 3; ++i) {
        id<MTLTexture> t1 = [device newTextureWithDescriptor:p1Desc];
        id<MTLTexture> t2 = [device newTextureWithDescriptor:p2Desc];
        id<MTLTexture> t3 = [device newTextureWithDescriptor:p3Desc];
        if (t1) [_pyrL1Ring addObject:t1];
        if (t2) [_pyrL2Ring addObject:t2];
        if (t3) [_pyrL3Ring addObject:t3];
    }

    MTLTextureDescriptor *f1Desc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRG16Float width:w1 height:h1 mipmapped:NO];
    f1Desc.usage = MTLTextureUsageShaderRead | MTLTextureUsageShaderWrite;
    f1Desc.storageMode = MTLStorageModePrivate;
    MTLTextureDescriptor *f2Desc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRG16Float width:w2 height:h2 mipmapped:NO];
    f2Desc.usage = MTLTextureUsageShaderRead | MTLTextureUsageShaderWrite;
    f2Desc.storageMode = MTLStorageModePrivate;
    MTLTextureDescriptor *f3Desc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRG16Float width:w3 height:h3 mipmapped:NO];
    f3Desc.usage = MTLTextureUsageShaderRead | MTLTextureUsageShaderWrite;
    f3Desc.storageMode = MTLStorageModePrivate;

    _flowL3Bwd = [device newTextureWithDescriptor:f3Desc];
    _flowL3Fwd = [device newTextureWithDescriptor:f3Desc];
    _flowL2Bwd = [device newTextureWithDescriptor:f2Desc];
    _flowL2Fwd = [device newTextureWithDescriptor:f2Desc];
    _flowL1Bwd = [device newTextureWithDescriptor:f1Desc];
    _flowL1Fwd = [device newTextureWithDescriptor:f1Desc];

    MTLTextureDescriptor *fsDesc = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatRGBA16Float width:w1 height:h1 mipmapped:NO];
    fsDesc.usage = MTLTextureUsageShaderRead | MTLTextureUsageShaderWrite;
    fsDesc.storageMode = MTLStorageModePrivate;
    _flowSmoothTex = [device newTextureWithDescriptor:fsDesc];
    _flowFwdSmoothTex = [device newTextureWithDescriptor:fsDesc];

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
    BOOL inBg = quartz_ios_is_in_background() != 0;
    if (inBg && ![NSThread isMainThread]) {
        // Park render thread cleanly while backgrounded so MoltenVK/GL4ES does not
        // submit forbidden background Metal work (prevents VK_ERROR_DEVICE_LOST).
        quartz_ios_wait_for_foreground();
        inBg = quartz_ios_is_in_background() != 0;
    }
    if (inBg) {
        usleep(33000);
    } else if (![self quartzNeedsProxy]) {
        return [super nextDrawable];
    }
    id<MTLDevice> device = self.device ?: MTLCreateSystemDefaultDevice();
    if (!device) {
        return inBg ? nil : [super nextDrawable];
    }
    CGSize scaled = [self drawableSize];
    if (scaled.width < 64 || scaled.height < 64) {
        if (!inBg) return [super nextDrawable];
        scaled = CGSizeMake(MAX(scaled.width, 64.0), MAX(scaled.height, 64.0));
    }
    if (self.framebufferOnly) {
        [super setFramebufferOnly:NO];
    }
    MTLPixelFormat fmt = self.pixelFormat != MTLPixelFormatInvalid ? self.pixelFormat : MTLPixelFormatBGRA8Unorm;
    [self quartzEnsureOffscreenPool:device size:scaled format:fmt];
    if (_offscreenPool.count == 0) {
        return inBg ? nil : [super nextDrawable];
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
    if (quartz_ios_is_in_background()) {
        [self quartzResetUpscaleHistory];
        return;
    }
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

- (void)quartzEncodeBuildPyramidForSlot:(NSUInteger)slot
                                fromTex:(id<MTLTexture>)srcTex
                              onEncoder:(id<MTLComputeCommandEncoder>)enc {
    if (slot >= 3 || _pyrL1Ring.count < 3 || _pyrL2Ring.count < 3 || _pyrL3Ring.count < 3) return;
    if (!_pyrBasePipe || !_pyrDownPipe || !srcTex || !enc) return;
    id<MTLTexture> l1 = _pyrL1Ring[slot];
    id<MTLTexture> l2 = _pyrL2Ring[slot];
    id<MTLTexture> l3 = _pyrL3Ring[slot];
    MTLSize tg = MTLSizeMake(8, 8, 1);

    [enc setComputePipelineState:_pyrBasePipe];
    [enc setTexture:srcTex atIndex:0];
    [enc setTexture:l1 atIndex:1];
    [enc dispatchThreadgroups:MTLSizeMake((l1.width + 7) / 8, (l1.height + 7) / 8, 1)
        threadsPerThreadgroup:tg];
    [enc memoryBarrierWithScope:MTLBarrierScopeTextures];

    [enc setComputePipelineState:_pyrDownPipe];
    [enc setTexture:l1 atIndex:0];
    [enc setTexture:l2 atIndex:1];
    [enc dispatchThreadgroups:MTLSizeMake((l2.width + 7) / 8, (l2.height + 7) / 8, 1)
        threadsPerThreadgroup:tg];
    [enc memoryBarrierWithScope:MTLBarrierScopeTextures];

    [enc setTexture:l2 atIndex:0];
    [enc setTexture:l3 atIndex:1];
    [enc dispatchThreadgroups:MTLSizeMake((l3.width + 7) / 8, (l3.height + 7) / 8, 1)
        threadsPerThreadgroup:tg];

    _pyrValid[slot] = YES;
}

- (void)quartzEncodeFlowMatchFrom:(id<MTLTexture>)refPyr
                               to:(id<MTLTexture>)tgtPyr
                            prior:(id<MTLTexture>)priorFlow
                              out:(id<MTLTexture>)outFlow
                           params:(const QuartzScaleParams *)params
                        onEncoder:(id<MTLComputeCommandEncoder>)enc {
    [enc setTexture:refPyr atIndex:0];
    [enc setTexture:tgtPyr atIndex:1];
    [enc setTexture:priorFlow atIndex:2];
    [enc setTexture:outFlow atIndex:3];
    [enc setBytes:params length:sizeof(QuartzScaleParams) atIndex:0];
    [enc dispatchThreadgroups:MTLSizeMake((outFlow.width + 7) / 8, (outFlow.height + 7) / 8, 1)
        threadsPerThreadgroup:MTLSizeMake(8, 8, 1)];
}

- (void)quartzEncodePresentForProxy:(QuartzMetalFXProxyDrawable *)proxy
                    onCommandBuffer:(id<MTLCommandBuffer>)cmdBuf
                       origSelector:(SEL)origSel
                            timeArg:(CFTimeInterval)timeArg {
    if (quartz_ios_is_in_background()) {
        [self quartzResetUpscaleHistory];
        return;
    }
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

    gQuartzActiveOverlayLayer = self;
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

    CFTimeInterval now = CACurrentMediaTime();
    BOOL shouldInterp = NO;
    int32_t fgReason = QuartzFgReasonWarmup;
    double halfFrameDelay = 0.00833;
    id<MTLTexture> prevTex = (_hasHistory && _prevRingIdx >= 0 && (NSUInteger)_prevRingIdx < _nativeRing.count)
                                 ? _nativeRing[(NSUInteger)_prevRingIdx]
                                 : nil;

    if (_lastPresentTs > 0.0) {
        double dt = now - _lastPresentTs;
        if (dt < 0.001) dt = 0.001;
        if (dt > 1.0) dt = 1.0;
        double prevEma = _emaDtSecs;
        _emaDtSecs = prevEma * 0.82 + dt * 0.18;

        BOOL isHitch = (dt >= 0.120) || (dt > prevEma * 2.6 && dt > 0.048);
        double effectiveMinFps = (double)MAX(MIN(self.quartzFrameGenMinFps, (NSUInteger)25), (NSUInteger)15);
        double maxAllowedDt = 1.0 / effectiveMinFps;
        double displayHz = (double)MAX(_displayMaxHz, (NSInteger)60);
        double upperRatio = _fgWasActive ? 0.65 : 0.60;
        double minInterpDt = 1.0 / (displayHz * upperRatio);
        uint64_t nowNs = (uint64_t)(now * 1e9);
        uint64_t cb2Since = atomic_load(&_fgCb2InFlightSinceNs);
        uint64_t maxInFlightNs = (uint64_t)((2.2 / displayHz) * 1e9);
        BOOL cb2StillPresenting = (cb2Since > 0 && nowNs > cb2Since && (nowNs - cb2Since) < maxInFlightNs);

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
        } else if (cb2StillPresenting) {
            fgReason = QuartzFgReasonActive;
            shouldInterp = NO;
        } else if (_hasHistory && prevTex) {
            _goodFrames++;
            if (_goodFrames >= 2) {
                shouldInterp = YES;
                _fgWasActive = YES;
                fgReason = QuartzFgReasonActive;
                halfFrameDelay = _emaDtSecs * 0.35;
                double minDelay = 0.25 / displayHz;
                double maxDelay = 0.48 / displayHz;
                if (halfFrameDelay < minDelay) halfFrameDelay = minDelay;
                if (halfFrameDelay > maxDelay) halfFrameDelay = maxDelay;
            } else {
                fgReason = QuartzFgReasonWarmup;
            }
        }
    }
    atomic_store(&_statFgReason, fgReason);
    _lastPresentTs = now;

    // 极速零拷贝路径：原生帧率已接近屏幕刷新率（无需补帧）时，直接 src -> dst 超分上屏，
    // 省去整帧 2360x1640 离屏写入 + 全屏 Blit（每帧省 ~31MB 显存带宽）。
    if (!shouldInterp && fgReason == QuartzFgReasonHiFps) {
        _hasHistory = NO;
        uint64_t pendingRealEv = atomic_exchange(&_fgRealDoneEvVal, 0);
        if (pendingRealEv > 0 && _fgEvent) {
            [cmdBuf encodeWaitForEvent:_fgEvent value:pendingRealEv];
        }
        [self quartzEncodeUpscaleFrom:src to:dst onCommandBuffer:cmdBuf device:device];
        [self quartzCallOrigPresent:realDrawable onCommandBuffer:cmdBuf origSelector:origSel timeArg:timeArg];
        return;
    }

    NSUInteger currIdx = _nativeRingCursor % _nativeRing.count;
    _nativeRingCursor++;
    id<MTLTexture> currTex = _nativeRing[currIdx];

    // 1) 将当前低分帧超分写入环形槽 currTex
    [self quartzEncodeUpscaleFrom:src to:currTex onCommandBuffer:cmdBuf device:device];

    NSInteger prevSlotSaved = _prevRingIdx;
    _prevRingIdx = (NSInteger)currIdx;
    _hasHistory = YES;
    _pyrValid[currIdx] = NO;

    uint64_t myGen = atomic_fetch_add(&_fgGeneration, 1) + 1;
    uint64_t pendingRealEv = atomic_exchange(&_fgRealDoneEvVal, 0);
    if (pendingRealEv > 0 && _fgEvent) {
        [cmdBuf encodeWaitForEvent:_fgEvent value:pendingRealEv];
    }

    NSInteger prevSlotForFg = (prevSlotSaved >= 0 && prevSlotSaved < 3) ? prevSlotSaved : (NSInteger)((currIdx + 2) % 3);
    if (shouldInterp && prevTex && _pyrBasePipe && _pyrDownPipe && _matchFlowPipe &&
        _filterFlowPipe && _warpPipe && _pyrL1Ring.count == 3 && _pyrL2Ring.count == 3 &&
        _pyrL3Ring.count == 3 && _flowL3Bwd && _flowL3Fwd && _flowL2Bwd && _flowL2Fwd &&
        _flowL1Bwd && _flowL1Fwd && _flowSmoothTex && _flowFwdSmoothTex && _fgCmdQueue) {
        atomic_fetch_add(&_statInterpFrames, 1);

        id<MTLTexture> prevL1 = _pyrL1Ring[(NSUInteger)prevSlotForFg];
        id<MTLTexture> prevL2 = _pyrL2Ring[(NSUInteger)prevSlotForFg];
        id<MTLTexture> prevL3 = _pyrL3Ring[(NSUInteger)prevSlotForFg];
        id<MTLTexture> currL1 = _pyrL1Ring[currIdx];
        id<MTLTexture> currL2 = _pyrL2Ring[currIdx];
        id<MTLTexture> currL3 = _pyrL3Ring[currIdx];

        QuartzScaleParams pL3 = {
            .inputSize = { (float)currTex.width, (float)currTex.height },
            .outputSize = { (float)dst.width, (float)dst.height },
            .sharpness = self.quartzSharpness,
            .alpha = 0.5f,
            .disoccThreshold = self.quartzFgDisoccThreshold,
            .searchRadius = 5,
            .hasPrior = 0,
            .priorScale = 1.0f,
            .flowScale = 1.0f,
            .antiJelly = self.quartzFgAntiJelly,
            .flowSmoothness = self.quartzFgFlowSmoothness,
            .hudProtection = self.quartzFgHudProtection,
            .maxMotionPx = self.quartzFgMaxMotionPx,
            .rcasDenoise = self.quartzRcasDenoise ? 1 : 0,
        };
        QuartzScaleParams pL2 = pL3;
        pL2.searchRadius = 2;
        pL2.hasPrior = 1;
        pL2.priorScale = 2.0f;
        pL2.flowScale = 1.0f;

        QuartzScaleParams pL1 = pL2;
        pL1.searchRadius = 2;
        pL1.hasPrior = 1;
        pL1.priorScale = 2.0f;
        pL1.flowScale = 4.0f;

        // 单 ComputeCommandEncoder 合并全部 12 路光流/滤波/Warp 调度，消除 11 次 Encoder 切换与管线冲刷
        id<MTLComputeCommandEncoder> enc = [cmdBuf computeCommandEncoder];
        if (enc) {
            MTLSize tg = MTLSizeMake(8, 8, 1);

            if (!_pyrValid[prevSlotForFg]) {
                [self quartzEncodeBuildPyramidForSlot:(NSUInteger)prevSlotForFg fromTex:prevTex onEncoder:enc];
            }
            [self quartzEncodeBuildPyramidForSlot:currIdx fromTex:currTex onEncoder:enc];
            [enc memoryBarrierWithScope:MTLBarrierScopeTextures];

            // Pass A: 3 级金字塔双向光流 (L3 -> L2 -> L1)
            [enc setComputePipelineState:_matchFlowPipe];
            [self quartzEncodeFlowMatchFrom:currL3 to:prevL3 prior:_flowL3Fwd out:_flowL3Bwd params:&pL3 onEncoder:enc];
            [self quartzEncodeFlowMatchFrom:prevL3 to:currL3 prior:_flowL3Bwd out:_flowL3Fwd params:&pL3 onEncoder:enc];
            [enc memoryBarrierWithScope:MTLBarrierScopeTextures];

            [self quartzEncodeFlowMatchFrom:currL2 to:prevL2 prior:_flowL3Bwd out:_flowL2Bwd params:&pL2 onEncoder:enc];
            [self quartzEncodeFlowMatchFrom:prevL2 to:currL2 prior:_flowL3Fwd out:_flowL2Fwd params:&pL2 onEncoder:enc];
            [enc memoryBarrierWithScope:MTLBarrierScopeTextures];

            [self quartzEncodeFlowMatchFrom:currL1 to:prevL1 prior:_flowL2Bwd out:_flowL1Bwd params:&pL1 onEncoder:enc];
            [self quartzEncodeFlowMatchFrom:prevL1 to:currL1 prior:_flowL2Fwd out:_flowL1Fwd params:&pL1 onEncoder:enc];
            [enc memoryBarrierWithScope:MTLBarrierScopeTextures];

            // Pass B: 双向光流中值 + 联合双边滤波 + 防果冻掩码
            [enc setComputePipelineState:_filterFlowPipe];
            [enc setBytes:&pL1 length:sizeof(pL1) atIndex:0];
            [enc setTexture:prevL1 atIndex:0];
            [enc setTexture:currL1 atIndex:1];
            [enc setTexture:_flowL1Bwd atIndex:2];
            [enc setTexture:_flowL1Fwd atIndex:3];
            [enc setTexture:_flowSmoothTex atIndex:4];
            [enc dispatchThreadgroups:MTLSizeMake((_flowSmoothTex.width + 7) / 8, (_flowSmoothTex.height + 7) / 8, 1)
                threadsPerThreadgroup:tg];

            [enc setTexture:currL1 atIndex:0];
            [enc setTexture:prevL1 atIndex:1];
            [enc setTexture:_flowL1Fwd atIndex:2];
            [enc setTexture:_flowL1Bwd atIndex:3];
            [enc setTexture:_flowFwdSmoothTex atIndex:4];
            [enc dispatchThreadgroups:MTLSizeMake((_flowFwdSmoothTex.width + 7) / 8, (_flowFwdSmoothTex.height + 7) / 8, 1)
                threadsPerThreadgroup:tg];
            [enc memoryBarrierWithScope:MTLBarrierScopeTextures];

            // Pass C: 全分辨率双向 Warp + 邻域包络钳制
            [enc setComputePipelineState:_warpPipe];
            [enc setTexture:prevTex atIndex:0];
            [enc setTexture:currTex atIndex:1];
            [enc setTexture:currL1 atIndex:2];
            [enc setTexture:_flowSmoothTex atIndex:3];
            [enc setTexture:dst atIndex:4];
            [enc setTexture:_flowFwdSmoothTex atIndex:5];
            [enc setBytes:&pL1 length:sizeof(pL1) atIndex:0];
            [enc dispatchThreadgroups:MTLSizeMake((dst.width + 7) / 8, (dst.height + 7) / 8, 1)
                threadsPerThreadgroup:tg];
            [enc endEncoding];
        }

        // 跨队列 GPU 同步：evVal 供 cb2 在 GPU 侧直接等待 currTex 写入完成；realDoneEv 供下一帧等待 cb2 完成
        uint64_t evVal = ++_fgEventVal;
        uint64_t realDoneEv = ++_fgEventVal;
        id<MTLEvent> fgEv = _fgEvent;
        if (fgEv) {
            [cmdBuf encodeSignalEvent:fgEv value:evVal];
        }

        // 先呈插值帧
        [self quartzCallOrigPresent:realDrawable onCommandBuffer:cmdBuf origSelector:origSel timeArg:timeArg];

        // 立即向 _fgPresentQueue 投递真实帧 cb2（由 GPU MTLEvent 保证严格有序，消除 addScheduledHandler
        // 的 4~12ms CPU 往返抖动与跨帧丢弃导致的前后抽搐）
        __weak QuartzMetalFXLayer *weakSelf = self;
        id<MTLCommandQueue> fgQueue = _fgCmdQueue;
        dispatch_queue_t presentQ = _fgPresentQueue;
        double delaySecs = halfFrameDelay;
        dispatch_async(presentQ, ^{
            QuartzMetalFXLayer *strongSelf = weakSelf;
            if (!strongSelf || !strongSelf.quartzFrameGenEnabled || !strongSelf.superlayer) return;
            if (atomic_load(&strongSelf->_fgGeneration) != myGen) return;

            id<CAMetalDrawable> d2 = [strongSelf quartzNextRealDrawable];
            if (!d2) return;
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
            if (fgEv) {
                [cb2 encodeSignalEvent:fgEv value:realDoneEv];
            }
            const QuartzCmdBufHookEntry *e2 = quartz_find_hook_entry(cb2);
            if (e2 && e2->origPresentAfterMin) {
                e2->origPresentAfterMin(cb2, @selector(presentDrawable:afterMinimumDuration:), d2, delaySecs);
            } else if (e2 && e2->origPresent) {
                e2->origPresent(cb2, @selector(presentDrawable:), d2);
            }
            if (fgEv) {
                atomic_store(&strongSelf->_fgRealDoneEvVal, realDoneEv);
            }
            uint64_t flightStamp = (uint64_t)(CACurrentMediaTime() * 1e9);
            atomic_store(&strongSelf->_fgCb2InFlightSinceNs, flightStamp);
            [d2 addPresentedHandler:^(id<MTLDrawable> _Nonnull presented) {
                (void)presented;
                QuartzMetalFXLayer *s = weakSelf;
                if (!s) return;
                uint64_t expected = flightStamp;
                atomic_compare_exchange_strong(&s->_fgCb2InFlightSinceNs, &expected, 0);
            }];
            [cb2 commit];
        });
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
