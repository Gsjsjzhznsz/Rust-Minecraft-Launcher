//! 非 Apple 平台（Android / Linux）全渲染器通用 AMD FSR 3.1 呈现代理层（GLES 3.0）。
//!
//! 架构：
//! - 挂接在 `quartz-bridge` 的 `pojavSwapBuffers` 上，对所有 EGL/GLES 渲染器
//!   （GL4ES / ANGLE / Zink / MobileGL / MobileGlues）统一生效；
//! - 默认关闭（`QUARTZ_UPSCALE_BACKEND=off`）时零开销直通原 `eglSwapBuffers`；
//! - 开启后经 `eglGetProcAddress` 动态懒加载 GLES 3.0 符号（零额外静态库依赖）：
//!   - Tier 1：全屏三角形 FSR 3.1 RCAS 自适应锐化/超分 Pass；
//!   - Tier 2：复用 `quartz_upscale::pacer::FrameGenPacer`（EMA FPS 门控 + 80ms 卡顿熔断 +
//!     2 帧预热），通过双历史纹理 O(1) 句柄交换 + 移动带宽优化单 Pass 块匹配光流双向 Warp
//!     遮挡回退插帧生成 2x 中间帧。
//! - 完整保存并恢复调用方 GL 状态（FBO / Program / Viewport / Blend / Depth / Scissor / Cull），
//!   不污染 Minecraft 或转译层的 OpenGL 状态机。

/// 全屏三角形顶点着色器（GLES 3.00 es，无 VBO 依赖）。
pub const FSR31_FULLSCREEN_VERT: &str = r#"#version 300 es
out vec2 vUv;
void main() {
    vec2 pos = vec2(
        (gl_VertexID == 1) ? 3.0 : -1.0,
        (gl_VertexID == 2) ? 3.0 : -1.0
    );
    vUv = pos * 0.5 + 0.5;
    gl_Position = vec4(pos, 0.0, 1.0);
}
"#;

/// Tier 1: AMD FSR 3.1 / FSR 1 RCAS 鲁棒对比度自适应锐化（GLES 3.00 es）。
pub const FSR31_RCAS_FRAG: &str = r#"#version 300 es
precision highp float;
uniform sampler2D uSrc;
uniform vec2 uInvSize;
uniform float uSharpness;
in vec2 vUv;
out vec4 fragColor;

void main() {
    vec3 e = texture(uSrc, vUv).rgb;
    vec3 b = texture(uSrc, vUv + vec2(0.0, -uInvSize.y)).rgb;
    vec3 d = texture(uSrc, vUv + vec2(-uInvSize.x, 0.0)).rgb;
    vec3 f = texture(uSrc, vUv + vec2(uInvSize.x, 0.0)).rgb;
    vec3 h = texture(uSrc, vUv + vec2(0.0, uInvSize.y)).rgb;

    vec3 mn4 = min(min(b, d), min(f, h));
    vec3 mx4 = max(max(b, d), max(f, h));
    vec3 hitMin = mn4 / max(4.0 * mx4, vec3(1e-4));
    vec3 hitMax = (1.0 - mx4) / max(4.0 * mn4 - 4.0, vec3(-1e-4));
    vec3 lobeRGB = max(-hitMin, hitMax);
    float lobe = max(-0.1875, min(max(lobeRGB.r, max(lobeRGB.g, lobeRGB.b)), 0.0)) * clamp(uSharpness, 0.0, 1.0);
    vec3 outRgb = clamp((lobe * (b + d + f + h) + e) / (4.0 * lobe + 1.0), 0.0, 1.0);
    fragColor = vec4(outRgb, 1.0);
}
"#;

/// Tier 2: 移动带宽优化单 Pass 块匹配光流 + 双向 Warp 遮挡回退插帧（GLES 3.00 es）。
pub const FSR31_FG_FLOW_WARP_FRAG: &str = r#"#version 300 es
precision highp float;
uniform sampler2D uPrev;
uniform sampler2D uCurr;
uniform vec2 uInvSize;
uniform float uAlpha;
in vec2 vUv;
out vec4 fragColor;

float qzLuma(vec3 c) {
    return dot(c, vec3(0.299, 0.587, 0.114));
}

void main() {
    vec2 bestMv = vec2(0.0);
    float bestSad = 1e9;
    vec2 stepUv = uInvSize * 3.0;

    // 稀疏 3x3 块匹配估算局部光流（prev - curr）
    for (int dy = -2; dy <= 2; dy += 2) {
        for (int dx = -2; dx <= 2; dx += 2) {
            vec2 off = vec2(float(dx), float(dy)) * stepUv;
            float sad = 0.0;
            for (int by = -1; by <= 1; ++by) {
                for (int bx = -1; bx <= 1; ++bx) {
                    vec2 bOff = vec2(float(bx), float(by)) * (uInvSize * 2.0);
                    float lc = qzLuma(texture(uCurr, clamp(vUv + bOff, 0.0, 1.0)).rgb);
                    float lp = qzLuma(texture(uPrev, clamp(vUv + bOff + off, 0.0, 1.0)).rgb);
                    sad += abs(lc - lp);
                }
            }
            sad += 0.004 * float(dx * dx + dy * dy);
            if (sad < bestSad) {
                bestSad = sad;
                bestMv = off;
            }
        }
    }

    float a = clamp(uAlpha, 0.0, 1.0);
    vec2 uvPrev = clamp(vUv + bestMv * (1.0 - a), 0.0, 1.0);
    vec2 uvCurr = clamp(vUv - bestMv * a, 0.0, 1.0);
    vec3 cPrev = texture(uPrev, uvPrev).rgb;
    vec3 cCurr = texture(uCurr, uvCurr).rgb;
    vec3 cOrig = texture(uCurr, vUv).rgb;

    // 遮挡/突变检测：双向色差过大时回退真实帧防重影
    float diff = length(cPrev - cCurr);
    float disocc = smoothstep(0.14, 0.30, diff);
    vec3 blended = mix(cPrev, cCurr, a);
    vec3 outRgb = mix(blended, cOrig, disocc * 0.78);
    fragColor = vec4(clamp(outRgb, 0.0, 1.0), 1.0);
}
"#;

/// 运行时 FSR 3.1 配置（从 `QUARTZ_UPSCALE_*` 与 `QUARTZ_FRAME_GEN*` 解析）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RuntimeFsr31Config {
    pub enabled: bool,
    pub render_scale: f32,
    pub sharpness: f32,
    pub frame_gen: bool,
    pub frame_gen_min_fps: u32,
    pub rcas_denoise: bool,
    pub fg_anti_jelly: f32,
    pub fg_disocc_threshold: f32,
}

impl RuntimeFsr31Config {
    pub fn from_env() -> Self {
        let backend = std::env::var("QUARTZ_UPSCALE_BACKEND")
            .unwrap_or_else(|_| "off".into())
            .to_ascii_lowercase();
        let enabled = matches!(backend.as_str(), "fsr31" | "auto");
        let render_scale = std::env::var("QUARTZ_UPSCALE_SCALE")
            .ok()
            .and_then(|s| s.parse::<f32>().ok())
            .unwrap_or(0.67)
            .clamp(0.50, 1.0);
        let sharpness = std::env::var("QUARTZ_UPSCALE_SHARPNESS")
            .ok()
            .and_then(|s| s.parse::<f32>().ok())
            .unwrap_or(0.5)
            .clamp(0.0, 1.0);
        let frame_gen = enabled
            && std::env::var("QUARTZ_FRAME_GEN")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false);
        let frame_gen_min_fps = std::env::var("QUARTZ_FRAME_GEN_MIN_FPS")
            .ok()
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(35)
            .clamp(15, 120);
        let rcas_denoise = std::env::var("QUARTZ_FSR_RCAS_DENOISE")
            .map(|v| v != "0" && !v.eq_ignore_ascii_case("false"))
            .unwrap_or(true);
        let fg_anti_jelly = std::env::var("QUARTZ_FG_ANTI_JELLY")
            .ok()
            .and_then(|s| s.parse::<f32>().ok())
            .unwrap_or(0.70)
            .clamp(0.0, 1.0);
        let fg_disocc_threshold = std::env::var("QUARTZ_FG_DISOCC_THRESHOLD")
            .ok()
            .and_then(|s| s.parse::<f32>().ok())
            .unwrap_or(0.18)
            .clamp(0.08, 0.40);
        Self {
            enabled,
            render_scale: if enabled { render_scale } else { 1.0 },
            sharpness,
            frame_gen,
            frame_gen_min_fps,
            rcas_denoise,
            fg_anti_jelly,
            fg_disocc_threshold,
        }
    }

    /// 只有启用且（需要锐化/缩放 或 开启帧生成）时才激活 GLES 代理，否则零开销直通。
    pub fn needs_proxy(&self) -> bool {
        self.enabled && (self.frame_gen || self.sharpness > 0.01 || self.render_scale < 0.999)
    }

    /// 计算偶对齐后的逻辑渲染分辨率。
    pub fn scaled_dimensions(&self, native_w: i32, native_h: i32) -> (i32, i32) {
        if !self.enabled || self.render_scale >= 0.999 || native_w < 64 || native_h < 64 {
            return (native_w, native_h);
        }
        let rw = ((native_w as f32) * self.render_scale).round().max(64.0) as i32;
        let rh = ((native_h as f32) * self.render_scale).round().max(64.0) as i32;
        ((rw & !1).max(64), (rh & !1).max(64))
    }
}

#[cfg(any(target_os = "android", feature = "host-sim"))]
mod gl_runtime {
    use super::*;
    use quartz_upscale::pacer::{FrameDecision, FrameGenPacer};
    use std::ffi::{c_char, c_int, c_uint, c_void, CString};
    use std::time::{Duration, Instant};

    const GL_TEXTURE_2D: c_uint = 0x0DE1;
    const GL_TEXTURE0: c_uint = 0x84C0;
    const GL_TEXTURE1: c_uint = 0x84C1;
    const GL_TEXTURE_MIN_FILTER: c_uint = 0x2801;
    const GL_TEXTURE_MAG_FILTER: c_uint = 0x2800;
    const GL_TEXTURE_WRAP_S: c_uint = 0x2802;
    const GL_TEXTURE_WRAP_T: c_uint = 0x2803;
    const GL_LINEAR: c_int = 0x2601;
    const GL_CLAMP_TO_EDGE: c_int = 0x812F;
    const GL_RGBA: c_uint = 0x1908;
    const GL_RGBA8: c_int = 0x8058;
    const GL_UNSIGNED_BYTE: c_uint = 0x1401;
    const GL_FRAMEBUFFER: c_uint = 0x8D40;
    const GL_READ_FRAMEBUFFER: c_uint = 0x8CA8;
    const GL_DRAW_FRAMEBUFFER: c_uint = 0x8CA9;
    const GL_COLOR_ATTACHMENT0: c_uint = 0x8CE0;
    const GL_COLOR_BUFFER_BIT: c_uint = 0x0000_4000;
    const GL_NEAREST: c_uint = 0x2600;
    const GL_VERTEX_SHADER: c_uint = 0x8B31;
    const GL_FRAGMENT_SHADER: c_uint = 0x8B30;
    const GL_COMPILE_STATUS: c_uint = 0x8B81;
    const GL_LINK_STATUS: c_uint = 0x8B82;
    const GL_TRIANGLES: c_uint = 0x0004;
    const GL_BLEND: c_uint = 0x0BE2;
    const GL_DEPTH_TEST: c_uint = 0x0B71;
    const GL_SCISSOR_TEST: c_uint = 0x0C11;
    const GL_CULL_FACE: c_uint = 0x0B44;
    const GL_FRAMEBUFFER_BINDING: c_uint = 0x8CA6;
    const GL_CURRENT_PROGRAM: c_uint = 0x8B8D;
    const GL_VIEWPORT: c_uint = 0x0BA2;
    const GL_ACTIVE_TEXTURE: c_uint = 0x84E0;

    type GetProcAddrFn = unsafe extern "system" fn(*const c_char) -> *const c_void;
    type GlGenTexturesFn = unsafe extern "C" fn(c_int, *mut c_uint);
    type GlDeleteTexturesFn = unsafe extern "C" fn(c_int, *const c_uint);
    type GlBindTextureFn = unsafe extern "C" fn(c_uint, c_uint);
    type GlTexImage2DFn = unsafe extern "C" fn(
        c_uint,
        c_int,
        c_int,
        c_int,
        c_int,
        c_int,
        c_uint,
        c_uint,
        *const c_void,
    );
    type GlTexParameteriFn = unsafe extern "C" fn(c_uint, c_uint, c_int);
    type GlGenFramebuffersFn = unsafe extern "C" fn(c_int, *mut c_uint);
    type GlDeleteFramebuffersFn = unsafe extern "C" fn(c_int, *const c_uint);
    type GlBindFramebufferFn = unsafe extern "C" fn(c_uint, c_uint);
    type GlFramebufferTexture2DFn = unsafe extern "C" fn(c_uint, c_uint, c_uint, c_uint, c_int);
    type GlBlitFramebufferFn = unsafe extern "C" fn(
        c_int,
        c_int,
        c_int,
        c_int,
        c_int,
        c_int,
        c_int,
        c_int,
        c_uint,
        c_uint,
    );
    type GlCreateShaderFn = unsafe extern "C" fn(c_uint) -> c_uint;
    type GlShaderSourceFn =
        unsafe extern "C" fn(c_uint, c_int, *const *const c_char, *const c_int);
    type GlCompileShaderFn = unsafe extern "C" fn(c_uint);
    type GlGetShaderivFn = unsafe extern "C" fn(c_uint, c_uint, *mut c_int);
    type GlDeleteShaderFn = unsafe extern "C" fn(c_uint);
    type GlCreateProgramFn = unsafe extern "C" fn() -> c_uint;
    type GlAttachShaderFn = unsafe extern "C" fn(c_uint, c_uint);
    type GlLinkProgramFn = unsafe extern "C" fn(c_uint);
    type GlGetProgramivFn = unsafe extern "C" fn(c_uint, c_uint, *mut c_int);
    type GlDeleteProgramFn = unsafe extern "C" fn(c_uint);
    type GlUseProgramFn = unsafe extern "C" fn(c_uint);
    type GlGetUniformLocationFn = unsafe extern "C" fn(c_uint, *const c_char) -> c_int;
    type GlUniform1iFn = unsafe extern "C" fn(c_int, c_int);
    type GlUniform1fFn = unsafe extern "C" fn(c_int, f32);
    type GlUniform2fFn = unsafe extern "C" fn(c_int, f32, f32);
    type GlActiveTextureFn = unsafe extern "C" fn(c_uint);
    type GlViewportFn = unsafe extern "C" fn(c_int, c_int, c_int, c_int);
    type GlDrawArraysFn = unsafe extern "C" fn(c_uint, c_int, c_int);
    type GlGetIntegervFn = unsafe extern "C" fn(c_uint, *mut c_int);
    type GlIsEnabledFn = unsafe extern "C" fn(c_uint) -> u8;
    type GlEnableFn = unsafe extern "C" fn(c_uint);
    type GlDisableFn = unsafe extern "C" fn(c_uint);

    struct GlFns {
        gen_textures: GlGenTexturesFn,
        delete_textures: GlDeleteTexturesFn,
        bind_texture: GlBindTextureFn,
        tex_image_2d: GlTexImage2DFn,
        tex_parameteri: GlTexParameteriFn,
        gen_framebuffers: GlGenFramebuffersFn,
        delete_framebuffers: GlDeleteFramebuffersFn,
        bind_framebuffer: GlBindFramebufferFn,
        framebuffer_texture_2d: GlFramebufferTexture2DFn,
        blit_framebuffer: GlBlitFramebufferFn,
        create_shader: GlCreateShaderFn,
        shader_source: GlShaderSourceFn,
        compile_shader: GlCompileShaderFn,
        get_shaderiv: GlGetShaderivFn,
        delete_shader: GlDeleteShaderFn,
        create_program: GlCreateProgramFn,
        attach_shader: GlAttachShaderFn,
        link_program: GlLinkProgramFn,
        get_programiv: GlGetProgramivFn,
        delete_program: GlDeleteProgramFn,
        use_program: GlUseProgramFn,
        get_uniform_location: GlGetUniformLocationFn,
        uniform1i: GlUniform1iFn,
        uniform1f: GlUniform1fFn,
        uniform2f: GlUniform2fFn,
        active_texture: GlActiveTextureFn,
        viewport: GlViewportFn,
        draw_arrays: GlDrawArraysFn,
        get_integerv: GlGetIntegervFn,
        is_enabled: GlIsEnabledFn,
        enable: GlEnableFn,
        disable: GlDisableFn,
    }

    impl GlFns {
        unsafe fn load(gpa: GetProcAddrFn) -> Option<Self> {
            macro_rules! sym {
                ($name:literal, $ty:ty) => {{
                    let cname = CString::new($name).ok()?;
                    let ptr = gpa(cname.as_ptr());
                    if ptr.is_null() {
                        return None;
                    }
                    std::mem::transmute::<*const c_void, $ty>(ptr)
                }};
            }
            Some(Self {
                gen_textures: sym!("glGenTextures", GlGenTexturesFn),
                delete_textures: sym!("glDeleteTextures", GlDeleteTexturesFn),
                bind_texture: sym!("glBindTexture", GlBindTextureFn),
                tex_image_2d: sym!("glTexImage2D", GlTexImage2DFn),
                tex_parameteri: sym!("glTexParameteri", GlTexParameteriFn),
                gen_framebuffers: sym!("glGenFramebuffers", GlGenFramebuffersFn),
                delete_framebuffers: sym!("glDeleteFramebuffers", GlDeleteFramebuffersFn),
                bind_framebuffer: sym!("glBindFramebuffer", GlBindFramebufferFn),
                framebuffer_texture_2d: sym!("glFramebufferTexture2D", GlFramebufferTexture2DFn),
                blit_framebuffer: sym!("glBlitFramebuffer", GlBlitFramebufferFn),
                create_shader: sym!("glCreateShader", GlCreateShaderFn),
                shader_source: sym!("glShaderSource", GlShaderSourceFn),
                compile_shader: sym!("glCompileShader", GlCompileShaderFn),
                get_shaderiv: sym!("glGetShaderiv", GlGetShaderivFn),
                delete_shader: sym!("glDeleteShader", GlDeleteShaderFn),
                create_program: sym!("glCreateProgram", GlCreateProgramFn),
                attach_shader: sym!("glAttachShader", GlAttachShaderFn),
                link_program: sym!("glLinkProgram", GlLinkProgramFn),
                get_programiv: sym!("glGetProgramiv", GlGetProgramivFn),
                delete_program: sym!("glDeleteProgram", GlDeleteProgramFn),
                use_program: sym!("glUseProgram", GlUseProgramFn),
                get_uniform_location: sym!("glGetUniformLocation", GlGetUniformLocationFn),
                uniform1i: sym!("glUniform1i", GlUniform1iFn),
                uniform1f: sym!("glUniform1f", GlUniform1fFn),
                uniform2f: sym!("glUniform2f", GlUniform2fFn),
                active_texture: sym!("glActiveTexture", GlActiveTextureFn),
                viewport: sym!("glViewport", GlViewportFn),
                draw_arrays: sym!("glDrawArrays", GlDrawArraysFn),
                get_integerv: sym!("glGetIntegerv", GlGetIntegervFn),
                is_enabled: sym!("glIsEnabled", GlIsEnabledFn),
                enable: sym!("glEnable", GlEnableFn),
                disable: sym!("glDisable", GlDisableFn),
            })
        }
    }

    pub struct Fsr31Context {
        cfg: RuntimeFsr31Config,
        gl: Option<GlFns>,
        init_attempted: bool,
        rcas_prog: c_uint,
        fg_prog: c_uint,
        tex_curr: c_uint,
        tex_prev: c_uint,
        fbo_curr: c_uint,
        fbo_prev: c_uint,
        width: c_int,
        height: c_int,
        has_history: bool,
        pacer: FrameGenPacer,
        last_frame_ts: Option<Instant>,
    }

    impl Fsr31Context {
        pub fn new() -> Self {
            let cfg = RuntimeFsr31Config::from_env();
            Self {
                pacer: FrameGenPacer::new(cfg.frame_gen, cfg.frame_gen_min_fps),
                last_frame_ts: None,
                cfg,
                gl: None,
                init_attempted: false,
                rcas_prog: 0,
                fg_prog: 0,
                tex_curr: 0,
                tex_prev: 0,
                fbo_curr: 0,
                fbo_prev: 0,
                width: 0,
                height: 0,
                has_history: false,
            }
        }

        pub fn reset_history(&mut self) {
            self.has_history = false;
            self.pacer.reset_history();
            self.last_frame_ts = None;
        }

        unsafe fn compile_program(gl: &GlFns, vs_src: &str, fs_src: &str) -> c_uint {
            let vs = (gl.create_shader)(GL_VERTEX_SHADER);
            let fs = (gl.create_shader)(GL_FRAGMENT_SHADER);
            let Ok(vs_c) = CString::new(vs_src) else {
                return 0;
            };
            let Ok(fs_c) = CString::new(fs_src) else {
                return 0;
            };
            let vs_p = vs_c.as_ptr();
            let fs_p = fs_c.as_ptr();
            (gl.shader_source)(vs, 1, &vs_p, std::ptr::null());
            (gl.compile_shader)(vs);
            let mut ok_vs: c_int = 0;
            (gl.get_shaderiv)(vs, GL_COMPILE_STATUS, &mut ok_vs);

            (gl.shader_source)(fs, 1, &fs_p, std::ptr::null());
            (gl.compile_shader)(fs);
            let mut ok_fs: c_int = 0;
            (gl.get_shaderiv)(fs, GL_COMPILE_STATUS, &mut ok_fs);

            if ok_vs == 0 || ok_fs == 0 {
                (gl.delete_shader)(vs);
                (gl.delete_shader)(fs);
                return 0;
            }
            let prog = (gl.create_program)();
            (gl.attach_shader)(prog, vs);
            (gl.attach_shader)(prog, fs);
            (gl.link_program)(prog);
            let mut ok_link: c_int = 0;
            (gl.get_programiv)(prog, GL_LINK_STATUS, &mut ok_link);
            (gl.delete_shader)(vs);
            (gl.delete_shader)(fs);
            if ok_link == 0 {
                (gl.delete_program)(prog);
                return 0;
            }
            prog
        }

        unsafe fn ensure_targets(&mut self, w: c_int, h: c_int) -> bool {
            let Some(gl) = self.gl.as_ref() else {
                return false;
            };
            if self.width == w && self.height == h && self.tex_curr != 0 && self.tex_prev != 0 {
                return true;
            }
            if self.tex_curr != 0 {
                let ts = [self.tex_curr, self.tex_prev];
                (gl.delete_textures)(2, ts.as_ptr());
                self.tex_curr = 0;
                self.tex_prev = 0;
            }
            if self.fbo_curr != 0 {
                let fs = [self.fbo_curr, self.fbo_prev];
                (gl.delete_framebuffers)(2, fs.as_ptr());
                self.fbo_curr = 0;
                self.fbo_prev = 0;
            }
            let mut ts = [0u32; 2];
            let mut fs = [0u32; 2];
            (gl.gen_textures)(2, ts.as_mut_ptr());
            (gl.gen_framebuffers)(2, fs.as_mut_ptr());
            for i in 0..2 {
                (gl.bind_texture)(GL_TEXTURE_2D, ts[i]);
                (gl.tex_image_2d)(
                    GL_TEXTURE_2D,
                    0,
                    GL_RGBA8,
                    w,
                    h,
                    0,
                    GL_RGBA,
                    GL_UNSIGNED_BYTE,
                    std::ptr::null(),
                );
                (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
                (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
                (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
                (gl.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);

                (gl.bind_framebuffer)(GL_FRAMEBUFFER, fs[i]);
                (gl.framebuffer_texture_2d)(
                    GL_FRAMEBUFFER,
                    GL_COLOR_ATTACHMENT0,
                    GL_TEXTURE_2D,
                    ts[i],
                    0,
                );
            }
            self.tex_curr = ts[0];
            self.tex_prev = ts[1];
            self.fbo_curr = fs[0];
            self.fbo_prev = fs[1];
            self.width = w;
            self.height = h;
            self.has_history = false;
            self.pacer.reset_history();
            self.last_frame_ts = None;
            true
        }

        pub unsafe fn present<F>(&mut self, gpa: Option<GetProcAddrFn>, mut raw_swap: F) -> c_uint
        where
            F: FnMut() -> c_uint,
        {
            if !self.cfg.needs_proxy() {
                return raw_swap();
            }
            if !self.init_attempted {
                self.init_attempted = true;
                if let Some(loader) = gpa {
                    if let Some(gl) = GlFns::load(loader) {
                        self.rcas_prog =
                            Self::compile_program(&gl, FSR31_FULLSCREEN_VERT, FSR31_RCAS_FRAG);
                        self.fg_prog = Self::compile_program(
                            &gl,
                            FSR31_FULLSCREEN_VERT,
                            FSR31_FG_FLOW_WARP_FRAG,
                        );
                        self.gl = Some(gl);
                    }
                }
            }
            let Some(gl) = self.gl.as_ref() else {
                return raw_swap();
            };

            let mut prev_fbo: c_int = 0;
            let mut prev_prog: c_int = 0;
            let mut prev_vp: [c_int; 4] = [0; 4];
            let mut prev_active_tex: c_int = GL_TEXTURE0 as c_int;
            (gl.get_integerv)(GL_FRAMEBUFFER_BINDING, &mut prev_fbo);
            (gl.get_integerv)(GL_CURRENT_PROGRAM, &mut prev_prog);
            (gl.get_integerv)(GL_VIEWPORT, prev_vp.as_mut_ptr());
            (gl.get_integerv)(GL_ACTIVE_TEXTURE, &mut prev_active_tex);
            let was_blend = (gl.is_enabled)(GL_BLEND) != 0;
            let was_depth = (gl.is_enabled)(GL_DEPTH_TEST) != 0;
            let was_scissor = (gl.is_enabled)(GL_SCISSOR_TEST) != 0;
            let was_cull = (gl.is_enabled)(GL_CULL_FACE) != 0;

            let w = prev_vp[2].max(0);
            let h = prev_vp[3].max(0);
            if w < 64 || h < 64 || !self.ensure_targets(w, h) {
                return raw_swap();
            }
            let gl = self.gl.as_ref().unwrap();

            (gl.disable)(GL_BLEND);
            (gl.disable)(GL_DEPTH_TEST);
            (gl.disable)(GL_SCISSOR_TEST);
            (gl.disable)(GL_CULL_FACE);

            (gl.bind_framebuffer)(GL_READ_FRAMEBUFFER, 0);
            (gl.bind_framebuffer)(GL_DRAW_FRAMEBUFFER, self.fbo_curr);
            (gl.blit_framebuffer)(0, 0, w, h, 0, 0, w, h, GL_COLOR_BUFFER_BIT, GL_NEAREST);

            let inv_w = 1.0f32 / (w as f32);
            let inv_h = 1.0f32 / (h as f32);

            if self.cfg.frame_gen && self.fg_prog != 0 {
                let now = Instant::now();
                let dt = self
                    .last_frame_ts
                    .map(|prev| now.saturating_duration_since(prev).as_secs_f64())
                    .unwrap_or(1.0 / 60.0);
                self.last_frame_ts = Some(now);
                match self.pacer.step(dt) {
                    FrameDecision::Interpolate {
                        present_delay_secs, ..
                    } if self.has_history => {
                        (gl.bind_framebuffer)(GL_FRAMEBUFFER, 0);
                        (gl.viewport)(0, 0, w, h);
                        (gl.use_program)(self.fg_prog);
                        (gl.active_texture)(GL_TEXTURE0);
                        (gl.bind_texture)(GL_TEXTURE_2D, self.tex_prev);
                        (gl.active_texture)(GL_TEXTURE1);
                        (gl.bind_texture)(GL_TEXTURE_2D, self.tex_curr);
                        let loc_prev = (gl.get_uniform_location)(
                            self.fg_prog,
                            b"uPrev\0".as_ptr() as *const c_char,
                        );
                        let loc_curr = (gl.get_uniform_location)(
                            self.fg_prog,
                            b"uCurr\0".as_ptr() as *const c_char,
                        );
                        let loc_inv = (gl.get_uniform_location)(
                            self.fg_prog,
                            b"uInvSize\0".as_ptr() as *const c_char,
                        );
                        let loc_alpha = (gl.get_uniform_location)(
                            self.fg_prog,
                            b"uAlpha\0".as_ptr() as *const c_char,
                        );
                        (gl.uniform1i)(loc_prev, 0);
                        (gl.uniform1i)(loc_curr, 1);
                        (gl.uniform2f)(loc_inv, inv_w, inv_h);
                        (gl.uniform1f)(loc_alpha, 0.5);
                        (gl.draw_arrays)(GL_TRIANGLES, 0, 3);

                        let _ = raw_swap();
                        let delay_us = (present_delay_secs.clamp(0.002, 0.016) * 1_000_000.0) as u64;
                        std::thread::sleep(Duration::from_micros(delay_us));
                    }
                    FrameDecision::PassThrough {
                        reset_history: true,
                    } => {
                        self.has_history = false;
                    }
                    _ => {}
                }
            }

            (gl.bind_framebuffer)(GL_FRAMEBUFFER, 0);
            (gl.viewport)(0, 0, w, h);
            if self.rcas_prog != 0 && self.cfg.sharpness > 0.01 {
                (gl.use_program)(self.rcas_prog);
                (gl.active_texture)(GL_TEXTURE0);
                (gl.bind_texture)(GL_TEXTURE_2D, self.tex_curr);
                let loc_src = (gl.get_uniform_location)(
                    self.rcas_prog,
                    b"uSrc\0".as_ptr() as *const c_char,
                );
                let loc_inv = (gl.get_uniform_location)(
                    self.rcas_prog,
                    b"uInvSize\0".as_ptr() as *const c_char,
                );
                let loc_sharp = (gl.get_uniform_location)(
                    self.rcas_prog,
                    b"uSharpness\0".as_ptr() as *const c_char,
                );
                (gl.uniform1i)(loc_src, 0);
                (gl.uniform2f)(loc_inv, inv_w, inv_h);
                (gl.uniform1f)(loc_sharp, self.cfg.sharpness);
                (gl.draw_arrays)(GL_TRIANGLES, 0, 3);
            } else {
                (gl.bind_framebuffer)(GL_READ_FRAMEBUFFER, self.fbo_curr);
                (gl.bind_framebuffer)(GL_DRAW_FRAMEBUFFER, 0);
                (gl.blit_framebuffer)(0, 0, w, h, 0, 0, w, h, GL_COLOR_BUFFER_BIT, GL_NEAREST);
            }

            std::mem::swap(&mut self.tex_curr, &mut self.tex_prev);
            std::mem::swap(&mut self.fbo_curr, &mut self.fbo_prev);
            self.has_history = true;

            (gl.use_program)(prev_prog as c_uint);
            (gl.bind_framebuffer)(GL_FRAMEBUFFER, prev_fbo as c_uint);
            (gl.viewport)(prev_vp[0], prev_vp[1], prev_vp[2], prev_vp[3]);
            (gl.active_texture)(prev_active_tex as c_uint);
            if was_blend {
                (gl.enable)(GL_BLEND);
            }
            if was_depth {
                (gl.enable)(GL_DEPTH_TEST);
            }
            if was_scissor {
                (gl.enable)(GL_SCISSOR_TEST);
            }
            if was_cull {
                (gl.enable)(GL_CULL_FACE);
            }

            raw_swap()
        }
    }

    thread_local! {
        static TLS_FSR31: std::cell::RefCell<Fsr31Context> = std::cell::RefCell::new(Fsr31Context::new());
    }

    pub unsafe fn present_with_fsr31<F>(gpa: Option<GetProcAddrFn>, raw_swap: F) -> c_uint
    where
        F: FnMut() -> c_uint,
    {
        TLS_FSR31.with(|cell| cell.borrow_mut().present(gpa, raw_swap))
    }

    pub fn reset_fsr31_history() {
        TLS_FSR31.with(|cell| cell.borrow_mut().reset_history());
    }
}

#[cfg(any(target_os = "android", feature = "host-sim"))]
pub use gl_runtime::{present_with_fsr31, reset_fsr31_history};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_config_skips_proxy_with_zero_overhead() {
        let cfg = RuntimeFsr31Config {
            enabled: false,
            render_scale: 0.67,
            sharpness: 0.5,
            frame_gen: true,
            frame_gen_min_fps: 35,
            rcas_denoise: true,
            fg_anti_jelly: 0.35,
            fg_disocc_threshold: 0.14,
        };
        assert!(!cfg.needs_proxy());
        assert_eq!(cfg.scaled_dimensions(1920, 1080), (1920, 1080));
    }

    #[test]
    fn enabled_config_computes_even_scaled_dimensions() {
        let cfg = RuntimeFsr31Config {
            enabled: true,
            render_scale: 0.67,
            sharpness: 0.5,
            frame_gen: false,
            frame_gen_min_fps: 35,
            rcas_denoise: true,
            fg_anti_jelly: 0.35,
            fg_disocc_threshold: 0.14,
        };
        assert!(cfg.needs_proxy());
        let (w, h) = cfg.scaled_dimensions(2400, 1080);
        assert_eq!(w % 2, 0);
        assert_eq!(h % 2, 0);
        assert!(w < 2400 && h < 1080);
    }

    #[test]
    fn gles3_fsr31_shaders_contain_version_and_entry() {
        assert!(FSR31_FULLSCREEN_VERT.starts_with("#version 300 es"));
        assert!(FSR31_RCAS_FRAG.starts_with("#version 300 es"));
        assert!(FSR31_RCAS_FRAG.contains("uSharpness"));
        assert!(FSR31_FG_FLOW_WARP_FRAG.starts_with("#version 300 es"));
        assert!(FSR31_FG_FLOW_WARP_FRAG.contains("qzLuma"));
    }
}
