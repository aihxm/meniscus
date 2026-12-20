//! The windows behind the glass, one by one, through Windows Graphics Capture.
//!
//! Every window delivers its own picture whenever it changes. They are laid over each other here, back
//! to front, where they stand on the screen. Where no window is, the result stays transparent and the
//! renderer fills in the wallpaper. A window that forbids capture delivers nothing, so the wallpaper
//! takes its place instead of a black hole.
//!
//! This is the body of the helper process, see `helper`.

use super::blit::Picture;
use super::{Shared, Target, affected, cut, frequency};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Graphics::Capture::*;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_MODE_ROTATION_IDENTITY;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects};
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::core::{Interface, Result, factory};

const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;

pub fn supported() -> bool {
    GraphicsCaptureSession::IsSupported().unwrap_or(false)
}

pub(super) fn item(hwnd: isize) -> Result<GraphicsCaptureItem> {
    let interop = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
    unsafe { interop.CreateForWindow(HWND(hwnd as _)) }
}

/// Closes with the last one who waits for it.
struct Signal(HANDLE);

// SAFETY: an event handle may be used from any thread. It is closed once, by `Drop`.
unsafe impl Send for Signal {}
unsafe impl Sync for Signal {}

impl Drop for Signal {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// One window and its stream of pictures.
struct Live {
    hwnd: isize,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    size: SizeInt32,
    /// The newest picture. It stays until the next one is there, because other windows may have to be
    /// drawn over it again.
    frame: Option<Direct3D11CaptureFrame>,
    view: Option<ID3D11ShaderResourceView>,
    /// How much of the texture the picture fills.
    used: (f32, f32),
}

impl Live {
    fn new(hwnd: isize, device: &IDirect3DDevice, arrived: Arc<Signal>, interval: u64) -> Result<Self> {
        let item = item(hwnd)?;
        let size = item.Size()?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(device, FORMAT, 2, size)?;
        pool.FrameArrived(&TypedEventHandler::new(move |_, _| unsafe { SetEvent(arrived.0) }))?;
        let session = pool.CreateCaptureSession(&item)?;
        // Neither the pointer nor the coloured frame belongs behind glass. Older versions of Windows 11
        // do not know all of these.
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetIsBorderRequired(false);
        let _ = session.SetDirtyRegionMode(GraphicsCaptureDirtyRegionMode::ReportOnly);
        let _ = session.SetMinUpdateInterval(TimeSpan { Duration: interval as i64 * 10 });
        session.StartCapture()?;
        Ok(Self { hwnd, pool, session, size, frame: None, view: None, used: (1.0, 1.0) })
    }

    /// Takes the newest picture. Returns what changed inside of the window, and when it was on screen.
    fn advance(&mut self, d11: &ID3D11Device5, device: &IDirect3DDevice) -> Result<Option<(Vec<RECT>, i64)>> {
        let mut changed: Option<(Vec<RECT>, i64)> = None;
        while let Ok(f) = self.pool.TryGetNextFrame() {
            let size = f.ContentSize()?;
            let texture: ID3D11Texture2D =
                unsafe { f.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()? };
            let all = RECT { left: 0, top: 0, right: size.Width, bottom: size.Height };
            let whole = self.view.is_none() || size != self.size;
            let mut parts: Vec<RECT> = match f.DirtyRegions() {
                Ok(l) if !whole => l
                    .into_iter()
                    .map(|r| RECT { left: r.X, top: r.Y, right: r.X + r.Width, bottom: r.Y + r.Height })
                    .collect(),
                _ => vec![all],
            };
            // The clock of the performance counter, in units of 100 ns.
            let at = (f.SystemRelativeTime()?.Duration as i128 * frequency() as i128 / 10_000_000) as i64;
            let (mut d, mut view) = (D3D11_TEXTURE2D_DESC::default(), None);
            unsafe {
                texture.GetDesc(&mut d);
                d11.CreateShaderResourceView(&texture, None, Some(&mut view))?;
            }
            self.used =
                ((size.Width as f32 / d.Width as f32).min(1.0), (size.Height as f32 / d.Height as f32).min(1.0));
            self.view = view;
            if let Some(old) = self.frame.replace(f) {
                let _ = old.Close();
            }
            match &mut changed {
                Some((l, when)) => {
                    l.append(&mut parts);
                    *when = at;
                }
                None => changed = Some((parts, at)),
            }
            if size != self.size && size.Width > 0 && size.Height > 0 {
                self.size = size;
                self.pool.Recreate(device, FORMAT, 2, size)?;
            }
        }
        Ok(changed)
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.view = None;
        if let Some(f) = self.frame.take() {
            let _ = f.Close();
        }
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

/// Graphics memory the closed streams may leave behind before a fresh process takes over.
const MOST_WASTE: i64 = 300 << 20;

/// Returns true when the process is worn out and should be replaced.
pub(super) fn run(mut t: Target, s: &Shared) -> Result<bool> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let device: IDirect3DDevice =
        unsafe { CreateDirect3D11DeviceFromDXGIDevice(&t.device.cast::<IDXGIDevice>()?)?.cast()? };
    let arrived = Arc::new(Signal(unsafe { CreateEventW(None, false, false, None)? }));
    let mut live: Vec<Live> = Vec::new();
    // Windows that cannot be captured are asked only once.
    let mut refused: Vec<isize> = Vec::new();
    let mut waste = 0;
    let mut drawn = false;
    let mut last = Instant::now() - Duration::from_secs(1);
    let mut checked = last;
    loop {
        unsafe { WaitForMultipleObjects(&[arrived.0, HANDLE(s.wake as _)], false, INFINITE) };
        if s.stopped() {
            return Ok(false);
        }
        s.watch(&mut checked);
        s.pace(&mut last);
        // A little less than wanted: Windows rounds up to whole refreshes of the display.
        let interval = s.interval.load(Ordering::Relaxed).saturating_sub(5000);

        let mut whole = s.refresh.swap(false, Ordering::AcqRel);
        let (regions, panes) = (s.regions(), s.panes());
        live.retain(|l| {
            let stays = panes.iter().any(|p| p.hwnd == l.hwnd);
            waste += if stays { 0 } else { l.size.Width as i64 * l.size.Height as i64 * 4 };
            stays
        });
        if waste > MOST_WASTE {
            return Ok(true);
        }
        refused.retain(|h| panes.iter().any(|p| p.hwnd == *h));
        for p in panes.iter().filter(|p| !p.protected) {
            if !live.iter().any(|l| l.hwnd == p.hwnd) && !refused.contains(&p.hwnd) {
                match Live::new(p.hwnd, &device, arrived.clone(), interval) {
                    Ok(l) => live.push(l),
                    Err(_) => refused.push(p.hwnd),
                }
            }
        }

        s.stats.windows.store(live.len() as u32, Ordering::Relaxed);

        let mut changes = Vec::new();
        let mut seen = 0;
        for l in &mut live {
            let Some(p) = panes.iter().find(|p| p.hwnd == l.hwnd) else { continue };
            let first = l.view.is_none();
            if let Some((parts, at)) = l.advance(&t.device, &device)? {
                seen = seen.max(at);
                whole |= first;
                let (x, y) = (p.frame.left, p.frame.top);
                changes.extend(parts.iter().map(|r| RECT {
                    left: r.left + x,
                    top: r.top + y,
                    right: r.right + x,
                    bottom: r.bottom + y,
                }));
            }
        }
        let touched = if whole { regions } else { affected(&regions, &changes) };
        // Before the first picture of a window the glass would show the wallpaper through it for a moment.
        let waiting = !drawn && !live.is_empty() && live.iter().all(|l| l.view.is_none());
        if touched.is_empty() || waiting {
            if waiting && whole {
                s.refresh.store(true, Ordering::Release);
            }
            continue;
        }
        t.begin();
        for r in &touched {
            t.clear(r);
            for p in panes.iter().rev().filter(|p| cut(&p.frame, r).is_some()) {
                if p.protected {
                    cut(&p.frame, r).iter().for_each(|r| t.clear(r));
                    continue;
                }
                let Some(l) = live.iter().find(|l| l.hwnd == p.hwnd) else { continue };
                let Some(view) = &l.view else { continue };
                let place = RECT { right: p.frame.left + l.size.Width, bottom: p.frame.top + l.size.Height, ..p.frame };
                t.draw(&Picture { view, place, used: l.used, rotation: DXGI_MODE_ROTATION_IDENTITY, over: true }, r);
            }
        }
        t.end();
        t.finish(s, touched, seen)?;
        drawn = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
    use windows::Win32::Graphics::Dxgi::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    /// Opens and closes a stream again and again, and prints the graphics memory. The reason for the helper
    /// process: should the numbers stay level one day, it is no longer needed.
    #[test]
    #[ignore]
    fn closed_streams_leave_a_picture_behind() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
            .unwrap();
            let (device, context) = (device.unwrap(), context.unwrap());
            let dxgi: IDXGIDevice = device.cast().unwrap();
            // The counter Task Manager shows. `QueryVideoMemoryInfo` leaves the pictures of other processes out.
            let used = || {
                let ask = format!(
                    "((Get-Counter '\\GPU Process Memory(pid_{}_*)\\Dedicated Usage').CounterSamples | measure CookedValue -Sum).Sum / 1MB",
                    std::process::id()
                );
                let o =
                    std::process::Command::new("powershell").args(["-NoProfile", "-Command", &ask]).output().unwrap();
                String::from_utf8_lossy(&o.stdout).trim().parse::<f32>().unwrap_or(-1.0).round()
            };
            let winrt: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&dxgi).unwrap().cast().unwrap();
            // A large window of our own, below all others.
            let style = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
            let own = CreateWindowExW(
                style,
                windows::core::w!("STATIC"),
                None,
                WS_POPUP,
                0,
                0,
                2000,
                1200,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let _ = SetWindowPos(
                own,
                Some(HWND_BOTTOM),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            let h = own.0 as isize;
            let arrived = Arc::new(Signal(CreateEventW(None, false, false, None).unwrap()));
            println!("before: {} MB", used());
            for _ in 0..6 {
                let mut l = Live::new(h, &winrt, arrived.clone(), 33_000).unwrap();
                let _ = WaitForMultipleObjects(&[arrived.0], false, 1000);
                let got = l.advance(&device.cast().unwrap(), &winrt).unwrap().is_some();
                std::thread::sleep(Duration::from_millis(300));
                let (with, size) = (used(), l.size);
                drop(l);
                context.Flush();
                std::thread::sleep(Duration::from_millis(300));
                println!("picture {got} of {}x{}, open {with} MB, closed {} MB", size.Width, size.Height, used());
            }
            std::thread::sleep(Duration::from_secs(2));
            println!("2 s later {} MB", used());
            let d: IDXGIDevice3 = device.cast().unwrap();
            d.Trim();
            println!("trimmed {} MB", used());
        }
    }
}
