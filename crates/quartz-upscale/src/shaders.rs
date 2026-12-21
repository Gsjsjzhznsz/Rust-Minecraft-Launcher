//! 跨平台 AMD FSR 3.1 / FSR 1 开源 Compute 着色器集（WGSL + GLSL 450）。
//!
//! 设计原则（兼容 Android Adreno/Mali 与桌面 Vulkan/wgpu）：
//! - **零 Subgroup 硬依赖**：所有光流与超分 Pass 使用纯标准 Compute 语义，
//!   在不支持 `VK_KHR_shader_subgroup` 的老旧移动 GPU 上同样可编译运行；
//! - **四段式解耦管线**：
//!   1. `FSR_EASU`：12-tap Lanczos2 边缘自适应空间超分（FSR 1 EASU）；
//!   2. `FSR_RCAS`：鲁棒对比度自适应锐化（FSR 1 / FSR 3.1 RCAS）；
//!   3. `FSR31_OPTICAL_FLOW`：块匹配亮度 SAD 光流运动矢量估算（RG16Float）；
//!   4. `FSR31_FRAME_INTERP`：双向光流 Warp + 前后向一致性遮挡检测 + 色彩钳位插帧。

/// WGSL 版本：适用于 Sunrise `wgpu`（Vulkan / Metal / DX12 / GLES3）及跨平台 Rust 渲染管线。
pub mod wgsl {
    /// Pass 1: FSR 1 EASU 边缘自适应空间超分（12-tap Lanczos2 近似）。
    pub const FSR_EASU: &str = r#"
struct UpscaleParams {
    input_size: vec2<f32>,
    output_size: vec2<f32>,
    inv_input_size: vec2<f32>,
    inv_output_size: vec2<f32>,
    sharpness: f32,
    delta_time: f32,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var dst_tex: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(2) var<uniform> params: UpscaleParams;

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.299, 0.587, 0.114));
}

fn lanczos2_approx(x2: f32, lobe: f32) -> f32 {
    let a = clamp(1.0 - 0.25 * x2, 0.0, 1.0);
    let b = clamp(1.0 - lobe * x2, 0.0, 1.0);
    return (2.0 / 5.0 * (25.0 / 16.0 * (b * b) - 9.0 / 16.0)) * (a * a);
}

fn fetch(p: vec2<i32>) -> vec3<f32> {
    let max_c = vec2<i32>(params.input_size) - vec2<i32>(1, 1);
    let c = clamp(p, vec2<i32>(0, 0), max_c);
    return textureLoad(src_tex, c, 0).rgb;
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let out_pos = vec2<i32>(gid.xy);
    let out_dim = vec2<i32>(params.output_size);
    if (out_pos.x >= out_dim.x || out_pos.y >= out_dim.y) {
        return;
    }

    let pp = (vec2<f32>(out_pos) + 0.5) * params.input_size * params.inv_output_size - 0.5;
    let fp = floor(pp);
    let f = pp - fp;
    let base = vec2<i32>(fp);

    // 12-tap FSR EASU 十字采样核
    let b = fetch(base + vec2<i32>( 0, -1));
    let c = fetch(base + vec2<i32>( 1, -1));
    let e = fetch(base + vec2<i32>(-1,  0));
    let f0 = fetch(base + vec2<i32>( 0,  0));
    let g = fetch(base + vec2<i32>( 1,  0));
    let h = fetch(base + vec2<i32>( 2,  0));
    let i = fetch(base + vec2<i32>(-1,  1));
    let j = fetch(base + vec2<i32>( 0,  1));
    let k = fetch(base + vec2<i32>( 1,  1));
    let l = fetch(base + vec2<i32>( 2,  1));
    let n = fetch(base + vec2<i32>( 0,  2));
    let o = fetch(base + vec2<i32>( 1,  2));

    // 局部梯度估算边缘方向与各向异性拉伸
    let lf = luma(f0);
    let lg = luma(g);
    let lj = luma(j);
    let lk = luma(k);
    let dx = (lg - lf) + (lk - lj);
    let dy = (lj - lf) + (lk - lg);
    let grad_len = sqrt(dx * dx + dy * dy) + 1e-4;
    let dir = vec2<f32>(dx, dy) / grad_len;
    let aniso = clamp(grad_len * 2.5, 0.0, 1.0);
    let lobe = mix(0.5, 0.85, aniso);

    let offsets = array<vec2<f32>, 12>(
        vec2<f32>( 0.0, -1.0), vec2<f32>( 1.0, -1.0),
        vec2<f32>(-1.0,  0.0), vec2<f32>( 0.0,  0.0), vec2<f32>( 1.0,  0.0), vec2<f32>( 2.0,  0.0),
        vec2<f32>(-1.0,  1.0), vec2<f32>( 0.0,  1.0), vec2<f32>( 1.0,  1.0), vec2<f32>( 2.0,  1.0),
        vec2<f32>( 0.0,  2.0), vec2<f32>( 1.0,  2.0)
    );
    let samples = array<vec3<f32>, 12>(b, c, e, f0, g, h, i, j, k, l, n, o);

    var acc = vec3<f32>(0.0);
    var wsum = 0.0;
    for (var idx = 0; idx < 12; idx = idx + 1) {
        let d = offsets[idx] - f;
        let along = dot(d, dir);
        let across = dot(d, vec2<f32>(-dir.y, dir.x));
        let stretch = mix(1.0, 1.45, aniso);
        let d2 = (along * along) * stretch + (across * across) / stretch;
        let w = lanczos2_approx(d2, lobe);
        acc = acc + samples[idx] * w;
        wsum = wsum + w;
    }

    var col = acc / max(wsum, 1e-4);
    // 防振铃：钳位到 2x2 核心邻域的 min/max 包围盒
    let cmin = min(min(f0, g), min(j, k));
    let cmax = max(max(f0, g), max(j, k));
    col = clamp(col, cmin, cmax);

    textureStore(dst_tex, out_pos, vec4<f32>(col, 1.0));
}
"#;

    /// Pass 2: FSR 1 / FSR 3.1 RCAS 鲁棒对比度自适应锐化。
    pub const FSR_RCAS: &str = r#"
struct UpscaleParams {
    input_size: vec2<f32>,
    output_size: vec2<f32>,
    inv_input_size: vec2<f32>,
    inv_output_size: vec2<f32>,
    sharpness: f32,
    delta_time: f32,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var dst_tex: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(2) var<uniform> params: UpscaleParams;

fn fetch(p: vec2<i32>) -> vec3<f32> {
    let max_c = vec2<i32>(params.output_size) - vec2<i32>(1, 1);
    return textureLoad(src_tex, clamp(p, vec2<i32>(0, 0), max_c), 0).rgb;
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let p = vec2<i32>(gid.xy);
    let dim = vec2<i32>(params.output_size);
    if (p.x >= dim.x || p.y >= dim.y) {
        return;
    }

    let b = fetch(p + vec2<i32>( 0, -1));
    let d = fetch(p + vec2<i32>(-1,  0));
    let e = fetch(p);
    let f = fetch(p + vec2<i32>( 1,  0));
    let h = fetch(p + vec2<i32>( 0,  1));

    let mn4 = min(min(b, d), min(f, h));
    let mx4 = max(max(b, d), max(f, h));

    let hit_min = mn4 / max(4.0 * mx4, vec3<f32>(1e-4));
    let hit_max = (1.0 - mx4) / max(4.0 * mn4 - 4.0, vec3<f32>(-1e-4));
    let lobe_rgb = max(-hit_min, hit_max);
    let lobe = max(-0.1875, min(max(lobe_rgb.r, max(lobe_rgb.g, lobe_rgb.b)), 0.0)) * clamp(params.sharpness, 0.0, 1.0);

    let out_rgb = clamp((lobe * (b + d + f + h) + e) / (4.0 * lobe + 1.0), vec3<f32>(0.0), vec3<f32>(1.0));
    textureStore(dst_tex, p, vec4<f32>(out_rgb, 1.0));
}
"#;

    /// Pass 3: FSR 3.1 风格无 Subgroup 块匹配光流估算（输出 RG16Float 像素位移 prev - curr）。
    pub const FSR31_OPTICAL_FLOW: &str = r#"
struct FlowParams {
    size: vec2<f32>,
    inv_size: vec2<f32>,
    search_radius: i32,
    _pad: i32,
};

@group(0) @binding(0) var prev_tex: texture_2d<f32>;
@group(0) @binding(1) var curr_tex: texture_2d<f32>;
@group(0) @binding(2) var flow_tex: texture_storage_2d<rg16float, write>;
@group(0) @binding(3) var<uniform> params: FlowParams;

fn luma_at(tex: texture_2d<f32>, p: vec2<i32>, max_c: vec2<i32>) -> f32 {
    let c = textureLoad(tex, clamp(p, vec2<i32>(0, 0), max_c), 0).rgb;
    return dot(c, vec3<f32>(0.299, 0.587, 0.114));
}

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let p = vec2<i32>(gid.xy);
    let dim = vec2<i32>(params.size);
    if (p.x >= dim.x || p.y >= dim.y) {
        return;
    }
    let max_c = dim - vec2<i32>(1, 1);
    let radius = clamp(params.search_radius, 2, 6);

    var best_mv = vec2<f32>(0.0, 0.0);
    var best_sad = 1e9;

    // 粗到细：步长 2 粗搜 + 局部 ±1 精搜（3x3 块 SAD）
    for (var dy = -radius; dy <= radius; dy = dy + 2) {
        for (var dx = -radius; dx <= radius; dx = dx + 2) {
            var sad = 0.0;
            for (var by = -1; by <= 1; by = by + 1) {
                for (var bx = -1; bx <= 1; bx = bx + 1) {
                    let lc = luma_at(curr_tex, p + vec2<i32>(bx, by), max_c);
                    let lp = luma_at(prev_tex, p + vec2<i32>(bx + dx, by + dy), max_c);
                    sad = sad + abs(lc - lp);
                }
            }
            // 轻微零位移偏好，抑制静止 HUD/背景抖动
            sad = sad + 0.002 * (f32(dx * dx + dy * dy));
            if (sad < best_sad) {
                best_sad = sad;
                best_mv = vec2<f32>(f32(dx), f32(dy));
            }
        }
    }

    let coarse = vec2<i32>(best_mv);
    for (var dy = -1; dy <= 1; dy = dy + 1) {
        for (var dx = -1; dx <= 1; dx = dx + 1) {
            let cand = coarse + vec2<i32>(dx, dy);
            var sad = 0.0;
            for (var by = -1; by <= 1; by = by + 1) {
                for (var bx = -1; bx <= 1; bx = bx + 1) {
                    let lc = luma_at(curr_tex, p + vec2<i32>(bx, by), max_c);
                    let lp = luma_at(prev_tex, p + vec2<i32>(bx + cand.x, by + cand.y), max_c);
                    sad = sad + abs(lc - lp);
                }
            }
            sad = sad + 0.002 * f32(cand.x * cand.x + cand.y * cand.y);
            if (sad < best_sad) {
                best_sad = sad;
                best_mv = vec2<f32>(f32(cand.x), f32(cand.y));
            }
        }
    }

    textureStore(flow_tex, p, vec4<f32>(best_mv, 0.0, 0.0));
}
"#;

    /// Pass 4: FSR 3.1 风格双向光流插帧 + 遮挡检测 + 色彩钳位（生成 t=0.5 中间帧）。
    pub const FSR31_FRAME_INTERP: &str = r#"
struct InterpParams {
    size: vec2<f32>,
    inv_size: vec2<f32>,
    alpha: f32,
    disocclusion_threshold: f32,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var prev_tex: texture_2d<f32>;
@group(0) @binding(1) var curr_tex: texture_2d<f32>;
@group(0) @binding(2) var flow_tex: texture_2d<f32>;
@group(0) @binding(3) var samp: sampler;
@group(0) @binding(4) var dst_tex: texture_storage_2d<rgba8unorm, write>;
@group(0) @binding(5) var<uniform> params: InterpParams;

@compute @workgroup_size(8, 8, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let p = vec2<i32>(gid.xy);
    let dim = vec2<i32>(params.size);
    if (p.x >= dim.x || p.y >= dim.y) {
        return;
    }

    let uv = (vec2<f32>(p) + 0.5) * params.inv_size;
    let mv_px = textureLoad(flow_tex, p, 0).xy;
    let mv_uv = mv_px * params.inv_size;
    let a = clamp(params.alpha, 0.0, 1.0);

    // 双向重投影：t=0.5 处分别回溯 prev 与前推 curr
    let uv_prev = clamp(uv + mv_uv * (1.0 - a), vec2<f32>(0.0), vec2<f32>(1.0));
    let uv_curr = clamp(uv - mv_uv * a, vec2<f32>(0.0), vec2<f32>(1.0));

    let c_prev = textureSampleLevel(prev_tex, samp, uv_prev, 0.0).rgb;
    let c_curr = textureSampleLevel(curr_tex, samp, uv_curr, 0.0).rgb;
    let c_curr_orig = textureLoad(curr_tex, p, 0).rgb;

    // 遮挡/场景突变检测：双向采样色差过大时向当前真实帧回落，抑制重影
    let diff = length(c_prev - c_curr);
    let thresh = max(params.disocclusion_threshold, 0.15);
    let disocc = smoothstep(thresh * 0.5, thresh, diff);

    let blended = mix(c_prev, c_curr, a);
    let out_rgb = mix(blended, c_curr_orig, disocc * 0.75);
    textureStore(dst_tex, p, vec4<f32>(clamp(out_rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0));
}
"#;
}

/// GLSL 450 版本：适用于 Android Vulkan（Turnip / Adreno / Mali）与桌面 Vulkan Layer。
pub mod glsl {
    /// Pass 1: FSR 1 EASU 空间超分（GLSL 450 Compute）。
    pub const FSR_EASU: &str = r#"#version 450
layout(local_size_x = 8, local_size_y = 8, local_size_z = 1) in;

layout(binding = 0) uniform sampler2D uSrc;
layout(binding = 1, rgba8) writeonly uniform image2D uDst;
layout(push_constant) uniform Params {
    vec2 inputSize;
    vec2 outputSize;
    float sharpness;
    float deltaTime;
} pc;

float luma(vec3 c) { return dot(c, vec3(0.299, 0.587, 0.114)); }

float lanczos2(float x2, float lobe) {
    float a = clamp(1.0 - 0.25 * x2, 0.0, 1.0);
    float b = clamp(1.0 - lobe * x2, 0.0, 1.0);
    return (0.4 * (1.5625 * b * b - 0.5625)) * (a * a);
}

vec3 fetch(ivec2 p, ivec2 maxC) {
    return texelFetch(uSrc, clamp(p, ivec2(0), maxC), 0).rgb;
}

void main() {
    ivec2 outPos = ivec2(gl_GlobalInvocationID.xy);
    ivec2 outDim = ivec2(pc.outputSize);
    if (outPos.x >= outDim.x || outPos.y >= outDim.y) return;

    ivec2 maxC = ivec2(pc.inputSize) - ivec2(1);
    vec2 pp = (vec2(outPos) + 0.5) * (pc.inputSize / pc.outputSize) - 0.5;
    vec2 fp = floor(pp);
    vec2 f = pp - fp;
    ivec2 base = ivec2(fp);

    vec3 f0 = fetch(base + ivec2(0, 0), maxC);
    vec3 g  = fetch(base + ivec2(1, 0), maxC);
    vec3 j  = fetch(base + ivec2(0, 1), maxC);
    vec3 k  = fetch(base + ivec2(1, 1), maxC);

    float dx = (luma(g) - luma(f0)) + (luma(k) - luma(j));
    float dy = (luma(j) - luma(f0)) + (luma(k) - luma(g));
    float len = sqrt(dx * dx + dy * dy) + 1e-4;
    vec2 dir = vec2(dx, dy) / len;
    float aniso = clamp(len * 2.5, 0.0, 1.0);
    float lobe = mix(0.5, 0.85, aniso);
    float stretch = mix(1.0, 1.45, aniso);

    const ivec2 offs[12] = ivec2[12](
        ivec2( 0,-1), ivec2( 1,-1),
        ivec2(-1, 0), ivec2( 0, 0), ivec2( 1, 0), ivec2( 2, 0),
        ivec2(-1, 1), ivec2( 0, 1), ivec2( 1, 1), ivec2( 2, 1),
        ivec2( 0, 2), ivec2( 1, 2)
    );

    vec3 acc = vec3(0.0);
    float wsum = 0.0;
    for (int idx = 0; idx < 12; ++idx) {
        vec2 d = vec2(offs[idx]) - f;
        float along = dot(d, dir);
        float across = dot(d, vec2(-dir.y, dir.x));
        float d2 = (along * along) * stretch + (across * across) / stretch;
        float w = lanczos2(d2, lobe);
        acc += fetch(base + offs[idx], maxC) * w;
        wsum += w;
    }

    vec3 col = clamp(acc / max(wsum, 1e-4), min(min(f0, g), min(j, k)), max(max(f0, g), max(j, k)));
    imageStore(uDst, outPos, vec4(col, 1.0));
}
"#;

    /// Pass 2: FSR 1 / FSR 3.1 RCAS 锐化（GLSL 450 Compute）。
    pub const FSR_RCAS: &str = r#"#version 450
layout(local_size_x = 8, local_size_y = 8, local_size_z = 1) in;

layout(binding = 0) uniform sampler2D uSrc;
layout(binding = 1, rgba8) writeonly uniform image2D uDst;
layout(push_constant) uniform Params {
    vec2 outputSize;
    float sharpness;
} pc;

vec3 fetch(ivec2 p, ivec2 maxC) {
    return texelFetch(uSrc, clamp(p, ivec2(0), maxC), 0).rgb;
}

void main() {
    ivec2 p = ivec2(gl_GlobalInvocationID.xy);
    ivec2 dim = ivec2(pc.outputSize);
    if (p.x >= dim.x || p.y >= dim.y) return;
    ivec2 maxC = dim - ivec2(1);

    vec3 b = fetch(p + ivec2( 0, -1), maxC);
    vec3 d = fetch(p + ivec2(-1,  0), maxC);
    vec3 e = fetch(p, maxC);
    vec3 f = fetch(p + ivec2( 1,  0), maxC);
    vec3 h = fetch(p + ivec2( 0,  1), maxC);

    vec3 mn4 = min(min(b, d), min(f, h));
    vec3 mx4 = max(max(b, d), max(f, h));
    vec3 hitMin = mn4 / max(4.0 * mx4, vec3(1e-4));
    vec3 hitMax = (1.0 - mx4) / max(4.0 * mn4 - 4.0, vec3(-1e-4));
    vec3 lobeRGB = max(-hitMin, hitMax);
    float lobe = max(-0.1875, min(max(lobeRGB.r, max(lobeRGB.g, lobeRGB.b)), 0.0)) * clamp(pc.sharpness, 0.0, 1.0);

    vec3 outRgb = clamp((lobe * (b + d + f + h) + e) / (4.0 * lobe + 1.0), 0.0, 1.0);
    imageStore(uDst, p, vec4(outRgb, 1.0));
}
"#;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shaders_are_non_empty_and_have_entry_points() {
        assert!(wgsl::FSR_EASU.contains("@compute"));
        assert!(wgsl::FSR_RCAS.contains("@compute"));
        assert!(wgsl::FSR31_OPTICAL_FLOW.contains("@compute"));
        assert!(wgsl::FSR31_FRAME_INTERP.contains("@compute"));
        assert!(glsl::FSR_EASU.contains("#version 450"));
        assert!(glsl::FSR_RCAS.contains("#version 450"));
    }
}
