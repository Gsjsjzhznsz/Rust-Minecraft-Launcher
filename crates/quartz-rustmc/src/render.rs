//! wgpu 渲染层：实例/Surface 装配（iOS CAMetalLayer、Android ANativeWindow）、
//! 管线（世界 + HUD）、纹理（程序化图集 + 内嵌字图集）、每帧绘制。
//!
//! 平台差异收敛在本模块：surface 创建分 iOS/Android 两条路径（surface_for_raw
//! 统一入口），引擎主循环（engine.rs）与平台无关。

use crate::fontmap::FontAtlas;
use crate::mesher::Vtx;
use bytemuck::{Pod, Zeroable};
use wgpu::util::{BufferInitDescriptor, DeviceExt};

const WORLD_WGSL: &str = include_str!("shaders/world.wgsl");
const HUD_WGSL: &str = include_str!("shaders/hud.wgsl");

/// HUD 顶点：pos2 + uv2（stride 16，与 shaders/hud.wgsl 对齐）。
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct HudVtx {
    pub pos: [f32; 2],
    pub uv: [f32; 2],
}

/// 世界渲染 uniform（96 字节，与 shaders/world.wgsl 对齐）。
#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub struct WorldUniforms {
    pub mvp: [f32; 16],
    pub fog: [f32; 4],
    pub sky: [f32; 4],
}

/// HUD uniform（80 字节）。
#[derive(Debug, Clone, Copy)]
#[repr(C)]
pub struct HudUniforms {
    pub mvp: [f32; 16],
    pub color: [f32; 4],
}

unsafe impl Pod for WorldUniforms {}
unsafe impl Zeroable for WorldUniforms {}
unsafe impl Pod for HudUniforms {}
unsafe impl Zeroable for HudUniforms {}

/// 一帧内待绘制的区块顶点缓冲引用。
pub struct ChunkDraw<'a> {
    pub buf: &'a wgpu::Buffer,
    pub verts: u32,
}

/// 离屏截帧像素统计（CI 像素级断言用：黑屏/花屏直接定论）。
#[derive(Debug, Clone, Copy)]
pub struct CaptureStats {
    /// RGB 和 > 30 的像素占比（0.0..=1.0）。
    pub nonblack_frac: f32,
    /// 独立 RGB 颜色数。
    pub colors: usize,
}

/// wgpu 实例（后端按平台收敛：iOS=Metal，Android=Vulkan|GLES，其余全开）。
pub fn make_instance() -> wgpu::Instance {
    let backends = if cfg!(target_os = "ios") {
        wgpu::Backends::METAL
    } else if cfg!(target_os = "android") {
        wgpu::Backends::VULKAN | wgpu::Backends::GL
    } else {
        wgpu::Backends::all()
    };
    wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends,
        ..Default::default()
    })
}

/// 平台句柄 → Surface（iOS：UiKit 视图口径；Android：ANativeWindow）。
pub fn surface_for_raw(
    instance: &wgpu::Instance,
    display: wgpu::rwh::RawDisplayHandle,
    window: wgpu::rwh::RawWindowHandle,
) -> Result<wgpu::Surface<'static>, String> {
    // SAFETY：句柄由壳层/系统递入，生命周期由调用方保证长于 Surface
    //（iOS：视图在 engine stop 后才由 ui_stop 摘除；Android：窗口句柄
    // 变化时整体重建 Gpu）。
    unsafe {
        instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle: display,
            raw_window_handle: window,
        })
    }
    .map_err(|e| format!("Surface 创建失败：{e}"))
}

/// GPU 上下文：设备/队列 + 两条管线 + 两套绑定 + 深度缓冲。
pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    world_pipeline: wgpu::RenderPipeline,
    hud_pipeline: wgpu::RenderPipeline,
    world_bg: wgpu::BindGroup,
    hud_bg: wgpu::BindGroup,
    world_ub: wgpu::Buffer,
    hud_ub: wgpu::Buffer,
    hud_vb: wgpu::Buffer,
    depth_view: wgpu::TextureView,
    #[allow(dead_code)]
    atlas_tex: wgpu::Texture,
    #[allow(dead_code)]
    font_tex: wgpu::Texture,
    pub screen: [u32; 2],
    pub backend: String,
}

impl Gpu {
    /// 初始化：适配器 → 设备 → surface 配置 → 纹理/管线/绑定。
    pub async fn new(
        instance: &wgpu::Instance,
        surface: wgpu::Surface<'static>,
        size: [u32; 2],
    ) -> Result<Gpu, String> {
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            })
            .await
            .ok_or("无可用 GPU 适配器（设备无 Metal/Vulkan/GLES 后端）")?;
        let backend = match adapter.get_info().backend {
            wgpu::Backend::Metal => "metal",
            wgpu::Backend::Vulkan => "vulkan",
            wgpu::Backend::Gl => "gl",
            wgpu::Backend::Dx12 => "dx12",
            _ => "other",
        };

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor::default(), None)
            .await
            .map_err(|e| format!("GPU 设备创建失败：{e}"))?;

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| *f == wgpu::TextureFormat::Bgra8Unorm)
            .or(caps
                .formats
                .iter()
                .copied()
                .find(|f| *f == wgpu::TextureFormat::Rgba8Unorm))
            .unwrap_or(caps.formats[0]);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size[0].max(1),
            height: size[1].max(1),
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
        };
        surface.configure(&device, &config);

        // —— 纹理：程序化图集 + 内嵌字图集 ——
        let atlas_data = crate::atlas::build_atlas_rgba();
        let atlas_tex = rgba_texture(
            &device,
            &queue,
            crate::atlas::ATLAS_SIZE,
            crate::atlas::ATLAS_SIZE,
            &atlas_data,
            "atlas",
        );
        let font = FontAtlas::shared();
        let (fw, fh) = font.size();
        let font_tex = rgba_texture(&device, &queue, fw, fh, font.rgba(), "font");

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("quartz-rustmc-sampler"),
            mag_filter: wgpu::FilterMode::Nearest, // 体素像素风
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::FilterMode::Nearest,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let font_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("quartz-rustmc-font-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Nearest,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });

        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("quartz-rustmc-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let world_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("world.wgsl"),
            source: wgpu::ShaderSource::Wgsl(WORLD_WGSL.into()),
        });
        let hud_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("hud.wgsl"),
            source: wgpu::ShaderSource::Wgsl(HUD_WGSL.into()),
        });

        let world_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("world-pl"),
            bind_group_layouts: &[&bgl],
            push_constant_ranges: &[],
        });
        let hud_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("hud-pl"),
            bind_group_layouts: &[&bgl],
            push_constant_ranges: &[],
        });

        let world_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("world-pipeline"),
            layout: Some(&world_layout),
            vertex: wgpu::VertexState {
                module: &world_module,
                entry_point: None,
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: 24,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x3,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 12,
                            shader_location: 1,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32,
                            offset: 20,
                            shader_location: 2,
                        },
                    ],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &world_module,
                entry_point: None,
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth24Plus,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let hud_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("hud-pipeline"),
            layout: Some(&hud_layout),
            vertex: wgpu::VertexState {
                module: &hud_module,
                entry_point: None,
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: 16,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 0,
                            shader_location: 0,
                        },
                        wgpu::VertexAttribute {
                            format: wgpu::VertexFormat::Float32x2,
                            offset: 8,
                            shader_location: 1,
                        },
                    ],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &hud_module,
                entry_point: None,
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            // v0.2.63 黑屏根修：hud-pipeline 与 world-pipeline 同在 main pass 里
            // 绘制（draw_frame 先世界后 HUD），而该 pass 挂了 Depth24Plus 深度
            // 附件 —— 管线 depth_stencil 为 None 时 wgpu 校验直接报
            // "Incompatible depth-stencil attachment format ... Some(Depth24Plus)
            // ... format None"（真机 quartz-crash.log 两案实锤），panic 钩子杀
            // 引擎线程 → 首帧未出即黑屏。修复：声明与 pass 一致的 Depth24Plus
            // 深度状态；HUD 是顶层覆盖层，比较恒过 + 不写深度（不遮挡世界，
            // alpha 混合语义不变）。
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth24Plus,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::Always,
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let world_ub = device.create_buffer_init(&BufferInitDescriptor {
            label: Some("world-ub"),
            contents: bytemuck::bytes_of(&WorldUniforms::zeroed()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let hud_ub = device.create_buffer_init(&BufferInitDescriptor {
            label: Some("hud-ub"),
            contents: bytemuck::bytes_of(&HudUniforms::zeroed()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        // HUD 动态顶点缓冲：固定容量（约 4K 字形四边形），超长截断。
        let hud_vb = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("hud-vb"),
            size: (64 * 1024) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let atlas_view = atlas_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let font_view = font_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let world_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("world-bg"),
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: world_ub.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&atlas_view),
                },
            ],
        });
        let hud_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("hud-bg"),
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: hud_ub.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&font_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&font_view),
                },
            ],
        });

        let depth = depth_texture(&device, config.width, config.height);

        Ok(Gpu {
            device,
            queue,
            surface,
            config,
            world_pipeline,
            hud_pipeline,
            world_bg,
            hud_bg,
            world_ub,
            hud_ub,
            hud_vb,
            depth_view: depth.1,
            atlas_tex,
            font_tex,
            screen: [size[0].max(1), size[1].max(1)],
            backend: backend.to_string(),
        })
    }

    /// 尺寸变化（旋转/分屏）；尺寸未变则 no-op。
    pub fn resize(&mut self, w: u32, h: u32) {
        let (w, h) = (w.max(1), h.max(1));
        if [w, h] == self.screen {
            return;
        }
        self.screen = [w, h];
        self.config.width = w;
        self.config.height = h;
        self.surface.configure(&self.device, &self.config);
        let depth = depth_texture(&self.device, w, h);
        self.depth_view = depth.1;
    }

    pub fn update_world_uniform(&self, u: &WorldUniforms) {
        self.queue
            .write_buffer(&self.world_ub, 0, bytemuck::bytes_of(u));
    }

    pub fn update_hud_uniform(&self, u: &HudUniforms) {
        self.queue
            .write_buffer(&self.hud_ub, 0, bytemuck::bytes_of(u));
    }

    /// 绘制一帧：世界（雾清屏）+ HUD。swapchain 失效返回 Err（调用方
    /// 下帧重试 / resize）。
    pub fn draw_frame(
        &mut self,
        chunks: &[ChunkDraw],
        hud: &[HudVtx],
        sky: [f32; 4],
    ) -> Result<(), String> {
        let frame = self
            .surface
            .get_current_texture()
            .map_err(|e| format!("swapchain：{e}"))?;
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        // HUD 顶点上传（容量截断）
        let hud_slice = hud_clamped(hud);
        if !hud_slice.is_empty() {
            let bytes = bytemuck::cast_slice(hud_slice);
            self.queue.write_buffer(&self.hud_vb, 0, bytes);
        }

        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame"),
            });
        self.record_main_pass(&mut enc, &view, &self.depth_view, chunks, hud_slice, sky);
        self.queue.submit([enc.finish()]);
        frame.present();
        Ok(())
    }

    /// main pass 记录（draw_frame 与 capture_frame_png 共用）：世界 + HUD
    /// 同 pass 绘制，清屏 = 天空色，深度 Depth24Plus 清 1.0 不回存。
    fn record_main_pass(
        &self,
        enc: &mut wgpu::CommandEncoder,
        color_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
        chunks: &[ChunkDraw],
        hud_slice: &[HudVtx],
        sky: [f32; 4],
    ) {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("main"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color_view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: sky[0] as f64,
                        g: sky[1] as f64,
                        b: sky[2] as f64,
                        a: sky[3] as f64,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });

        pass.set_pipeline(&self.world_pipeline);
        pass.set_bind_group(0, &self.world_bg, &[]);
        for c in chunks {
            if c.verts == 0 {
                continue;
            }
            pass.set_vertex_buffer(0, c.buf.slice(..));
            pass.draw(0..c.verts, 0..1);
        }

        if !hud_slice.is_empty() {
            pass.set_pipeline(&self.hud_pipeline);
            pass.set_bind_group(0, &self.hud_bg, &[]);
            pass.set_vertex_buffer(0, self.hud_vb.slice(..));
            pass.draw(0..hud_slice.len() as u32, 0..1);
        }
    }

    /// 离屏截帧：同管线/同 main pass 渲到无头纹理（COPY_SRC）并回读
    /// RGBA 编码 PNG 返回（附带像素统计）。桌面镜像测试（examples/mirror）
    /// 与 CI 像素级回归用——不依赖 X11 截图工具，黑屏/花屏直接看像素定论。
    pub fn capture_frame_png(
        &self,
        chunks: &[ChunkDraw],
        hud: &[HudVtx],
        sky: [f32; 4],
    ) -> Result<(Vec<u8>, CaptureStats), String> {
        let (w, h) = (self.screen[0].max(1), self.screen[1].max(1));
        let color = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("capture-color"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.config.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let color_view = color.create_view(&wgpu::TextureViewDescriptor::default());
        let depth = depth_texture(&self.device, w, h);

        let hud_slice = hud_clamped(hud);
        if !hud_slice.is_empty() {
            let bytes = bytemuck::cast_slice(hud_slice);
            self.queue.write_buffer(&self.hud_vb, 0, bytes);
        }

        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("capture"),
            });
        self.record_main_pass(&mut enc, &color_view, &depth.1, chunks, hud_slice, sky);

        // 回读：每行按 4 字节对齐 256（wgpu COPY 约束）
        let bpr = (w as usize * 4).div_ceil(256) * 256;
        let read = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("capture-read"),
            size: (bpr * h as usize) as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        enc.copy_texture_to_buffer(
            color.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &read,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bpr as u32),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([enc.finish()]);

        let (tx, rx) = std::sync::mpsc::channel();
        let slice = read.slice(..);
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        let _ = self.device.poll(wgpu::Maintain::Wait);
        rx.recv()
            .map_err(|e| format!("map 回执通道：{e}"))?
            .map_err(|e| format!("map：{e}"))?;
        let data = slice.get_mapped_range();

        // BGRA → RGBA（lavapipe/多数桌面交换链首选 Bgra8Unorm）
        let swizzle = matches!(
            self.config.format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        let mut rgba = vec![0u8; (w as usize) * (h as usize) * 4];
        let mut nonblack: u64 = 0;
        let mut colors = std::collections::HashSet::new();
        for y in 0..h as usize {
            let row = &data[y * bpr..y * bpr + (w as usize) * 4];
            let out = &mut rgba[y * (w as usize) * 4..(y + 1) * (w as usize) * 4];
            for x in 0..w as usize {
                let (p0, p1, p2, a) = (row[x * 4], row[x * 4 + 1], row[x * 4 + 2], row[x * 4 + 3]);
                let (r, g, b) = if swizzle { (p2, p1, p0) } else { (p0, p1, p2) };
                out[x * 4] = r;
                out[x * 4 + 1] = g;
                out[x * 4 + 2] = b;
                out[x * 4 + 3] = a;
                if u32::from(r) + u32::from(g) + u32::from(b) > 30 {
                    nonblack += 1;
                }
                colors.insert((u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b));
            }
        }
        drop(data);
        read.unmap();

        let mut out = std::io::Cursor::new(Vec::new());
        {
            let mut pe = png::Encoder::new(&mut out, w, h);
            pe.set_color(png::ColorType::Rgba);
            pe.set_depth(png::BitDepth::Eight);
            let mut wtr = pe.write_header().map_err(|e| format!("png 头：{e}"))?;
            wtr.write_image_data(&rgba)
                .map_err(|e| format!("png 数据：{e}"))?;
        }
        let total = (w as u64) * (h as u64);
        let stats = CaptureStats {
            nonblack_frac: nonblack as f32 / total.max(1) as f32,
            colors: colors.len(),
        };
        Ok((out.into_inner(), stats))
    }
}

/// HUD 顶点容量截断（固定 64KB 顶点缓冲，超长截断；draw/capture 共用）。
fn hud_clamped(hud: &[HudVtx]) -> &[HudVtx] {
    let max_v = (64 * 1024 / std::mem::size_of::<HudVtx>()) as usize;
    if hud.len() > max_v {
        &hud[..max_v]
    } else {
        hud
    }
}

/// RGBA8 纹理 + 直传数据。
fn rgba_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    w: u32,
    h: u32,
    data: &[u8],
    label: &str,
) -> wgpu::Texture {
    let size = wgpu::Extent3d {
        width: w,
        height: h,
        depth_or_array_layers: 1,
    };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        tex.as_image_copy(),
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(w * 4),
            rows_per_image: None,
        },
        size,
    );
    tex
}

/// 深度纹理（返回 (纹理, 视图)，视图存 Gpu、纹理字段保活）。
fn depth_texture(device: &wgpu::Device, w: u32, h: u32) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("depth"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth24Plus,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

/// 体素顶点缓冲构建（engine 上传用）。
pub fn chunk_vertex_buffer(device: &wgpu::Device, verts: &[Vtx]) -> wgpu::Buffer {
    device.create_buffer_init(&BufferInitDescriptor {
        label: Some("chunk-vb"),
        contents: bytemuck::cast_slice(verts),
        usage: wgpu::BufferUsages::VERTEX,
    })
}

/// Vtx 布局护栏：bytemuck cast 依赖 24 字节 stride（编译期断言）。
const _: () = {
    assert!(std::mem::size_of::<Vtx>() == 24);
    assert!(std::mem::size_of::<HudVtx>() == 16);
};
