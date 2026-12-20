//! The Windows key opens the launcher. Off unless the user wants it, or when there is no Start menu
//! because Meniscus stands in for Explorer.
//!
//! A low-level keyboard hook on a thread of its own, documented and without code in other processes. It
//! only looks at the Windows key and at whether another key came in between. Nothing is stored. Shortcuts
//! such as Win+E pass through untouched. Should this process hang, Windows goes around the hook.

use crate::platform::worker::{Message, post};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Written on every key Meniscus presses itself, so that the hook can tell them apart.
pub const OURS: usize = 0x4D45_4E49;

/// The Windows key is down and nothing else has been pressed since.
static ALONE: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn hook(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 {
            // SAFETY: what a low level keyboard hook gets with `HC_ACTION`, valid until it returns.
            let k = &*(lp.0 as *const KBDLLHOOKSTRUCT);
            let win = k.vkCode == VK_LWIN.0 as u32 || k.vkCode == VK_RWIN.0 as u32;
            let down = wp.0 as u32 == WM_KEYDOWN || wp.0 as u32 == WM_SYSKEYDOWN;
            if step(win, down, k.dwExtraInfo == OURS) {
                // Windows opens Start when the key comes up alone. A key that does nothing in between turns it
                // into a shortcut that nobody knows. It has to arrive first, so the real event is held back
                // and sent again behind it.
                let key = |vk, flags| INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT { wVk: vk, dwFlags: flags, dwExtraInfo: OURS, ..Default::default() },
                    },
                };
                let up = key(VIRTUAL_KEY(k.vkCode as u16), KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY);
                let all = [key(VK_NONAME, KEYBD_EVENT_FLAGS(0)), key(VK_NONAME, KEYEVENTF_KEYUP), up];
                let sent = SendInput(&all, size_of::<INPUT>() as i32) as usize;
                post(Message::WindowsKey);
                if sent == all.len() {
                    return LRESULT(1);
                }
            }
        }
        CallNextHookEx(None, code, wp, lp)
    }
}

/// Follows the keys. True when the Windows key came up without company.
fn step(win: bool, down: bool, ours: bool) -> bool {
    match (win, down) {
        // Keys of programs count, because tools that give keys another meaning work that way.
        (true, true) => {
            if !ours {
                ALONE.store(true, Ordering::Relaxed);
            }
            false
        }
        (true, false) => ALONE.swap(false, Ordering::Relaxed),
        (false, true) => {
            ALONE.store(false, Ordering::Relaxed);
            false
        }
        _ => false,
    }
}

pub struct WinKey {
    thread: u32,
    join: Option<std::thread::JoinHandle<()>>,
}

impl WinKey {
    pub fn new() -> Result<Self, String> {
        let (tx, rx) = mpsc::channel();
        let join = std::thread::Builder::new()
            .name("meniscus-winkey".into())
            .stack_size(128 * 1024)
            .spawn(move || unsafe {
                match SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), Some(crate::platform::window::instance()), 0) {
                    Ok(h) => {
                        let _ = tx.send(Ok(GetCurrentThreadId()));
                        let mut m = MSG::default();
                        while GetMessageW(&mut m, None, 0, 0).as_bool() {}
                        let _ = UnhookWindowsHookEx(h);
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e.message()));
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        let thread = rx.recv().map_err(|e| e.to_string())??;
        Ok(Self { thread, join: Some(join) })
    }
}

impl Drop for WinKey {
    fn drop(&mut self) {
        unsafe {
            let _ = PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_lonely_key_counts() {
        // Win alone.
        assert!(!step(true, true, false) && step(true, false, false));
        // Win+E.
        assert!(
            !step(true, true, false)
                && !step(false, true, false)
                && !step(false, false, false)
                && !step(true, false, false)
        );
        // Held down, the key repeats.
        assert!(!step(true, true, false) && !step(true, true, false) && step(true, false, false));
        // Pressed by Meniscus.
        assert!(!step(true, true, true) && !step(true, false, true));
    }
}
