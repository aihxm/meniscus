//! The whole desktop through DXGI Desktop Duplication.

use super::blit::{Picture, as_seen};
use super::{Shared, Target, affected, cut, holes};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{Interface, Result};

pub(super) fn run(mut t: Target, output: IDXGIOutput1, s: &Shared) -> Result<()> {
    let mut failures = 0;
    loop {
        match duplicate(&mut t, &output, s) {
            Ok(()) => return Ok(()),
            // Mode switches, UAC prompts and full-screen games end a duplication. Try again for a while.
            Err(e)
                if matches!(e.code(), DXGI_ERROR_ACCESS_LOST | E_ACCESSDENIED | DXGI_ERROR_INVALID_CALL)
                    && failures < 40 =>
            {
                failures += 1;
                std::thread::sleep(Duration::from_millis(250));
            }
            Err(e) => return Err(e),
        }
        if s.stopped() {
            return Ok(());
        }
    }
}

/// Everything that changed since the last frame, moved parts included. `None` when Windows does not say.
fn changes(dup: &IDXGIOutputDuplication, info: &DXGI_OUTDUPL_FRAME_INFO, buffer: &mut Vec<RECT>) -> Option<Vec<RECT>> {
    unsafe {
        let one = size_of::<RECT>() as u32;
        if info.TotalMetadataBufferSize > buffer.len() as u32 * one {
            buffer.resize((info.TotalMetadataBufferSize / one + 1) as usize, RECT::default());
        }
        let cap = buffer.len() as u32 * one;
        let mut used = 0;
        dup.GetFrameDirtyRects(cap, buffer.as_mut_ptr(), &mut used).ok()?;
        let mut out = buffer[..(used / one) as usize].to_vec();
        // SAFETY: both structures consist of `i32`, so the alignment fits. `used` is what Windows has written, and
        // it writes no more than `cap` bytes.
        let moves = buffer.as_mut_ptr() as *mut DXGI_OUTDUPL_MOVE_RECT;
        dup.GetFrameMoveRects(cap, moves, &mut used).ok()?;
        let moves = std::slice::from_raw_parts(moves, used as usize / size_of::<DXGI_OUTDUPL_MOVE_RECT>());
        out.extend(moves.iter().map(|m| m.DestinationRect));
        Some(out)
    }
}

fn duplicate(t: &mut Target, output: &IDXGIOutput1, s: &Shared) -> Result<()> {
    let rotation = unsafe { output.GetDesc()?.Rotation };
    let plain = t.detail == 1.0 && matches!(rotation, DXGI_MODE_ROTATION_IDENTITY | DXGI_MODE_ROTATION_UNSPECIFIED);
    let dup = unsafe { output.DuplicateOutput(&t.device)? };
    let mut last = Instant::now() - Duration::from_secs(1);
    let mut checked = last;
    let mut pending = true;
    let mut buffer = vec![RECT::default(); 64];
    while !s.stopped() {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut res: Option<IDXGIResource> = None;
        match unsafe { dup.AcquireNextFrame(250, &mut info, &mut res) } {
            Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => continue,
            Err(e) => return Err(e),
            Ok(()) => {}
        }
        // Pointer-only updates carry no new picture.
        let news = info.LastPresentTime != 0;
        let regions = s.regions();
        let touched = if s.refresh.swap(false, Ordering::AcqRel) || pending {
            regions
        } else if news {
            match changes(&dup, &info, &mut buffer) {
                Some(c) => affected(&regions, &c.iter().map(|r| as_seen(r, rotation, t.size)).collect::<Vec<_>>()),
                None => regions,
            }
        } else {
            Vec::new()
        };
        pending = false;
        if news {
            s.masked.store(info.ProtectedContentMaskedOut.as_bool(), Ordering::Relaxed);
        }
        if !touched.is_empty()
            && let Some(src) = res.as_ref().and_then(|r| r.cast::<ID3D11Texture2D>().ok())
        {
            copy(t, &src, &touched, rotation, plain)?;
            // Windows that forbid capture are black here. The wallpaper is a better backdrop.
            for h in holes(&s.panes()) {
                touched.iter().filter_map(|r| cut(r, &h)).for_each(|r| t.clear(&r));
            }
            t.finish(s, touched, info.LastPresentTime)?;
        }
        drop(res);
        unsafe { dup.ReleaseFrame()? };
        // The desktop can update at the refresh rate, the glass does not have to. Windows adds up the
        // changes of the frames that pass in the meantime.
        s.watch(&mut checked);
        s.pace(&mut last);
    }
    Ok(())
}

fn copy(t: &Target, src: &ID3D11Texture2D, touched: &[RECT], rotation: DXGI_MODE_ROTATION, plain: bool) -> Result<()> {
    unsafe {
        if plain {
            for r in touched {
                let (left, top) = (r.left as u32, r.top as u32);
                let b = D3D11_BOX { left, top, front: 0, right: r.right as u32, bottom: r.bottom as u32, back: 1 };
                t.context.CopySubresourceRegion(&t.texture, 0, left, top, 0, src, 0, Some(&b));
            }
            return Ok(());
        }
        let mut view = None;
        t.device.CreateShaderResourceView(src, None, Some(&mut view))?;
        if let Some(view) = &view {
            let place = RECT { left: 0, top: 0, right: t.size.0, bottom: t.size.1 };
            let p = Picture { view, place, used: (1.0, 1.0), rotation, over: false };
            t.begin();
            touched.iter().for_each(|r| t.draw(&p, r));
            t.end();
        }
        Ok(())
    }
}
