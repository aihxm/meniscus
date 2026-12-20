//! Device, pipelines and the few GPU objects shared by every surface.

use crate::renderer::shaders;
use crate::renderer::warm::Warm;
use std::borrow::Cow;
use windows::Win32::Foundation::{LUID, POINT};
use windows::Win32::Graphics::DirectComposition::{DCompositionCreateDevice2, IDCompositionDesktopDevice};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};

pub const SURFACE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;
pub const BACKDROP_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgb10a2Unorm;
pub const WALLPAPER_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

pub struct Gpu {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub dcomp: IDCompositionDesktopDevice,
    pub luid: LUID,
    /// Only for drivers that need it.
    pub warm: Option<Warm>,
    /// A new surface has shown its first frame.
    pub newborn: std::cell::Cell<bool>,
    pub sampler: wgpu::Sampler,
    pub ui_layout: wgpu::BindGroupLayout,
    pub ui_pipeline: wgpu::RenderPipeline,
    pub region_layout: wgpu::BindGroupLayout,
    pub copy_layout: wgpu::BindGroupLayout,
    pub copy_pipeline: wgpu::RenderPipeline,
    pub down_pipeline: wgpu::RenderPipeline,
    pub wall_layout: wgpu::BindGroupLayout,
    pub wall_pipeline: wgpu::RenderPipeline,
    pub blit_layout: wgpu::BindGroupLayout,
    pub blit_pipeline: wgpu::RenderPipeline,
}

/// Adapter that drives the primary monitor. Using it avoids cross-adapter copies on hybrid laptops
/// and is a requirement for desktop duplication.
fn display_adapter() -> Option<LUID> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        let origin = POINT { x: 0, y: 0 };
        for i in 0.. {
            let adapter = factory.EnumAdapters1(i).ok()?;
            for j in 0.. {
                let Ok(output) = adapter.EnumOutputs(j) else { break };
                let r = output.GetDesc().ok()?.DesktopCoordinates;
                if r.left <= origin.x && r.right > origin.x && r.top <= origin.y && r.bottom > origin.y {
                    return Some(adapter.GetDesc1().ok()?.AdapterLuid);
                }
            }
        }
        None
    }
}

fn adapter_luid(a: &wgpu::Adapter) -> Option<LUID> {
    unsafe {
        let hal = a.as_hal::<wgpu::hal::api::Dx12>()?;
        Some(hal.raw_adapter().GetDesc1().ok()?.AdapterLuid)
    }
}

fn texture_entry(binding: u32, dim: wgpu::TextureViewDimension) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: dim,
            multisampled: false,
        },
        count: None,
    }
}

fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

impl Gpu {
    pub fn new() -> Result<Self, String> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::DX12;
        desc.flags =
            if cfg!(debug_assertions) { wgpu::InstanceFlags::VALIDATION } else { wgpu::InstanceFlags::empty() };
        desc.backend_options.dx12.shader_compiler = wgpu::Dx12Compiler::Fxc;
        // Frames are paced by the compositor clock, so acquiring must never block on latency.
        desc.backend_options.dx12.latency_waitable_object = wgpu::Dx12UseFrameLatencyWaitableObject::DontWait;
        let t = std::time::Instant::now();
        let instance = wgpu::Instance::new(desc);

        let wanted = display_adapter();
        let adapters = block_on(instance.enumerate_adapters(wgpu::Backends::DX12));
        let same = |a: &wgpu::Adapter| match (wanted, adapter_luid(a)) {
            (Some(w), Some(l)) => w.LowPart == l.LowPart && w.HighPart == l.HighPart,
            _ => false,
        };
        let index = adapters.iter().position(same).unwrap_or(0);
        let adapter = adapters.into_iter().nth(index).ok_or("No Direct3D 12 adapter was found.")?;
        let luid = adapter_luid(&adapter).unwrap_or_default();

        let found = t.elapsed();
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: None,
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
            // Small suballocation blocks: this app owns a handful of small textures and buffers.
            memory_hints: wgpu::MemoryHints::Manual { suballocated_device_memory_block_size: (2 << 20)..(8 << 20) },
            ..Default::default()
        }))
        .map_err(|e| format!("The graphics device could not be created: {e}"))?;

        let opened = t.elapsed();
        let warm = Warm::new(&adapter, &device, &queue);
        let dcomp: IDCompositionDesktopDevice = unsafe {
            DCompositionCreateDevice2(None::<&windows::core::IUnknown>)
                .map_err(|e| format!("DirectComposition is unavailable: {e}"))?
        };

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });

        let d2 = wgpu::TextureViewDimension::D2;
        let layout = |entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries })
        };
        let ui_layout = layout(&[
            uniform_entry(0),
            sampler_entry(1),
            texture_entry(2, d2),
            texture_entry(3, d2),
            texture_entry(4, wgpu::TextureViewDimension::D2Array),
        ]);
        let region_layout = layout(&[uniform_entry(0), texture_entry(1, d2), sampler_entry(2)]);
        let copy_layout = layout(&[uniform_entry(0), texture_entry(1, d2), sampler_entry(2), texture_entry(3, d2)]);
        let wall_layout = layout(&[uniform_entry(0)]);
        let blit_layout = layout(&[uniform_entry(0), texture_entry(1, d2), texture_entry(2, d2), sampler_entry(3)]);

        let module = |source: &'static str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: None,
                source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(source)),
            })
        };
        let pipeline = |m: &wgpu::ShaderModule,
                        l: &wgpu::BindGroupLayout,
                        fs: &str,
                        format: wgpu::TextureFormat,
                        blend: Option<wgpu::BlendState>,
                        buffers: &[Option<wgpu::VertexBufferLayout>],
                        strip: bool| {
            let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[Some(l)],
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: None,
                layout: Some(&pl),
                vertex: wgpu::VertexState {
                    module: m,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers,
                },
                primitive: wgpu::PrimitiveState {
                    topology: if strip {
                        wgpu::PrimitiveTopology::TriangleStrip
                    } else {
                        wgpu::PrimitiveTopology::TriangleList
                    },
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: m,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };

        let attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4,
            4 => Float32x4, 5 => Float32x4, 6 => Uint32x4];
        let instances = [Some(wgpu::VertexBufferLayout {
            array_stride: size_of::<crate::renderer::draw::Instance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &attrs,
        })];
        // Compiling the shaders is the longest part of the start, so every file gets its own thread.
        let (copy_pipeline, down_pipeline, wall_pipeline, blit_pipeline, ui_pipeline) = std::thread::scope(|s| {
            let copy = s
                .spawn(|| pipeline(&module(shaders::BLUR), &copy_layout, "fs_copy", BACKDROP_FORMAT, None, &[], false));
            let down = s.spawn(|| {
                pipeline(&module(shaders::BLUR), &region_layout, "fs_down", BACKDROP_FORMAT, None, &[], false)
            });
            let wall = s.spawn(|| {
                pipeline(&module(shaders::WALLPAPER), &wall_layout, "fs", WALLPAPER_FORMAT, None, &[], false)
            });
            let blit =
                s.spawn(|| pipeline(&module(shaders::BLIT), &blit_layout, "fs", SURFACE_FORMAT, None, &[], false));
            let blend = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
            let ui = pipeline(&module(shaders::UI), &ui_layout, "fs", SURFACE_FORMAT, blend, &instances, true);
            // A panic in one of them has already ended the process through the panic hook.
            (copy.join().unwrap(), down.join().unwrap(), wall.join().unwrap(), blit.join().unwrap(), ui)
        });

        let ms = |d: std::time::Duration| d.as_secs_f32() * 1000.0;
        let done = t.elapsed();
        crate::utils::log::info(format!(
            "graphics: adapter {:.0} ms, device {:.0} ms, shaders {:.0} ms",
            ms(found),
            ms(opened - found),
            ms(done - opened)
        ));
        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            dcomp,
            luid,
            warm,
            newborn: Default::default(),
            sampler,
            ui_layout,
            ui_pipeline,
            region_layout,
            copy_layout,
            copy_pipeline,
            down_pipeline,
            wall_layout,
            wall_pipeline,
            blit_layout,
            blit_pipeline,
        })
    }

    pub fn uniform_buffer(&self, size: usize) -> wgpu::Buffer {
        self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: size as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    pub fn texture(
        &self,
        w: u32,
        h: u32,
        mips: u32,
        format: wgpu::TextureFormat,
        usage: wgpu::TextureUsages,
    ) -> wgpu::Texture {
        self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
            mip_level_count: mips,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            texture_binding_view_dimension: None,
            format,
            usage,
            view_formats: &[],
        })
    }

    pub fn pass<'e>(enc: &'e mut wgpu::CommandEncoder, view: &wgpu::TextureView) -> wgpu::RenderPass<'e> {
        enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        })
    }

    /// Reads an RGBA8 or BGRA8 texture back. Used for saving the still wallpaper and diagnostics only.
    pub fn read_texture(&self, tex: &wgpu::Texture) -> Result<Vec<u8>, String> {
        let (w, h) = (tex.width(), tex.height());
        let stride = (w * 4).next_multiple_of(256);
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: stride as u64 * h as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            tex.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: None },
            },
            tex.size(),
        );
        self.queue.submit([enc.finish()]);
        buf.map_async(wgpu::MapMode::Read, .., |_| {});
        self.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| e.to_string())?;
        let data = buf.get_mapped_range(..).map_err(|e| e.to_string())?;
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for row in data.chunks(stride as usize).take(h as usize) {
            out.extend_from_slice(&row[..(w * 4) as usize]);
        }
        Ok(out)
    }
}

/// wgpu's native futures complete during polling, so a plain park loop is enough.
pub fn block_on<F: Future>(f: F) -> F::Output {
    struct Park(std::thread::Thread);
    impl std::task::Wake for Park {
        fn wake(self: std::sync::Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = std::sync::Arc::new(Park(std::thread::current())).into();
    let mut cx = std::task::Context::from_waker(&waker);
    let mut f = std::pin::pin!(f);
    loop {
        if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::park_timeout(std::time::Duration::from_millis(5));
    }
}
