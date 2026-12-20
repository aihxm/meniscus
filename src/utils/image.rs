//! Image decoding and PNG writing through the Windows Imaging Component, so no codec crates are needed.

use crate::utils::hstr;
use std::path::Path;
use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IStream};
use windows::core::Result;

fn factory() -> Result<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

pub fn save_png(path: &Path, w: u32, h: u32, rgba: &[u8]) -> Result<()> {
    unsafe {
        let f = factory()?;
        let stream = f.CreateStream()?;
        stream.InitializeFromFilename(&hstr(path.to_string_lossy()), GENERIC_WRITE.0)?;
        let enc = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        enc.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.unwrap();
        frame.Initialize(None)?;
        frame.SetSize(w, h)?;
        // The PNG encoder stores BGR, so the conversion goes through a bitmap source.
        let bmp = f.CreateBitmapFromMemory(w, h, &GUID_WICPixelFormat32bppRGBA, w * 4, rgba)?;
        let conv = f.CreateFormatConverter()?;
        let mut fmt = GUID_WICPixelFormat32bppBGRA;
        frame.SetPixelFormat(&mut fmt)?;
        conv.Initialize(&bmp, &fmt, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        frame.WriteSource(&conv, std::ptr::null())?;
        frame.Commit()?;
        enc.Commit()
    }
}

/// Decodes to RGBA and scales so that the picture covers `w` x `h`, cropping the overflow.
fn cover(f: &IWICImagingFactory, dec: &IWICBitmapDecoder, w: u32, h: u32, premultiply: bool) -> Result<Vec<u8>> {
    unsafe {
        let frame = dec.GetFrame(0)?;
        let (mut iw, mut ih) = (0, 0);
        frame.GetSize(&mut iw, &mut ih)?;
        let k = (w as f64 / iw as f64).max(h as f64 / ih as f64);
        let sw = ((iw as f64 * k).round() as u32).max(w);
        let sh = ((ih as f64 * k).round() as u32).max(h);
        let conv = f.CreateFormatConverter()?;
        let fmt = if premultiply { GUID_WICPixelFormat32bppPRGBA } else { GUID_WICPixelFormat32bppRGBA };
        conv.Initialize(&frame, &fmt, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let scaler = f.CreateBitmapScaler()?;
        scaler.Initialize(&conv, sw, sh, WICBitmapInterpolationModeFant)?;
        let mut out = vec![0u8; (w * h * 4) as usize];
        let rect = WICRect { X: ((sw - w) / 2) as i32, Y: ((sh - h) / 2) as i32, Width: w as i32, Height: h as i32 };
        scaler.CopyPixels(&rect, w * 4, &mut out)?;
        Ok(out)
    }
}

pub fn load_cover(path: &Path, w: u32, h: u32) -> Result<Vec<u8>> {
    unsafe {
        let f = factory()?;
        let dec = f.CreateDecoderFromFilename(
            &hstr(path.to_string_lossy()),
            None,
            GENERIC_READ,
            WICDecodeMetadataCacheOnDemand,
        )?;
        cover(&f, &dec, w, h, false)
    }
}

pub fn load_stream_cover(stream: &IStream, w: u32, h: u32) -> Result<Vec<u8>> {
    unsafe {
        let f = factory()?;
        let dec = f.CreateDecoderFromStream(stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        cover(&f, &dec, w, h, true)
    }
}

/// Resamples one row length to another, keeping the height. For previews only.
pub fn squeeze(px: &[u8], w: usize, h: usize, to: usize) -> Vec<u8> {
    let mut out = vec![0u8; to * h * 4];
    for y in 0..h {
        for x in 0..to {
            let a = x * w / to;
            let b = ((x + 1) * w / to).clamp(a + 1, w.max(a + 1));
            for c in 0..4 {
                let sum: usize = (a..b).map(|i| px[(y * w + i.min(w - 1)) * 4 + c] as usize).sum();
                out[(y * to + x) * 4 + c] = (sum / (b - a)) as u8;
            }
        }
    }
    out
}

/// Averages `k` x `k` pixels into one. `n` is the edge of the result.
pub fn shrink(px: &[u8], n: usize, k: usize) -> Vec<u8> {
    let mut out = vec![0u8; n * n * 4];
    for (i, o) in out.iter_mut().enumerate() {
        let (c, x, y) = (i % 4, i / 4 % n, i / 4 / n);
        let sum: usize = (0..k * k).map(|j| px[((y * k + j / k) * n * k + x * k + j % k) * 4 + c] as usize).sum();
        *o = (sum / (k * k)) as u8;
    }
    out
}
