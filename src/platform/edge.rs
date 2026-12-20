//! One-pixel strips along the screen edges that notice the pointer. They replace a mouse hook: Windows
//! only talks to this process when the pointer really touches the edge, and each strip steps aside at
//! that very moment, so a click at the edge still reaches the window behind it.

use crate::platform::window;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Result;

pub struct Strip {
    pub hwnd: HWND,
    shown: bool,
}

impl Strip {
    pub fn new(monitor: RECT, top: bool) -> Result<Self> {
        let hwnd = window::create_strip()?;
        let y = if top { monitor.top } else { monitor.bottom - 1 };
        unsafe {
            let flags = SWP_NOACTIVATE | SWP_NOOWNERZORDER;
            let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), monitor.left, y, monitor.right - monitor.left, 1, flags);
        }
        Ok(Self { hwnd, shown: false })
    }

    pub fn show(&mut self, on: bool) {
        if self.shown != on {
            self.shown = on;
            unsafe {
                let _ = ShowWindow(self.hwnd, if on { SW_SHOWNOACTIVATE } else { SW_HIDE });
            }
        }
    }
}

impl Drop for Strip {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// A mouse button is down, so the pointer is at the edge because something is being dragged.
pub fn button_held() -> bool {
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].into_iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0)
}
