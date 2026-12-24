//! The ray-marched mouse: camera maths, uniforms and the wgpu pipeline.

use eframe::wgpu;
use glam::{Vec3, vec3};

/// Point the camera orbits around (roughly the centre of the mouse).
pub const PIVOT: Vec3 = vec3(0.7, 2.3, 0.0);
/// The view the window opens on: 45 degrees round to the thumb side, 23 up.
pub const DEFAULT_YAW: f32 = 0.785;
pub const DEFAULT_PITCH: f32 = 0.401;
pub const DEFAULT_ZOOM: f32 = 1.05;
pub const DEFAULT_DIST: f32 = 40.0;

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    /// Radians around the vertical axis. 0 looks at the front of the mouse.
    pub yaw: f32,
    pub pitch: f32,
    pub dist: f32,
    pub target: Vec3,
    /// 1 / tan(fov_y / 2)
    pub focal: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self { yaw: DEFAULT_YAW, pitch: DEFAULT_PITCH, dist: DEFAULT_DIST, target: PIVOT, focal: 4.3 }
    }
}

pub struct Basis {
    pub eye: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub fwd: Vec3,
}

impl Camera {
    pub fn basis(&self) -> Basis {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let dir = vec3(sy * cp, sp, cy * cp);
        let eye = self.target + dir * self.dist;
        let fwd = -dir;
        // Stay well defined when looking straight down or up.
        let right = vec3(cy, 0.0, -sy);
        let up = right.cross(fwd).normalize();
        Basis { eye, right, up, fwd }
    }

    /// Project a point to normalised device coordinates (x right, y up).
    pub fn project(&self, p: Vec3, aspect: f32) -> [f32; 2] {
        let b = self.basis();
        let v = p - b.eye;
        let z = v.dot(b.fwd).max(1e-3);
        [v.dot(b.right) * self.focal / (z * aspect), v.dot(b.up) * self.focal / z]
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Uniforms {
    cam_pos: [f32; 4],
    cam_right: [f32; 4],
    cam_up: [f32; 4],
    cam_fwd: [f32; 4],
    viewport: [f32; 4],
    state: [f32; 4],
    bg_a: [f32; 4],
    bg_b: [f32; 4],
    accent: [f32; 4],
    shadow: [f32; 4],
    body: [f32; 4],
    anchors: [[f32; 4]; 12],
}

pub struct FrameParams {
    pub camera: Camera,
    pub size_px: [f32; 2],
    pub time: f32,
    pub hovered: u8,
    pub selected: u8,
    pub pressed_mask: u32,
    /// Shell and highlight colours as 0xRRGGBB.
    pub body: u32,
    pub accent: u32,
    /// Centre and edge colours of the radial backdrop, as 0xRRGGBB.
    pub backdrop: [u32; 2],
    pub debug_anchors: Vec<Vec3>,
}

pub fn srgb(hex: u32) -> [f32; 4] {
    let ch = |v: u32| {
        let c = (v & 0xff) as f32 / 255.0;
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    [ch(hex >> 16), ch(hex >> 8), ch(hex), 1.0]
}

pub const LIGHT_BACKDROP: [u32; 2] = [0xEEF0F2, 0xC3C8D0];
pub const ACCENT: u32 = 0xFFC81F;
pub const BODY: u32 = 0x3C3D3F;

pub fn build_uniforms(p: &FrameParams, gamma_out: bool) -> Uniforms {
    let b = p.camera.basis();
    let aspect = p.size_px[0] / p.size_px[1].max(1.0);
    // The mouse hovers; its shadow lands on an imaginary table below it.
    let floor = p.camera.project(vec3(PIVOT.x, -4.6, 0.0), aspect);
    let scale = DEFAULT_DIST / p.camera.dist;
    let strength = 0.2 * ((p.camera.pitch - 0.06) / 0.35).clamp(0.0, 1.0);
    let mut anchors = [[0.0; 4]; 12];
    for (slot, a) in anchors.iter_mut().zip(&p.debug_anchors) {
        *slot = [a.x, a.y, a.z, 1.0];
    }
    Uniforms {
        cam_pos: [b.eye.x, b.eye.y, b.eye.z, p.camera.focal],
        cam_right: [b.right.x, b.right.y, b.right.z, aspect],
        cam_up: [b.up.x, b.up.y, b.up.z, p.time],
        cam_fwd: [b.fwd.x, b.fwd.y, b.fwd.z, if gamma_out { 1.0 } else { 0.0 }],
        viewport: [p.size_px[0], p.size_px[1], 0.0, if p.debug_anchors.is_empty() { 0.0 } else { 1.0 }],
        state: [p.hovered as f32, p.selected as f32, p.pressed_mask as f32, (p.time * 3.0).sin()],
        bg_a: srgb(p.backdrop[0]),
        bg_b: srgb(p.backdrop[1]),
        accent: srgb(p.accent),
        shadow: [floor[0], floor[1], 0.62 * scale, strength],
        body: srgb(p.body),
        anchors,
    }
}

pub struct SceneRenderer {
    pipeline: wgpu::RenderPipeline,
    bind_group: wgpu::BindGroup,
    ubuf: wgpu::Buffer,
    gamma_out: bool,
}

impl SceneRenderer {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("mouse shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });
        let ubuf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mouse uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mouse bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mouse bg"),
            layout: &bgl,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: ubuf.as_entire_binding() }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mouse layout"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("mouse pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self { pipeline, bind_group, ubuf, gamma_out: !format.is_srgb() }
    }

    pub fn upload(&self, queue: &wgpu::Queue, params: &FrameParams) {
        let u = build_uniforms(params, self.gamma_out);
        queue.write_buffer(&self.ubuf, 0, bytemuck::bytes_of(&u));
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// Render a contact sheet of views to a PNG without opening a window.
pub fn render_png(
    path: &str,
    w: u32,
    h: u32,
    views: &[(f32, f32)],
    cols: u32,
    state: (u8, u8, u32),
    colours: (u32, u32),
    anchors: &[Vec3],
    dist: f32,
    icon: bool,
) {
    let instance = wgpu::Instance::default();
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        .expect("no GPU adapter");
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("no GPU device");
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let scene = SceneRenderer::new(&device, format);

    let cols = cols.max(1);
    let rows = (views.len() as u32).div_ceil(cols);
    let mut sheet = vec![0u8; (w * cols * h * rows * 4) as usize];
    let row_bytes = (w * 4).div_ceil(256) * 256;

    for (i, (yaw, pitch)) in views.iter().enumerate() {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());
        let camera = Camera { yaw: yaw.to_radians(), pitch: pitch.to_radians(), dist, ..Default::default() };
        scene.upload(
            &queue,
            &FrameParams {
                camera,
                size_px: [w as f32, h as f32],
                time: 0.0,
                hovered: state.0,
                selected: state.1,
                pressed_mask: state.2,
                body: colours.0,
                accent: colours.1,
                backdrop: LIGHT_BACKDROP,
                debug_anchors: anchors.to_vec(),
            },
        );
        let buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (row_bytes * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            scene.draw(&mut pass);
        }
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row_bytes), rows_per_image: Some(h) },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        queue.submit([enc.finish()]);
        let slice = buf.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        device.poll(wgpu::PollType::wait_indefinitely()).expect("gpu poll");
        let data = slice.get_mapped_range().expect("map range");
        let (cx, cy) = (i as u32 % cols, i as u32 / cols);
        for y in 0..h {
            let src = &data[(y * row_bytes) as usize..(y * row_bytes + w * 4) as usize];
            let dst = (((cy * h + y) * w * cols + cx * w) * 4) as usize;
            sheet[dst..dst + (w * 4) as usize].copy_from_slice(src);
        }
    }

    if icon {
        // macOS app icon shape: a rounded square inset from the canvas edge.
        let (sw, sh) = ((w * cols) as f32, (h * rows) as f32);
        let half = sw.min(sh) * 0.402;
        let radius = half * 0.45;
        for y in 0..(h * rows) {
            for x in 0..(w * cols) {
                let qx = (x as f32 + 0.5 - sw / 2.0).abs() - half + radius;
                let qy = (y as f32 + 0.5 - sh / 2.0).abs() - half + radius;
                // superellipse corner for the continuous curve Apple uses
                let d = if qx > 0.0 && qy > 0.0 { (qx.powf(2.6) + qy.powf(2.6)).powf(1.0 / 2.6) - radius } else { qx.max(qy) - radius };
                let a = (0.5 - d).clamp(0.0, 1.0);
                let i = ((y * w * cols + x) * 4) as usize;
                for c in 0..3 {
                    sheet[i + c] = (sheet[i + c] as f32 * a) as u8;
                }
                sheet[i + 3] = (255.0 * a) as u8;
            }
        }
    }

    let file = std::fs::File::create(path).expect("create png");
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w * cols, h * rows);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().expect("png header");
    writer.write_image_data(&sheet).expect("png data");
}
