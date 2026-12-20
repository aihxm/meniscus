//! One DirectComposition surface with its backdrop pyramid. Draws a whole component in one pass.

use crate::renderer::draw::DrawList;
use crate::renderer::gpu::{BACKDROP_FORMAT, Gpu, SURFACE_FORMAT};
use crate::renderer::materials::{COUNT, Material};
use bytemuck::{Pod, Zeroable};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::DirectComposition::{IDCompositionTarget, IDCompositionVisual2};
use windows::core::Interface;

const LEVELS: u32 = 6;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Globals {
    pub size: [f32; 2],
    pub scale: f32,
    pub time: f32,
    /// Anchor x, y, scale, opacity.
    pub xform: [f32; 4],
    pub backdrop: [f32; 4],
    /// Direction towards the light, pointer position.
    pub light: [f32; 4],
    /// Pointer strength, reveal, unused, text contrast.
    pub misc: [f32; 4],
    pub materials: [Material; COUNT],
}

/// What lies behind the glass: the wallpaper or the live capture, always one texture per monitor.
pub struct Source<'a> {
    pub view: &'a wgpu::TextureView,
    pub size: (f32, f32),
    /// Top-left corner of the surface inside the source, in source pixels.
    pub offset: (f32, f32),
    /// Changes whenever another texture is meant.
    pub id: (u64, u64),
    /// The wallpaper, for places the source does not show.
    pub fill: &'a wgpu::TextureView,
    /// Transparent places of the source are to be filled.
    pub holes: bool,
    /// Perfect black may be something Windows would not show.
    pub masked: bool,
}

impl<'a> Source<'a> {
    /// A source that shows everything, like the wallpaper itself.
    pub fn whole(view: &'a wgpu::TextureView, size: (f32, f32), offset: (f32, f32), id: u64) -> Self {
        Self { view, size, offset, id: (id, 0), fill: view, holes: false, masked: false }
    }
}

struct Backdrop {
    size: (u32, u32),
    pad: f32,
    views: Vec<wgpu::TextureView>,
    all: wgpu::TextureView,
    copy_uniform: wgpu::Buffer,
    copy_bind: Option<((u64, u64), wgpu::BindGroup)>,
    down_binds: Vec<wgpu::BindGroup>,
}

impl Backdrop {
    fn new(gpu: &Gpu, w: u32, h: u32, pad: f32) -> Self {
        let size = (w + pad as u32 * 2, h + pad as u32 * 2);
        let levels = LEVELS.min(size.0.min(size.1).ilog2());
        let texture = gpu.texture(
            size.0,
            size.1,
            levels,
            BACKDROP_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let views: Vec<_> = (0..levels)
            .map(|l| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: l,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let down_binds = (1..levels)
            .map(|l| {
                let (pw, ph) = ((size.0 >> (l - 1)).max(1), (size.1 >> (l - 1)).max(1));
                let u = gpu.uniform_buffer(32);
                let data = [0.0, 0.0, 1.0, 1.0, 1.0 / pw as f32, 1.0 / ph as f32, 0.0, 0.0f32];
                gpu.queue.write_buffer(&u, 0, bytemuck::cast_slice(&data));
                region_bind(gpu, &u, &views[l as usize - 1], None)
            })
            .collect();
        Self {
            size,
            pad,
            all: texture.create_view(&Default::default()),
            views,
            copy_uniform: gpu.uniform_buffer(32),
            copy_bind: None,
            down_binds,
        }
    }

    fn update(&mut self, gpu: &Gpu, enc: &mut wgpu::CommandEncoder, src: &Source) {
        if self.copy_bind.as_ref().is_none_or(|(id, _)| *id != src.id) {
            self.copy_bind = Some((src.id, region_bind(gpu, &self.copy_uniform, src.view, Some(src.fill))));
        }
        let data = [
            (src.offset.0 - self.pad) / src.size.0,
            (src.offset.1 - self.pad) / src.size.1,
            self.size.0 as f32 / src.size.0,
            self.size.1 as f32 / src.size.1,
            1.0 / src.size.0,
            1.0 / src.size.1,
            src.holes as u32 as f32,
            src.masked as u32 as f32,
        ];
        gpu.queue.write_buffer(&self.copy_uniform, 0, bytemuck::cast_slice(&data));
        for (l, view) in self.views.iter().enumerate() {
            let mut pass = Gpu::pass(enc, view);
            if l == 0 {
                pass.set_pipeline(&gpu.copy_pipeline);
                pass.set_bind_group(0, self.copy_bind.as_ref().map(|b| &b.1), &[]);
            } else {
                pass.set_pipeline(&gpu.down_pipeline);
                pass.set_bind_group(0, &self.down_binds[l - 1], &[]);
            }
            pass.draw(0..3, 0..1);
        }
    }
}

fn region_bind(
    gpu: &Gpu,
    uniform: &wgpu::Buffer,
    view: &wgpu::TextureView,
    fill: Option<&wgpu::TextureView>,
) -> wgpu::BindGroup {
    let mut entries = vec![
        wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() },
        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(view) },
        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&gpu.sampler) },
    ];
    entries.extend(fill.map(|f| wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(f) }));
    let layout = if fill.is_some() { &gpu.copy_layout } else { &gpu.region_layout };
    gpu.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout, entries: &entries })
}

/// Draws one component into any texture of the surface format.
pub struct Painter {
    globals: wgpu::Buffer,
    instances: wgpu::Buffer,
    backdrop: Option<Backdrop>,
    bind: Option<wgpu::BindGroup>,
}

pub struct GpuSurface {
    surface: wgpu::Surface<'static>,
    _target: IDCompositionTarget,
    _visual: IDCompositionVisual2,
    config: wgpu::SurfaceConfiguration,
    painter: Painter,
    /// The compositor only picks up a new swap chain, or one with new buffers, at a commit.
    committed: bool,
}

/// Views of the two atlases.
pub struct Atlases<'a> {
    pub glyphs: &'a wgpu::TextureView,
    pub icons: &'a wgpu::TextureView,
}

impl Painter {
    pub fn new(gpu: &Gpu) -> Self {
        Self {
            globals: gpu.uniform_buffer(size_of::<Globals>()),
            instances: instance_buffer(gpu, 128),
            backdrop: None,
            bind: None,
        }
    }

    fn forget_size(&mut self) {
        self.backdrop = None;
        self.bind = None;
    }

    /// Uploads everything and refreshes the backdrop when needed. Call `draw` afterwards.
    pub fn prepare(
        &mut self,
        gpu: &Gpu,
        enc: &mut wgpu::CommandEncoder,
        (w, h): (u32, u32),
        dl: &DrawList,
        globals: &mut Globals,
        source: &Source,
        backdrop_dirty: bool,
        atlases: &Atlases,
    ) {
        let pad = (40.0 * dl.scale).round();
        let fresh = self.backdrop.is_none();
        let backdrop = self.backdrop.get_or_insert_with(|| Backdrop::new(gpu, w, h, pad));
        let changed = backdrop.copy_bind.as_ref().is_none_or(|(id, _)| *id != source.id);

        globals.size = [w as f32, h as f32];
        globals.scale = dl.scale;
        globals.backdrop = [backdrop.pad, backdrop.pad, 1.0 / backdrop.size.0 as f32, 1.0 / backdrop.size.1 as f32];
        gpu.queue.write_buffer(&self.globals, 0, bytemuck::bytes_of(globals));

        let bytes: &[u8] = bytemuck::cast_slice(&dl.items);
        if bytes.len() as u64 > self.instances.size() {
            self.instances = instance_buffer(gpu, dl.items.len().next_power_of_two());
        }
        if !bytes.is_empty() {
            gpu.queue.write_buffer(&self.instances, 0, bytes);
        }
        if self.bind.is_none() {
            self.bind = Some(gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &gpu.ui_layout,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: self.globals.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&gpu.sampler) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&backdrop.all) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(atlases.glyphs) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::TextureView(atlases.icons) },
                ],
            }));
        }
        if backdrop_dirty || fresh || changed {
            backdrop.update(gpu, enc, source);
        }
    }

    pub fn draw(&self, gpu: &Gpu, enc: &mut wgpu::CommandEncoder, target: &wgpu::TextureView, dl: &DrawList) {
        let mut pass = Gpu::pass(enc, target);
        pass.set_pipeline(&gpu.ui_pipeline);
        pass.set_bind_group(0, self.bind.as_ref(), &[]);
        pass.set_vertex_buffer(0, self.instances.slice(..));
        pass.draw(0..4, 0..dl.items.len() as u32);
    }
}

impl GpuSurface {
    pub fn new(gpu: &Gpu, hwnd: HWND, w: u32, h: u32, opaque: bool) -> Result<Self, String> {
        unsafe {
            let target = gpu.dcomp.CreateTargetForHwnd(hwnd, true).map_err(|e| format!("composition target: {e}"))?;
            let visual = gpu.dcomp.CreateVisual().map_err(|e| format!("composition visual: {e}"))?;
            target.SetRoot(&visual).map_err(|e| format!("composition root: {e}"))?;
            let surface = gpu
                .instance
                .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CompositionVisual(visual.as_raw()))
                .map_err(|e| format!("surface: {e}"))?;
            let mut config = surface
                .get_default_config(&gpu.adapter, w.max(1), h.max(1))
                .ok_or("the display adapter cannot present to this surface")?;
            config.format = SURFACE_FORMAT;
            config.usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
            config.present_mode = wgpu::PresentMode::Mailbox;
            config.alpha_mode =
                if opaque { wgpu::CompositeAlphaMode::Opaque } else { wgpu::CompositeAlphaMode::PreMultiplied };
            config.desired_maximum_frame_latency = 1;
            config.view_formats.clear();
            surface.configure(&gpu.device, &config);
            Ok(Self { surface, _target: target, _visual: visual, config, painter: Painter::new(gpu), committed: false })
        }
    }

    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    pub fn resize(&mut self, gpu: &Gpu, w: u32, h: u32) {
        if self.size() != (w.max(1), h.max(1)) {
            self.config.width = w.max(1);
            self.config.height = h.max(1);
            self.surface.configure(&gpu.device, &self.config);
            self.painter.forget_size();
            self.committed = false;
        }
    }

    pub fn acquire(&mut self, gpu: &Gpu) -> Option<wgpu::SurfaceTexture> {
        for _ in 0..2 {
            match self.surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => return Some(t),
                wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                    self.surface.configure(&gpu.device, &self.config);
                    self.committed = false;
                }
                _ => return None,
            }
        }
        None
    }

    pub fn finish(&mut self, gpu: &Gpu, frame: wgpu::SurfaceTexture) {
        gpu.queue.present(frame);
        if !self.committed {
            self.committed = true;
            gpu.newborn.set(true);
            unsafe {
                if let Err(e) = gpu.dcomp.Commit() {
                    crate::utils::log::warn(format!("composition commit: {}", e.message()));
                }
            }
        }
    }

    /// Returns false when the frame could not be presented and should be tried again.
    pub fn render(
        &mut self,
        gpu: &Gpu,
        dl: &DrawList,
        globals: &mut Globals,
        source: &Source,
        backdrop_dirty: bool,
        atlases: &Atlases,
    ) -> bool {
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        let size = self.size();
        self.painter.prepare(gpu, &mut enc, size, dl, globals, source, backdrop_dirty, atlases);
        let Some(frame) = self.acquire(gpu) else {
            gpu.queue.submit([enc.finish()]);
            return false;
        };
        self.painter.draw(gpu, &mut enc, &frame.texture.create_view(&Default::default()), dl);
        gpu.queue.submit([enc.finish()]);
        self.finish(gpu, frame);
        true
    }
}

fn instance_buffer(gpu: &Gpu, n: usize) -> wgpu::Buffer {
    gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (n * size_of::<crate::renderer::draw::Instance>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}
