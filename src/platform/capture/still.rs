//! One small picture of a window, kept for later when it is minimised and Windows has nothing to show.
//! The pictures live on the graphics card with the icons, never on disk.

use crate::renderer::icons::SIZE;
use std::sync::mpsc;
use std::time::Duration;
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::*;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::core::{Interface, Result};

const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;
/// A window that has nothing to say within this time is left out.
const PATIENCE: Duration = Duration::from_millis(250);

/// Takes the pictures one after the other and hands them over as they come, in the size of an icon. Runs in
/// the helper process.
pub(super) fn stills(windows: &[isize], mut each: impl FnMut(isize, Vec<u8>)) -> Result<()> {
    unsafe {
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
        )?;
        let (device, context) = (device.unwrap(), context.unwrap());
        let shared: IDirect3DDevice = CreateDirect3D11DeviceFromDXGIDevice(&device.cast::<IDXGIDevice>()?)?.cast()?;
        for h in windows {
            if super::affinity(*h) == 0
                && let Ok(Some(px)) = one(*h, &device, &context, &shared)
            {
                each(*h, px);
            }
        }
        Ok(())
    }
}

unsafe fn one(
    hwnd: isize,
    device: &ID3D11Device,
    context: &ID3D11DeviceContext,
    shared: &IDirect3DDevice,
) -> Result<Option<Vec<u8>>> {
    unsafe {
        let item = super::windows::item(hwnd)?;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(shared, FORMAT, 1, item.Size()?)?;
        let (tx, rx) = mpsc::sync_channel(1);
        pool.FrameArrived(&TypedEventHandler::new(move |_, _| {
            let _ = tx.try_send(());
            Ok(())
        }))?;
        let session = pool.CreateCaptureSession(&item)?;
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetIsBorderRequired(false);
        session.StartCapture()?;
        let frame = rx.recv_timeout(PATIENCE).ok().and_then(|_| pool.TryGetNextFrame().ok());
        let px = frame.as_ref().map(|f| read(f, device, context)).transpose();
        if let Some(f) = frame {
            let _ = f.Close();
        }
        let _ = session.Close();
        let _ = pool.Close();
        px
    }
}

/// Lets the graphics card halve the picture until it is small enough, and reads only that level.
unsafe fn read(f: &Direct3D11CaptureFrame, device: &ID3D11Device, context: &ID3D11DeviceContext) -> Result<Vec<u8>> {
    unsafe {
        let size = f.ContentSize()?;
        let source: ID3D11Texture2D = f.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()?;
        let mut d = D3D11_TEXTURE2D_DESC::default();
        source.GetDesc(&mut d);
        let (w, h) = ((size.Width as u32).clamp(1, d.Width), (size.Height as u32).clamp(1, d.Height));
        let mut level = 0;
        while (w.max(h) >> level) > SIZE * 2 {
            level += 1;
        }
        d.Width = w;
        d.Height = h;
        d.MipLevels = level + 1;
        d.Usage = D3D11_USAGE_DEFAULT;
        d.BindFlags = (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32;
        d.CPUAccessFlags = 0;
        d.MiscFlags = D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32;
        let (mut tex, mut view) = (None, None);
        device.CreateTexture2D(&d, None, Some(&mut tex))?;
        let tex = tex.unwrap();
        let part = D3D11_BOX { left: 0, top: 0, front: 0, right: w, bottom: h, back: 1 };
        context.CopySubresourceRegion(&tex, 0, 0, 0, 0, &source, 0, Some(&part));
        device.CreateShaderResourceView(&tex, None, Some(&mut view))?;
        context.GenerateMips(view.as_ref().unwrap());

        d.Width = (w >> level).max(1);
        d.Height = (h >> level).max(1);
        d.MipLevels = 1;
        d.Usage = D3D11_USAGE_STAGING;
        d.BindFlags = 0;
        d.MiscFlags = 0;
        d.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        let mut small = None;
        device.CreateTexture2D(&d, None, Some(&mut small))?;
        let small = small.unwrap();
        context.CopySubresourceRegion(&small, 0, 0, 0, 0, &tex, level, None);
        let mut m = D3D11_MAPPED_SUBRESOURCE::default();
        context.Map(&small, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
        // SAFETY: the texture stays mapped until `Unmap` below. The last row may be shorter than the pitch.
        let rows =
            std::slice::from_raw_parts(m.pData as *const u8, (m.RowPitch * (d.Height - 1) + d.Width * 4) as usize);
        let px = squeeze(rows, m.RowPitch as usize, d.Width as usize, d.Height as usize);
        context.Unmap(&small, 0);
        Ok(px)
    }
}

/// Fills the square layer. The panel draws it back in the shape of the window.
fn squeeze(bgra: &[u8], pitch: usize, w: usize, h: usize) -> Vec<u8> {
    let n = SIZE as usize;
    let mut out = vec![0u8; n * n * 4];
    for y in 0..n {
        let (y0, y1) = (y * h / n, ((y + 1) * h / n).max(y * h / n + 1));
        for x in 0..n {
            let (x0, x1) = (x * w / n, ((x + 1) * w / n).max(x * w / n + 1));
            let mut sum = [0u32; 3];
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let p = &bgra[sy * pitch + sx * 4..];
                    (0..3).for_each(|c| sum[c] += p[2 - c] as u32);
                }
            }
            let k = ((y1 - y0) * (x1 - x0)) as u32;
            let o = &mut out[(y * n + x) * 4..][..4];
            (0..3).for_each(|c| o[c] = (sum[c] / k) as u8);
            o[3] = 255;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_of_any_shape_fill_the_square() {
        // Left half red, right half blue, with padding at the end of each row.
        let (w, h, pitch) = (200, 50, 832);
        let mut src = vec![9u8; pitch * h];
        for y in 0..h {
            for x in 0..w {
                src[y * pitch + x * 4..][..4].copy_from_slice(if x < 100 { &[0, 0, 255, 0] } else { &[255, 0, 0, 0] });
            }
        }
        let p = squeeze(&src, pitch, w, h);
        assert_eq!(p[..4], [255, 0, 0, 255]);
        assert_eq!(p[127 * 4..][..4], [0, 0, 255, 255]);
    }

    /// Photographs the windows that are open right now. Prints sizes and times only.
    #[test]
    #[ignore]
    fn open_windows_can_be_pictured() {
        unsafe {
            let _ =
                windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        let mut t = crate::platform::tasks::Tasks::default();
        t.refresh();
        let open: Vec<isize> = t.windows.iter().filter(|w| !w.minimised).map(|w| w.hwnd).collect();
        let start = std::time::Instant::now();
        let mut n = 0;
        stills(&open, |_, px| {
            n += 1;
            println!("picture {n} after {:?}, {} bytes", start.elapsed(), px.len());
        })
        .unwrap();
        println!("{n} of {} windows", open.len());
        assert!(open.is_empty() || n > 0);
    }
}
