// HUD 管线（位图字/图集四边形，像素正交投影）。
// 顶点布局与 render::HudVtx 对齐：pos2 + uv2（stride 16）。

struct HudUniforms {
    mvp: mat4x4<f32>,
    color: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: HudUniforms;
@group(0) @binding(1) var tex_samp: sampler;
@group(0) @binding(2) var tex: texture_2d<f32>;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(
    @location(0) pos: vec2<f32>,
    @location(1) uv: vec2<f32>,
) -> VsOut {
    var out: VsOut;
    out.pos = u.mvp * vec4<f32>(pos, 0.0, 1.0);
    out.uv = uv;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let a = textureSample(tex, tex_samp, in.uv).a;
    return vec4<f32>(u.color.rgb, u.color.a * a);
}
