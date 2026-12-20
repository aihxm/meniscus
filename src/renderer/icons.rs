//! Application icons, album art and previews: one texture array with a full mip chain per layer.

use crate::renderer::gpu::Gpu;
use std::collections::HashMap;

pub const SIZE: u32 = 128;
const LAYERS: u32 = 96;
const MIPS: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct IconRef {
    pub layer: u32,
    /// The picture does not fill a rounded square by itself and looks best on a plate.
    pub plate: bool,
}

/// Premultiplied RGBA, SIZE x SIZE, with every mip level behind it.
pub struct IconPixels {
    pub levels: Vec<Vec<u8>>,
    pub plate: bool,
}

impl IconPixels {
    /// `rgba` must be premultiplied and SIZE x SIZE.
    pub fn new(rgba: Vec<u8>) -> Self {
        let plate = !fills_square(&rgba);
        let mut levels = vec![rgba];
        let mut n = SIZE as usize;
        while n > 1 {
            let src = levels.last().unwrap();
            let m = n / 2;
            let mut dst = vec![0u8; m * m * 4];
            for y in 0..m {
                for x in 0..m {
                    for c in 0..4 {
                        let at = |dx: usize, dy: usize| src[((y * 2 + dy) * n + x * 2 + dx) * 4 + c] as u32;
                        dst[(y * m + x) * 4 + c] = ((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8;
                    }
                }
            }
            levels.push(dst);
            n = m;
        }
        Self { levels, plate }
    }
}

/// Looks at opacity along an inner rounded-square outline. Icons that are already tiles cover it.
fn fills_square(px: &[u8]) -> bool {
    let n = SIZE as i32;
    let solid = |x: i32, y: i32| px[((y * n + x) * 4 + 3) as usize] > 200;
    let lo = (n as f32 * 0.085) as i32;
    let hi = n - 1 - lo;
    let mut hit = 0;
    let mut all = 0;
    for i in (n * 22 / 100)..(n * 78 / 100) {
        for (x, y) in [(i, lo), (i, hi), (lo, i), (hi, i)] {
            all += 1;
            hit += solid(x, y) as i32;
        }
    }
    hit * 100 >= all * 92
}

struct Entry {
    icon: IconRef,
    used: u32,
}

pub struct IconStore {
    texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    queue: wgpu::Queue,
    entries: HashMap<u64, Entry>,
    free: Vec<u32>,
    clock: u32,
}

impl IconStore {
    pub fn new(gpu: &Gpu) -> Self {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: LAYERS },
            mip_level_count: MIPS,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            texture_binding_view_dimension: None,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        Self {
            texture,
            view,
            queue: gpu.queue.clone(),
            entries: HashMap::new(),
            free: (0..LAYERS).rev().collect(),
            clock: 0,
        }
    }

    pub fn get(&mut self, key: u64) -> Option<IconRef> {
        self.clock += 1;
        let e = self.entries.get_mut(&key)?;
        e.used = self.clock;
        Some(e.icon)
    }

    pub fn insert(&mut self, key: u64, px: &IconPixels) {
        let layer = if let Some(e) = self.entries.get(&key) {
            e.icon.layer
        } else if let Some(l) = self.free.pop() {
            l
        } else {
            let Some(oldest) = self.entries.iter().min_by_key(|(_, e)| e.used).map(|(k, _)| *k) else { return };
            self.entries.remove(&oldest).unwrap().icon.layer
        };
        for (level, data) in px.levels.iter().enumerate().take(MIPS as usize) {
            let n = SIZE >> level;
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.texture,
                    mip_level: level as u32,
                    origin: wgpu::Origin3d { x: 0, y: 0, z: layer },
                    aspect: wgpu::TextureAspect::All,
                },
                data,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(n * 4), rows_per_image: None },
                wgpu::Extent3d { width: n, height: n, depth_or_array_layers: 1 },
            );
        }
        self.clock += 1;
        self.entries.insert(key, Entry { icon: IconRef { layer, plate: px.plate }, used: self.clock });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_are_told_apart_from_free_shapes() {
        let n = SIZE as usize;
        let full = vec![255u8; n * n * 4];
        assert!(!IconPixels::new(full).plate);
        let mut disc = vec![0u8; n * n * 4];
        for y in 0..n {
            for x in 0..n {
                let (dx, dy) = (x as f32 - 63.5, y as f32 - 63.5);
                if dx * dx + dy * dy < 56.0 * 56.0 {
                    disc[(y * n + x) * 4 + 3] = 255;
                }
            }
        }
        let icon = IconPixels::new(disc);
        assert!(icon.plate);
        assert_eq!(icon.levels.len(), 8);
        assert_eq!(icon.levels[7].len(), 4);
    }
}
