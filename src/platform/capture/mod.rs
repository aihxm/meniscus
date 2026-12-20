//! Live pixels behind the glass.
//!
//! Two sources fill the same kind of texture, shared from Direct3D 11 to Direct3D 12:
//!
//! * `desktop`: Desktop Duplication, one copy of what the compositor put on the screen. Closest to the
//!   truth and cheapest. Our own windows have to be excluded from capture, or the glass would see itself,
//!   so recorders do not see them either.
//! * `windows`: Windows Graphics Capture of every single window behind the glass, put together here. Our own
//!   windows are simply not among them, so nothing has to be excluded and recordings show the glass.
//!   It runs in a process of its own, see `helper`.
//!
//! Either runs on a thread of its own, only while a window is behind a surface, and touches only the
//! rectangles behind our glass that really changed. No pixel ever reaches the processor.

mod blit;
mod desktop;
pub mod helper;
mod still;
pub mod windows;

use crate::platform::worker::{Message, post};
use crate::renderer::gpu::Gpu;
use ::windows::Win32::Foundation::*;
use ::windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use ::windows::Win32::Graphics::Direct3D11::*;
use ::windows::Win32::Graphics::Direct3D12::{ID3D12Fence, ID3D12Resource};
use ::windows::Win32::Graphics::Dxgi::Common::*;
use ::windows::Win32::Graphics::Dxgi::*;
use ::windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use ::windows::Win32::System::Threading::{CreateEventW, SetEvent};
use ::windows::Win32::UI::WindowsAndMessaging::GetWindowDisplayAffinity;
use ::windows::core::{Error, Interface, Result};
use blit::Blit;
pub use helper::stills;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Desktop,
    Windows,
}

/// A window behind the glass, in pixels of its monitor.
#[derive(Clone, Debug, PartialEq)]
pub struct Pane {
    pub hwnd: isize,
    pub frame: RECT,
    /// What the program allows: 0 for everything, see `SetWindowDisplayAffinity`.
    pub affinity: u32,
    /// Windows delivers black or nothing for it.
    pub protected: bool,
}

/// Whether the program of a window wants to keep it out of captures. Other values than 0 mean yes.
pub fn affinity(hwnd: isize) -> u32 {
    let mut a = 0;
    let read = unsafe { GetWindowDisplayAffinity(HWND(hwnd as _), &mut a) };
    if read.is_ok() { a } else { 0 }
}

/// What a capture has to say.
enum News {
    Frame {
        monitor: isize,
        value: u64,
        touched: Vec<RECT>,
        delay: u64,
    },
    /// A window has changed its mind about being captured.
    Protection,
}

struct Shared {
    /// This is the helper process: news go to the parent as lines of text.
    helper: bool,
    stop: AtomicBool,
    /// Value of the newest finished copy.
    frame: AtomicU64,
    /// Rectangles behind glass, relative to the monitor, in physical pixels.
    regions: Mutex<Vec<RECT>>,
    /// Windows behind glass, front to back.
    panes: Mutex<Vec<Pane>>,
    /// Set when regions or windows changed and have to be drawn even without an update.
    refresh: AtomicBool,
    /// Microseconds between two copies.
    interval: AtomicU64,
    /// Wakes a thread that waits for something to do.
    wake: isize,
    parts: Mutex<Option<Parts>>,
    /// Windows blacked something out in the newest picture of the desktop.
    masked: AtomicBool,
    stats: Stats,
}

impl Drop for Shared {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(HANDLE(self.wake as _));
        }
    }
}

impl Shared {
    fn new(wish: &Wish, helper: bool) -> Result<Arc<Self>> {
        let wake = unsafe { CreateEventW(None, false, false, None)? };
        Ok(Arc::new(Self {
            helper,
            stop: AtomicBool::new(false),
            frame: AtomicU64::new(0),
            regions: Mutex::new(Vec::new()),
            panes: Mutex::new(Vec::new()),
            refresh: AtomicBool::new(true),
            interval: AtomicU64::new(1_000_000 / wish.fps.max(1) as u64),
            wake: wake.0 as isize,
            parts: Mutex::new(None),
            masked: AtomicBool::new(false),
            stats: Stats::default(),
        }))
    }

    fn tell(&self, n: News) {
        match n {
            News::Protection if self.helper => println!("protection"),
            News::Protection => post(Message::ProtectionChanged),
            News::Frame { value, touched, delay, .. } if self.helper => {
                let parts: Vec<String> =
                    touched.iter().map(|r| format!("{} {} {} {}", r.left, r.top, r.right, r.bottom)).collect();
                println!("{value} {delay} {}|{}", self.stats.windows.load(Ordering::Relaxed), parts.join(";"));
            }
            News::Frame { monitor, value, touched, delay } => {
                self.frame.store(value, Ordering::Release);
                self.stats.copies.fetch_add(1, Ordering::Relaxed);
                self.stats.area.fetch_add((touched.iter().map(area).sum::<i64>() / 1000) as u64, Ordering::Relaxed);
                self.stats.delay.fetch_add(delay, Ordering::Relaxed);
                post(Message::Frame(monitor, touched));
            }
        }
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    fn regions(&self) -> Vec<RECT> {
        self.regions.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn panes(&self) -> Vec<Pane> {
        self.panes.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Programs forbid capture when they like, and Windows tells nobody. Looked at once a second, and only
    /// while new pictures arrive.
    fn watch(&self, checked: &mut Instant) {
        if checked.elapsed() >= Duration::from_secs(1) {
            *checked = Instant::now();
            if self.panes().iter().any(|p| affinity(p.hwnd) != p.affinity) {
                self.tell(News::Protection);
            }
        }
    }

    /// Waits until the next picture is due. Arrivals are tied to the refresh of the display, so a little
    /// too early is better than one refresh too late.
    fn pace(&self, last: &mut Instant) {
        let interval = Duration::from_micros(self.interval.load(Ordering::Relaxed).saturating_sub(2500));
        let spent = last.elapsed();
        if spent < interval {
            std::thread::sleep(interval - spent);
        }
        *last = Instant::now();
    }

    fn nudge(&self) {
        unsafe {
            let _ = SetEvent(HANDLE(self.wake as _));
        }
    }
}

/// What the capture has been doing, for `--dump`.
#[derive(Default)]
struct Stats {
    copies: AtomicU32,
    /// Thousands of pixels.
    area: AtomicU64,
    /// Microseconds from the screen to the finished copy.
    delay: AtomicU64,
    /// Windows that are captured one by one.
    windows: AtomicU32,
}

/// Objects the renderer needs, made on the capture thread.
struct Parts {
    view: wgpu::TextureView,
    fence: ID3D12Fence,
}

pub struct Capture {
    shared: Arc<Shared>,
    parts: Option<Parts>,
    /// The monitor in physical pixels. The texture may be smaller.
    pub size: (f32, f32),
    waited: u64,
    pub id: u64,
    /// Changes with the texture.
    pub source: u64,
    pub method: Method,
    pub detail: f32,
}

/// Everything a capture thread draws with. Created and used on that thread alone.
struct Target {
    device: ID3D11Device5,
    context: ID3D11DeviceContext4,
    texture: ID3D11Texture2D,
    view: ID3D11RenderTargetView,
    fence: ID3D11Fence,
    blit: Blit,
    /// Size of the monitor, and texels per pixel.
    size: (i32, i32),
    detail: f32,
    value: u64,
    monitor: isize,
}

/// Names for textures. Wallpapers count from 1.
static NEXT: AtomicU64 = AtomicU64::new(1 << 32);

#[derive(Clone, Copy)]
pub struct Wish {
    pub monitor: isize,
    pub size: (u32, u32),
    pub method: Method,
    pub fps: u32,
    /// Texels per pixel, 1 for the full resolution.
    pub detail: f32,
}

impl Capture {
    /// Returns at once. Until `view` has something, the wallpaper stays the source of the glass.
    pub fn start(gpu: &Gpu, wish: Wish) -> std::result::Result<Self, String> {
        let shared = Shared::new(&wish, false).map_err(|e| e.message())?;
        let out = Self {
            shared: shared.clone(),
            parts: None,
            size: (wish.size.0 as f32, wish.size.1 as f32),
            waited: 0,
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            source: NEXT.fetch_add(1, Ordering::Relaxed),
            method: wish.method,
            detail: wish.detail,
        };
        let (device, luid, id) = (gpu.device.clone(), (gpu.luid.LowPart, gpu.luid.HighPart), out.id);
        std::thread::Builder::new()
            .name("meniscus-glass".into())
            .stack_size(512 * 1024)
            .spawn(move || {
                let run = || -> Result<()> {
                    if wish.method == Method::Windows {
                        return helper::follow(&device, luid, &wish, &shared);
                    }
                    let (adapter, output) = find(LUID { LowPart: luid.0, HighPart: luid.1 }, wish.monitor)?;
                    let output =
                        output.ok_or_else(|| Error::new(E_FAIL, "this display belongs to another graphics adapter"))?;
                    let target = Target::new(&adapter, &wish)?;
                    let (texture, fence) = target.handles()?;
                    let (w, h) = texture_size(target.size, target.detail);
                    *shared.parts.lock().unwrap_or_else(|e| e.into_inner()) =
                        Some(open(&device, texture, fence, w, h)?);
                    desktop::run(target, output, &shared)
                };
                let reason = run().err().map(|e| e.message()).unwrap_or_default();
                if !shared.stopped() {
                    post(Message::CaptureEnded(wish.monitor, id, reason));
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(out)
    }

    pub fn set_regions(&self, regions: Vec<RECT>) {
        let mut r = self.shared.regions.lock().unwrap_or_else(|e| e.into_inner());
        if *r != regions {
            *r = regions;
            self.shared.refresh.store(true, Ordering::Release);
            self.shared.nudge();
        }
    }

    pub fn set_panes(&self, panes: Vec<Pane>) {
        let mut p = self.shared.panes.lock().unwrap_or_else(|e| e.into_inner());
        if *p != panes {
            // For the desktop only the windows matter that leave a hole in it.
            let same = |l: &[Pane]| l.iter().filter(|p| p.protected).cloned().collect::<Vec<_>>();
            let redraw = self.method == Method::Windows || same(&p) != same(&panes);
            *p = panes;
            if redraw {
                self.shared.refresh.store(true, Ordering::Release);
                self.shared.nudge();
            }
        }
    }

    pub fn set_rate(&self, fps: u32) {
        let new = 1_000_000 / fps.max(1) as u64;
        if self.shared.interval.swap(new, Ordering::Relaxed) != new && self.method == Method::Windows {
            self.shared.refresh.store(true, Ordering::Release);
            self.shared.nudge();
        }
    }

    /// The texture, once the first copy has been handed over.
    pub fn view(&self) -> Option<&wgpu::TextureView> {
        self.parts.as_ref().filter(|_| self.waited > 0).map(|p| &p.view)
    }

    /// Windows left something out of the picture and painted it black.
    pub fn masked(&self) -> bool {
        self.shared.masked.load(Ordering::Relaxed)
    }

    /// Makes the next submission wait on the GPU for the newest copy.
    pub fn sync(&mut self, gpu: &Gpu) {
        let v = self.shared.frame.load(Ordering::Acquire);
        if v <= self.waited {
            return;
        }
        // A helper that took over brings a new texture along.
        if let Some(p) = self.shared.parts.lock().unwrap_or_else(|e| e.into_inner()).take() {
            self.parts = Some(p);
            self.source = NEXT.fetch_add(1, Ordering::Relaxed);
        }
        let Some(p) = &self.parts else { return };
        self.waited = v;
        unsafe {
            if let Some(q) = gpu.queue.as_hal::<wgpu::hal::api::Dx12>() {
                q.add_wait_fence(p.fence.clone(), v);
            }
        }
    }

    /// How many windows are captured one by one.
    pub fn sources(&self) -> u32 {
        self.shared.stats.windows.load(Ordering::Relaxed)
    }

    /// Copies, pixels per copy and milliseconds from the screen to the copy, since the last call.
    pub fn report(&self) -> (u32, f32, f32) {
        let s = &self.shared.stats;
        let n = s.copies.swap(0, Ordering::Relaxed);
        let (area, delay) = (s.area.swap(0, Ordering::Relaxed) as f32, s.delay.swap(0, Ordering::Relaxed) as f32);
        let k = n.max(1) as f32;
        (n, area * 1000.0 / k, delay / 1000.0 / k)
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        self.shared.nudge();
    }
}

/// The adapter our renderer runs on, and the output of the monitor when it belongs to that adapter.
fn find(luid: LUID, monitor: isize) -> Result<(IDXGIAdapter1, Option<IDXGIOutput1>)> {
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory1()?;
        let adapter: IDXGIAdapter1 = factory.EnumAdapterByLuid(luid)?;
        for i in 0.. {
            let Ok(o) = adapter.EnumOutputs(i) else { break };
            if o.GetDesc()?.Monitor.0 as isize == monitor {
                let o = o.cast()?;
                return Ok((adapter, Some(o)));
            }
        }
        Ok((adapter, None))
    }
}

impl Target {
    fn new(adapter: &IDXGIAdapter1, wish: &Wish) -> Result<Self> {
        unsafe {
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
            let device: ID3D11Device5 = device.unwrap().cast()?;
            let context: ID3D11DeviceContext4 = context.unwrap().cast()?;
            let detail = wish.detail.clamp(0.2, 1.0);
            let (w, h) = texture_size((wish.size.0 as i32, wish.size.1 as i32), detail);

            let mut texture = None;
            device.CreateTexture2D(
                &D3D11_TEXTURE2D_DESC {
                    Width: w,
                    Height: h,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Usage: D3D11_USAGE_DEFAULT,
                    BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
                    CPUAccessFlags: 0,
                    MiscFlags: (D3D11_RESOURCE_MISC_SHARED.0 | D3D11_RESOURCE_MISC_SHARED_NTHANDLE.0) as u32,
                },
                None,
                Some(&mut texture),
            )?;
            let texture: ID3D11Texture2D = texture.unwrap();
            let mut view = None;
            device.CreateRenderTargetView(&texture, None, Some(&mut view))?;
            let mut fence = None;
            device.CreateFence(0, D3D11_FENCE_FLAG_SHARED, &mut fence)?;
            let fence: ID3D11Fence = fence.unwrap();
            let blit = Blit::new(&device)?;
            Ok(Self {
                device,
                context,
                texture,
                view: view.unwrap(),
                fence,
                blit,
                size: (wish.size.0 as i32, wish.size.1 as i32),
                detail,
                value: 0,
                monitor: wish.monitor,
            })
        }
    }

    /// Texture and fence, for somebody else to open. Whoever opens them closes the handles.
    fn handles(&self) -> Result<(HANDLE, HANDLE)> {
        unsafe {
            let texture =
                self.texture.cast::<IDXGIResource1>()?.CreateSharedHandle(None, DXGI_SHARED_RESOURCE_READ.0, None)?;
            Ok((texture, self.fence.CreateSharedHandle(None, GENERIC_ALL.0, None)?))
        }
    }

    /// Hands what was drawn to the renderer. `seen` is when it was on the screen, in counter ticks.
    fn finish(&mut self, s: &Shared, touched: Vec<RECT>, seen: i64) -> Result<()> {
        unsafe {
            self.value += 1;
            self.context.Signal(&self.fence, self.value)?;
            self.context.Flush();
        }
        s.tell(News::Frame { monitor: self.monitor, value: self.value, touched, delay: since(seen) });
        Ok(())
    }
}

fn texture_size((w, h): (i32, i32), detail: f32) -> (u32, u32) {
    (((w as f32 * detail).ceil() as u32).max(1), ((h as f32 * detail).ceil() as u32).max(1))
}

fn frequency() -> i64 {
    let mut f = 0i64;
    unsafe {
        let _ = QueryPerformanceFrequency(&mut f);
    }
    f.max(1)
}

/// Microseconds since a moment of the performance counter. Nothing for moments that make no sense.
fn since(ticks: i64) -> u64 {
    let mut now = 0i64;
    unsafe {
        let _ = QueryPerformanceCounter(&mut now);
    }
    let us = (now - ticks).max(0) as f64 * 1.0e6 / frequency() as f64;
    if ticks > 0 && us < 1.0e6 { us as u64 } else { 0 }
}

/// Opens the texture and the fence in Direct3D 12.
fn open(device: &wgpu::Device, texture: HANDLE, fence: HANDLE, w: u32, h: u32) -> Result<Parts> {
    unsafe {
        let hal = device.as_hal::<wgpu::hal::api::Dx12>().ok_or_else(|| Error::new(E_FAIL, "no Direct3D 12 device"))?;
        let d12 = hal.raw_device();
        let mut resource: Option<ID3D12Resource> = None;
        let opened = d12.OpenSharedHandle(texture, &mut resource);
        let mut fence12: Option<ID3D12Fence> = None;
        let opened = opened.and_then(|_| d12.OpenSharedHandle(fence, &mut fence12));
        let _ = CloseHandle(texture);
        let _ = CloseHandle(fence);
        opened?;
        drop(hal);

        let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
        let format = wgpu::TextureFormat::Bgra8Unorm;
        let dim = wgpu::TextureDimension::D2;
        // SAFETY: the resource comes from the same device, and `w`, `h` and the format are those it was made with.
        let hal_texture = wgpu::hal::dx12::Device::texture_from_raw(resource.unwrap(), format, dim, size, 1, 1, None);
        // Read-only for Direct3D 12 and promoted implicitly, so no state transition is ever needed.
        let texture = device.create_texture_from_hal::<wgpu::hal::api::Dx12>(
            hal_texture,
            &wgpu::TextureDescriptor {
                label: None,
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: dim,
                texture_binding_view_dimension: None,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::TextureUses::RESOURCE,
            true,
        );
        Ok(Parts { view: texture.create_view(&Default::default()), fence: fence12.unwrap() })
    }
}

// ------------------------------------------------------------------------------- rectangles

fn area(r: &RECT) -> i64 {
    (r.right - r.left).max(0) as i64 * (r.bottom - r.top).max(0) as i64
}

pub fn cut(a: &RECT, b: &RECT) -> Option<RECT> {
    let r = RECT {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    };
    (r.right > r.left && r.bottom > r.top).then_some(r)
}

fn join(a: &RECT, b: &RECT) -> RECT {
    RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}

/// What is left of `r` under `cover`: up to four rectangles.
fn without(r: &RECT, cover: &RECT) -> Vec<RECT> {
    let Some(c) = cut(r, cover) else { return vec![*r] };
    let all = [
        RECT { bottom: c.top, ..*r },
        RECT { top: c.bottom, ..*r },
        RECT { top: c.top, bottom: c.bottom, right: c.left, ..*r },
        RECT { top: c.top, bottom: c.bottom, left: c.right, ..*r },
    ];
    all.into_iter().filter(|r| area(r) > 0).collect()
}

/// The parts of `r` that none of `covers` hides.
pub fn visible(r: &RECT, covers: &[RECT]) -> Vec<RECT> {
    covers.iter().fold(vec![*r], |left, c| left.iter().flat_map(|l| without(l, c)).collect())
}

/// What can be seen of windows that forbid capture.
fn holes(panes: &[Pane]) -> Vec<RECT> {
    let frames: Vec<RECT> = panes.iter().map(|p| p.frame).collect();
    panes.iter().enumerate().filter(|(_, p)| p.protected).flat_map(|(i, p)| visible(&p.frame, &frames[..i])).collect()
}

/// The parts of `regions` that `changes` touch. Many small changes inside one region become one
/// rectangle, because every copy has a price of its own.
fn affected(regions: &[RECT], changes: &[RECT]) -> Vec<RECT> {
    const MOST: usize = 6;
    let mut out = Vec::new();
    for r in regions {
        let hits: Vec<RECT> = changes.iter().filter_map(|c| cut(r, c)).collect();
        if hits.len() > MOST || hits.iter().map(area).sum::<i64>() * 10 > area(r) * 7 {
            out.extend(hits.into_iter().reduce(|a, b| join(&a, &b)));
        } else {
            out.extend(hits);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn only_changed_parts_behind_glass_are_copied() {
        let dock = r(100, 900, 900, 1000);
        assert!(affected(&[dock], &[r(0, 0, 50, 50)]).is_empty());
        assert_eq!(affected(&[dock], &[r(0, 950, 200, 2000)]), vec![r(100, 950, 200, 1000)]);
        // A change of the whole screen costs exactly the region.
        assert_eq!(affected(&[dock], &[r(0, 0, 4000, 4000)]), vec![dock]);
    }

    #[test]
    fn many_small_changes_become_one_copy() {
        let region = r(0, 0, 1000, 100);
        let many: Vec<RECT> = (0..20).map(|i| r(i * 20, 10, i * 20 + 5, 15)).collect();
        assert_eq!(affected(&[region], &many), vec![r(0, 10, 385, 15)]);
    }

    #[test]
    fn a_hole_is_only_what_shows_of_a_protected_window() {
        let pane = |frame, protected| Pane { hwnd: 1, frame, affinity: 0, protected };
        let film = r(0, 0, 100, 100);
        assert_eq!(holes(&[pane(film, true)]), vec![film]);
        assert!(holes(&[pane(r(-5, -5, 200, 200), false), pane(film, true)]).is_empty());
        let left = holes(&[pane(r(20, 20, 50, 50), false), pane(film, true)]);
        assert_eq!(left.iter().map(area).sum::<i64>(), 100 * 100 - 30 * 30);
        // A window behind the film hides nothing of it.
        assert_eq!(holes(&[pane(film, true), pane(r(0, 0, 500, 500), false)]), vec![film]);
    }
}
