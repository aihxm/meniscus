//! Live miniatures of other programs' windows, drawn by the compositor of Windows itself
//! (`DwmRegisterThumbnail`). No pixel of them passes through this process.

use windows::Win32::Foundation::{HWND, RECT, SIZE};
use windows::Win32::Graphics::Dwm::*;

struct Live {
    source: isize,
    handle: isize,
    size: SIZE,
    shown: (RECT, u8),
}

/// The miniatures inside one window of ours.
#[derive(Default)]
pub struct Thumbs(Vec<Live>);

impl Thumbs {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Shows exactly these windows, each fitted into its rectangle in pixels of `host`.
    pub fn sync(&mut self, host: HWND, want: &[(isize, RECT, u8)]) {
        self.0.retain(|l| {
            let keep = want.iter().any(|w| w.0 == l.source);
            if !keep {
                unsafe {
                    let _ = DwmUnregisterThumbnail(l.handle);
                }
            }
            keep
        });
        for (source, r, opacity) in want {
            let i = match self.0.iter().position(|l| l.source == *source) {
                Some(i) => i,
                None => unsafe {
                    let Ok(handle) = DwmRegisterThumbnail(host, HWND(*source as _)) else { continue };
                    let size = DwmQueryThumbnailSourceSize(handle).unwrap_or_default();
                    self.0.push(Live { source: *source, handle, size, shown: (RECT::default(), 0) });
                    self.0.len() - 1
                },
            };
            let l = &mut self.0[i];
            let fit = fitted(l.size, r);
            if l.shown == (fit, *opacity) {
                continue;
            }
            l.shown = (fit, *opacity);
            let p = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_OPACITY | DWM_TNP_VISIBLE | DWM_TNP_SOURCECLIENTAREAONLY,
                rcDestination: fit,
                opacity: *opacity,
                fVisible: (*opacity > 0).into(),
                fSourceClientAreaOnly: false.into(),
                ..Default::default()
            };
            unsafe {
                let _ = DwmUpdateThumbnailProperties(l.handle, &p);
            }
        }
    }
}

impl Drop for Thumbs {
    fn drop(&mut self) {
        for l in &self.0 {
            unsafe {
                let _ = DwmUnregisterThumbnail(l.handle);
            }
        }
    }
}

/// The largest rectangle with the shape of `size` in the middle of `r`. Nothing is blown up.
fn fitted(size: SIZE, r: &RECT) -> RECT {
    let (w, h) = ((r.right - r.left) as f32, (r.bottom - r.top) as f32);
    if size.cx <= 0 || size.cy <= 0 {
        return *r;
    }
    let k = (w / size.cx as f32).min(h / size.cy as f32).min(1.0);
    let (fw, fh) = ((size.cx as f32 * k).round() as i32, (size.cy as f32 * k).round() as i32);
    let (x, y) = (r.left + (w as i32 - fw) / 2, r.top + (h as i32 - fh) / 2);
    RECT { left: x, top: y, right: x + fw, bottom: y + fh }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn miniatures_keep_their_shape() {
        let r = RECT { left: 10, top: 10, right: 210, bottom: 130 };
        assert_eq!(fitted(SIZE { cx: 2560, cy: 1440 }, &r), RECT { left: 10, top: 13, right: 210, bottom: 126 });
        assert_eq!(fitted(SIZE { cx: 100, cy: 60 }, &r), RECT { left: 60, top: 40, right: 160, bottom: 100 });
    }
}
