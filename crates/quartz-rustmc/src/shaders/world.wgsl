// 世界渲染管线（体素 + 图集 + 距离雾）。
// 顶点布局与 mesher::Vtx 逐位对齐：pos3 + uv2 + light1（stride 24）。

struct Uniforms {
    mvp: mat4x4<f32>,
    fog: vec4<f32>, // x=near, y=far（线性雾区间），z/w 保留
    sky: vec4<f32>, // 天空色（雾渐变目标色）
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var tex_samp: sampler;
@group(0) @binding(2) var tex: texture_2d<f32>;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) light: f32,
    @location(2) depth: f32,
};

@vertex
fn vs_main(
    @location(0) pos: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) light: f32,
) -> VsOut {
    let p = u.mvp * vec4<f32>(pos, 1.0);
    var out: VsOut;
    out.pos = p;
    out.uv = uv;
    out.light = light;
    out.depth = p.w;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let tex_color = textureSample(tex, tex_samp, in.uv);
    let lit = tex_color.rgb * in.light;
    let denom = max(u.fog.y - u.fog.x, 0.001);
    let f = clamp((in.depth - u.fog.x) / denom, 0.0, 1.0);
    let col = mix(lit, u.sky.rgb, f);
    return vec4<f32>(col, 1.0);
}
