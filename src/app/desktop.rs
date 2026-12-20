//! What belongs to one monitor: the wallpaper texture, the window that shows it behind the desktop
//! icons, and the live capture that replaces it as glass source while a window is in the way.

use super::presence::Edges;
use crate::config::settings::{Motion, Scene, Wallpaper as Settings};
use crate::platform::capture::{Capture, Method};
use crate::platform::presence::Presence;
use crate::platform::shell;
use crate::platform::window::Monitor;
use crate::renderer::animation::{Motion as Spr, Spring};
use crate::renderer::gpu::Gpu;
use crate::renderer::surface::{GpuSurface, Source};
use crate::renderer::wallpaper::Wallpaper;
use crate::utils::log;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, IsWindow, SW_HIDE, SW_SHOWNOACTIVATE, ShowWindow};

const FADE: f32 = 0.9;

struct Layer {
    hwnd: HWND,
    surface: GpuSurface,
    uniform: wgpu::Buffer,
}

impl Drop for Layer {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

pub struct Screen {
    pub mon: Monitor,
    wall: Wallpaper,
    wall_id: u64,
    old: Option<Wallpaper>,
    /// Progress of the cross-fade, 1 when there is none.
    fade: f32,
    layer: Option<Layer>,
    /// Clock of the moving wallpaper. Stands still whenever the wallpaper does.
    time: f32,
    amount: Spring,
    last: Instant,
    pub capture: Option<Capture>,
    /// Desktop Duplication did not work here, the windows are captured one by one instead.
    pub no_duplication: bool,
    /// No capture works here, the wallpaper stays the source.
    pub capture_failed: bool,
    /// Something behind the glass forbids capture.
    pub holes: bool,
    pub presence: Presence,
    /// Since when the full-screen program seems to be gone.
    pub leaving: Option<Instant>,
    /// The dock was called with its shortcut.
    pub summoned: bool,
    pub edges: Edges,
    /// Nothing of ours may stand here by itself.
    pub veiled: bool,
    /// Windows cover the wallpaper completely.
    pub covered: bool,
}

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Screen {
    pub fn new(gpu: &Gpu, mon: Monitor, set: &Settings) -> Self {
        let (w, h) = mon.size();
        let wall = Wallpaper::new(gpu, w, h);
        wall.render(gpu, set.scene, set.tone, 0.0, 0.0);
        let edges = Edges::new(mon.bounds);
        let mut s = Self {
            mon,
            wall,
            wall_id: next_id(),
            old: None,
            fade: 1.0,
            layer: None,
            time: 0.0,
            amount: Spring::new(0.0, Spr(1.6, 1.0)),
            last: Instant::now(),
            capture: None,
            no_duplication: false,
            capture_failed: false,
            holes: false,
            presence: Presence::Free,
            leaving: None,
            summoned: false,
            edges,
            veiled: false,
            covered: false,
        };
        // "My picture" needs no window: the wallpaper Windows shows is already the right one.
        if set.scene != Scene::Mine || crate::shell_mode::standalone() {
            s.show_layer(gpu);
        }
        s
    }

    fn show_layer(&mut self, gpu: &Gpu) {
        if self.layer.as_ref().is_some_and(|l| unsafe { IsWindow(Some(l.hwnd)).as_bool() }) {
            return;
        }
        self.layer = None;
        if crate::platform::window::unseen() {
            return;
        }
        let (w, h) = self.mon.size();
        let made = shell::create_desktop_window().map_err(|e| e.message()).and_then(|hwnd| {
            let surface = GpuSurface::new(gpu, hwnd, w, h, true);
            if surface.is_err() {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
            }
            surface.map(|surface| Layer { hwnd, surface, uniform: gpu.uniform_buffer(32) })
        });
        match made {
            Ok(l) => {
                let hwnd = l.hwnd;
                self.layer = Some(l);
                self.present(gpu);
                shell::place_desktop_window(hwnd, self.mon.bounds);
            }
            Err(e) => log::warn(format!(
                "The wallpaper window could not be created, the Windows wallpaper stays visible: {e}"
            )),
        }
    }

    pub fn window(&self) -> Option<HWND> {
        self.layer.as_ref().map(|l| l.hwnd)
    }

    /// Explorer has been restarted and took the window with it.
    pub fn renew_layer(&mut self, gpu: &Gpu, set: &Settings) {
        if set.scene != Scene::Mine {
            self.show_layer(gpu);
        }
    }

    fn start_fade(&mut self, gpu: &Gpu, motion: Motion) {
        let (w, h) = self.mon.size();
        let new = Wallpaper::new(gpu, w, h);
        let old = std::mem::replace(&mut self.wall, new);
        self.wall_id = next_id();
        if motion == Motion::Off || self.layer.is_none() {
            self.old = None;
            self.fade = 1.0;
        } else {
            self.old = Some(old);
            self.fade = 0.0;
        }
        self.last = Instant::now();
    }

    /// Another scene or colour was chosen.
    pub fn change(&mut self, gpu: &Gpu, set: &Settings, motion: Motion) {
        if set.scene == Scene::Mine {
            return; // Waits for the decoded picture, see `set_picture`.
        }
        self.start_fade(gpu, motion);
        self.wall.render(gpu, set.scene, set.tone, self.time, self.amount.value);
        self.show_layer(gpu);
        if let Some(l) = &self.layer {
            unsafe {
                let _ = ShowWindow(l.hwnd, SW_SHOWNOACTIVATE);
            }
        }
        self.present(gpu);
    }

    /// The user's own picture has been decoded. Our window steps aside once the glass uses it.
    pub fn set_picture(&mut self, gpu: &Gpu, rgba: &[u8]) {
        let (w, h) = self.mon.size();
        if rgba.len() != (w * h * 4) as usize {
            return;
        }
        self.start_fade(gpu, Motion::Off);
        self.wall.upload(gpu, rgba);
        if let Some(l) = self.layer.take() {
            unsafe {
                let _ = ShowWindow(l.hwnd, SW_HIDE);
            }
        }
    }

    pub fn fading(&self) -> bool {
        self.fade < 1.0
    }

    /// Should the wallpaper move right now?
    pub fn animates(&self, set: &Settings, motion: Motion) -> bool {
        (set.animated || self.amount.value > 0.002 && !self.amount.settled())
            && motion == Motion::Full
            && set.scene != Scene::Mine
            && self.layer.is_some()
            && !self.covered
            && self.presence != Presence::Fullscreen
    }

    /// Draws the next wallpaper frame. Returns true when the picture behind the glass changed.
    pub fn tick(&mut self, gpu: &Gpu, set: &Settings, motion: Motion) -> bool {
        let now = Instant::now();
        let dt = (now - self.last).min(Duration::from_millis(100)).as_secs_f32();
        self.last = now;
        let mut changed = false;
        if self.fading() {
            self.fade = (self.fade + dt / FADE).min(1.0);
            if self.fade >= 1.0 {
                self.old = None;
            }
        }
        if self.animates(set, motion) {
            // The scenes swell into motion and come to rest where they are.
            self.amount.target = if set.animated { 0.25 + 0.75 * set.intensity } else { self.amount.value };
            self.amount.step(dt);
            self.time += dt;
            self.wall.render(gpu, set.scene, set.tone, self.time, self.amount.value);
            changed = true;
        }
        self.present(gpu);
        changed
    }

    /// Time must not jump after a pause.
    pub fn resume(&mut self) {
        self.last = Instant::now();
    }

    fn present(&mut self, gpu: &Gpu) {
        let Some(layer) = &mut self.layer else { return };
        // Smooth in and out.
        let f = self.fade;
        let eased = f * f * (3.0 - 2.0 * f);
        let data = [1.0, 1.0, 0.0, 0.0, if f >= 1.0 { 1.0 } else { eased }, 0.0, 0.0, 0.0f32];
        gpu.queue.write_buffer(&layer.uniform, 0, bytemuck::cast_slice(&data));
        let old = self.old.as_ref().unwrap_or(&self.wall);
        let bind = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &gpu.blit_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: layer.uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&old.view) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&self.wall.view) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&gpu.sampler) },
            ],
        });
        let Some(frame) = layer.surface.acquire(gpu) else { return };
        let view = frame.texture.create_view(&Default::default());
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = Gpu::pass(&mut enc, &view);
            pass.set_pipeline(&gpu.blit_pipeline);
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, 0..1);
        }
        gpu.queue.submit([enc.finish()]);
        layer.surface.finish(gpu, frame);
    }

    pub fn picture(&self, gpu: &Gpu) -> Result<Vec<u8>, String> {
        gpu.read_texture(&self.wall.texture)
    }

    /// Glass source for a surface whose top-left corner is at `origin` in screen pixels.
    pub fn source(&self, origin: (i32, i32), live: bool) -> Source<'_> {
        let offset = ((origin.0 - self.mon.bounds.left) as f32, (origin.1 - self.mon.bounds.top) as f32);
        let wall = &self.wall.view;
        match self.capture.as_ref().filter(|_| live).and_then(|c| Some((c, c.view()?))) {
            Some((c, view)) => Source {
                view,
                size: c.size,
                offset,
                id: (c.source, self.wall_id),
                fill: wall,
                holes: self.holes || c.method == Method::Windows,
                masked: c.masked(),
            },
            None => {
                let (w, h) = self.mon.size();
                Source::whole(wall, (w as f32, h as f32), offset, self.wall_id)
            }
        }
    }
}
