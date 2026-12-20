//! Wallpaper: procedural scenes or a decoded picture, kept as one texture per monitor size.
//! That texture is both what the desktop shows and what the glass refracts.

use crate::config::settings::{Scene, Tone};
use crate::renderer::gpu::{Gpu, WALLPAPER_FORMAT};
use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct WallUniform {
    size: [f32; 2],
    time: f32,
    amount: f32,
    palette: [[f32; 4]; 4],
    scene: [u32; 4],
}

/// Cavity, unlit body, lit body, highlight.
pub fn palette(tone: Tone) -> [[f32; 4]; 4] {
    let h = |c: u32| [((c >> 16) & 255) as f32 / 255.0, ((c >> 8) & 255) as f32 / 255.0, (c & 255) as f32 / 255.0, 1.0];
    match tone {
        Tone::Silver => [h(0x000000), h(0x34343A), h(0x6E6E78), h(0xD9DAE2)],
        Tone::Teal => [h(0x000B12), h(0x0B4F68), h(0x4FA3C4), h(0xD6EFF8)],
        Tone::Cobalt => [h(0x02040F), h(0x152C78), h(0x4C7BE0), h(0xD8E4FF)],
        Tone::Copper => [h(0x080302), h(0x4A2418), h(0xB4714E), h(0xFBE3D0)],
    }
}

pub struct Wallpaper {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    uniform: wgpu::Buffer,
    bind: wgpu::BindGroup,
}

impl Wallpaper {
    pub fn new(gpu: &Gpu, w: u32, h: u32) -> Self {
        let texture = gpu.texture(
            w,
            h,
            1,
            WALLPAPER_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
        );
        let view = texture.create_view(&Default::default());
        let uniform = gpu.uniform_buffer(size_of::<WallUniform>());
        let bind = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &gpu.wall_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }],
        });
        Self { texture, view, uniform, bind }
    }

    pub fn render(&self, gpu: &Gpu, scene: Scene, tone: Tone, time: f32, amount: f32) {
        let size = [self.texture.width() as f32, self.texture.height() as f32];
        self.render_as(gpu, scene, tone, time, amount, size);
    }

    /// Renders as if the picture had `size` pixels. Used for small previews of any shape.
    pub fn render_as(&self, gpu: &Gpu, scene: Scene, tone: Tone, time: f32, amount: f32, size: [f32; 2]) {
        let u = WallUniform { size, time, amount, palette: palette(tone), scene: [scene.shader_index(), 0, 0, 0] };
        gpu.queue.write_buffer(&self.uniform, 0, bytemuck::bytes_of(&u));
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = Gpu::pass(&mut enc, &self.view);
            pass.set_pipeline(&gpu.wall_pipeline);
            pass.set_bind_group(0, &self.bind, &[]);
            pass.draw(0..3, 0..1);
        }
        gpu.queue.submit([enc.finish()]);
    }

    /// Uploads a decoded picture that already has exactly this texture's size.
    pub fn upload(&self, gpu: &Gpu, rgba: &[u8]) {
        gpu.queue.write_texture(
            self.texture.as_image_copy(),
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(self.texture.width() * 4),
                rows_per_image: None,
            },
            self.texture.size(),
        );
    }
}
