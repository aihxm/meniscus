//! Native windows. Every surface is a pair: a click-through window that carries the composition
//! visual, and an invisible input window that covers only the interactive area.

use std::cell::RefCell;
use std::collections::VecDeque;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAK, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO, MONITORINFOEXW};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{POWERBROADCAST_SETTING, RegisterPowerSettingNotification};
use windows::Win32::System::RemoteDesktop::{NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification};
use windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PCWSTR, Result, w};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

#[derive(Clone, Debug)]
pub enum Event {
    /// Screen coordinates in physical pixels.
    Move(i32, i32),
    Leave,
    Down(Button, i32, i32),
    Up(Button, i32, i32),
    Wheel(f32),
    Key(u16),
    Char(char),
    Focus(bool),
    Close,
    Moved,
    Hotkey(i32),
    /// Posted by worker threads and callbacks.
    Wake,
    /// Registered shell-hook message: code and window.
    Shell(u32, HWND),
    Displays,
    Settings(String),
    Power,
    /// The display was switched on or off.
    Screen(bool),
    /// Signed-in session unlocked or locked.
    Session(bool),
    ExplorerRestarted,
    AppBar(u32),
    /// Second instance asks for something: 1 open settings, 2 quit.
    Command(usize),
}

thread_local! {
    static EVENTS: RefCell<VecDeque<(isize, Event)>> = const { RefCell::new(VecDeque::new()) };
    static MESSAGES: RefCell<(u32, u32)> = const { RefCell::new((0, 0)) };
}

pub const WM_WAKE: u32 = WM_APP + 1;
pub const WM_COMMAND_FROM_INSTANCE: u32 = WM_APP + 2;
pub const WM_APPBAR: u32 = WM_APP + 3;
pub const CONTROL_CLASS: PCWSTR = w!("MeniscusControl");
const INPUT_CLASS: PCWSTR = w!("MeniscusInput");
const VISUAL_CLASS: PCWSTR = w!("MeniscusVisual");

pub fn push_event(hwnd: HWND, e: Event) {
    EVENTS.with_borrow_mut(|q| {
        // Only the latest pointer position matters.
        if let (Event::Move(..), Some((h, Event::Move(..)))) = (&e, q.back())
            && *h == hwnd.0 as isize
        {
            q.pop_back();
        }
        q.push_back((hwnd.0 as isize, e));
    });
}

pub fn next_event() -> Option<(HWND, Event)> {
    EVENTS.with_borrow_mut(|q| q.pop_front()).map(|(h, e)| (HWND(h as _), e))
}

fn point(l: LPARAM) -> (i32, i32) {
    ((l.0 & 0xFFFF) as i16 as i32, ((l.0 >> 16) & 0xFFFF) as i16 as i32)
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let screen = || {
            let (x, y) = point(lp);
            let mut p = POINT { x, y };
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut p);
            (p.x, p.y)
        };
        let button = |m: u32| match m {
            WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK => Button::Left,
            WM_RBUTTONDOWN | WM_RBUTTONUP | WM_RBUTTONDBLCLK => Button::Right,
            _ => Button::Middle,
        };
        match msg {
            WM_MOUSEMOVE => {
                let mut t = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = TrackMouseEvent(&mut t);
                let (x, y) = screen();
                push_event(hwnd, Event::Move(x, y));
                return LRESULT(0);
            }
            m if m == WM_MOUSELEAVE => {
                push_event(hwnd, Event::Leave);
                return LRESULT(0);
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDBLCLK
            | WM_MBUTTONDBLCLK => {
                SetCapture(hwnd);
                let (x, y) = screen();
                push_event(hwnd, Event::Down(button(msg), x, y));
                return LRESULT(0);
            }
            WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
                let _ = ReleaseCapture();
                let (x, y) = screen();
                push_event(hwnd, Event::Up(button(msg), x, y));
                return LRESULT(0);
            }
            WM_MOUSEWHEEL => {
                push_event(hwnd, Event::Wheel(((wp.0 >> 16) & 0xFFFF) as i16 as f32 / 120.0));
                return LRESULT(0);
            }
            WM_KEYDOWN => {
                push_event(hwnd, Event::Key(wp.0 as u16));
                return LRESULT(0);
            }
            // Alt combinations arrive here. They never reach DefWindowProc, which would otherwise open
            // the system menu and block the message loop, for instance on the release after Alt+Space.
            WM_SYSKEYDOWN => {
                let e = if wp.0 as u16 == VK_F4.0 { Event::Close } else { Event::Key(wp.0 as u16) };
                push_event(hwnd, e);
                return LRESULT(0);
            }
            WM_SYSKEYUP | WM_SYSCHAR => return LRESULT(0),
            WM_APPBAR => {
                push_event(hwnd, Event::AppBar(wp.0 as u32));
                return LRESULT(0);
            }
            WM_CHAR => {
                if let Some(c) = char::from_u32(wp.0 as u32).filter(|c| !c.is_control()) {
                    push_event(hwnd, Event::Char(c));
                }
                return LRESULT(0);
            }
            WM_ACTIVATE => push_event(hwnd, Event::Focus(wp.0 & 0xFFFF != 0)),
            WM_CLOSE => {
                push_event(hwnd, Event::Close);
                return LRESULT(0);
            }
            WM_MOUSEACTIVATE => {
                let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                if ex & WS_EX_NOACTIVATE.0 != 0 {
                    return LRESULT(MA_NOACTIVATE as isize);
                }
            }
            WM_SETCURSOR => {
                SetCursor(LoadCursorW(None, IDC_ARROW).ok());
                return LRESULT(1);
            }
            WM_MOVE => push_event(hwnd, Event::Moved),
            WM_ERASEBKGND => return LRESULT(1),
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

unsafe extern "system" fn control_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let (shell_hook, taskbar_created) = MESSAGES.with_borrow(|m| *m);
        match msg {
            WM_WAKE => push_event(hwnd, Event::Wake),
            WM_HOTKEY => push_event(hwnd, Event::Hotkey(wp.0 as i32)),
            WM_DISPLAYCHANGE | WM_DPICHANGED => push_event(hwnd, Event::Displays),
            WM_SETTINGCHANGE => {
                let s = if lp.0 != 0 { PCWSTR(lp.0 as _).to_string().unwrap_or_default() } else { String::new() };
                push_event(hwnd, Event::Settings(s));
            }
            WM_POWERBROADCAST if wp.0 as u32 == PBT_POWERSETTINGCHANGE && lp.0 != 0 => {
                // SAFETY: valid for the time of this message. Windows only reports the setting asked for.
                let p = &*(lp.0 as *const POWERBROADCAST_SETTING);
                if p.PowerSetting == GUID_CONSOLE_DISPLAY_STATE {
                    push_event(hwnd, Event::Screen(p.Data[0] != 0));
                }
            }
            WM_POWERBROADCAST => push_event(hwnd, Event::Power),
            WM_WTSSESSION_CHANGE => match wp.0 as u32 {
                WTS_SESSION_LOCK => push_event(hwnd, Event::Session(false)),
                WTS_SESSION_UNLOCK => push_event(hwnd, Event::Session(true)),
                _ => {}
            },
            WM_COMMAND_FROM_INSTANCE => push_event(hwnd, Event::Command(wp.0)),
            WM_APPBAR => push_event(hwnd, Event::AppBar(wp.0 as u32)),
            // Windows is shutting down or signing out: let the main loop restore everything.
            WM_ENDSESSION if wp.0 != 0 => push_event(hwnd, Event::Close),
            m if m == shell_hook && m != 0 => push_event(hwnd, Event::Shell(wp.0 as u32, HWND(lp.0 as _))),
            m if m == taskbar_created && m != 0 => push_event(hwnd, Event::ExplorerRestarted),
            _ => return DefWindowProcW(hwnd, msg, wp, lp),
        }
        LRESULT(1)
    }
}

unsafe extern "system" fn visual_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

pub fn instance() -> HINSTANCE {
    unsafe { GetModuleHandleW(None).map(Into::into).unwrap_or_default() }
}

pub fn register_classes() {
    unsafe {
        MESSAGES.with_borrow_mut(|m| {
            *m = (RegisterWindowMessageW(w!("SHELLHOOK")), RegisterWindowMessageW(w!("TaskbarCreated")));
        });
        let icon = LoadIconW(Some(instance()), PCWSTR(1 as _)).unwrap_or_default();
        for (name, f) in [
            (CONTROL_CLASS, control_proc as unsafe extern "system" fn(_, _, _, _) -> _),
            (INPUT_CLASS, proc),
            (VISUAL_CLASS, visual_proc),
        ] {
            let c = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_DBLCLKS,
                lpfnWndProc: Some(f),
                hInstance: instance(),
                hIcon: icon,
                lpszClassName: name,
                ..Default::default()
            };
            RegisterClassExW(&c);
        }
    }
}

pub fn create_control_window() -> Result<HWND> {
    unsafe {
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CONTROL_CLASS,
            &crate::utils::hstr(crate::config::settings::instance_name()),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance()),
            None,
        )?;
        let _ = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
        let _ = RegisterPowerSettingNotification(hwnd.into(), &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE);
        let _ = RegisterShellHookWindow(hwnd);
        Ok(hwnd)
    }
}

/// Plain text from the clipboard.
pub fn clipboard_text() -> Option<String> {
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;
    unsafe {
        OpenClipboard(None).ok()?;
        let text = GetClipboardData(CF_UNICODETEXT).ok().and_then(|h| {
            let h = HGLOBAL(h.0);
            let p = GlobalLock(h) as *const u16;
            if p.is_null() {
                return None;
            }
            let s = PCWSTR(p).to_string().ok();
            let _ = GlobalUnlock(h);
            s
        });
        let _ = CloseClipboard();
        text
    }
}

pub fn set_clipboard_text(text: &str) -> Result<()> {
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    const CF_UNICODETEXT: u32 = 13;
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        OpenClipboard(None)?;
        let run = || -> Result<()> {
            EmptyClipboard()?;
            let h = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2)?;
            let p = GlobalLock(h) as *mut u16;
            if p.is_null() {
                return Err(windows::core::Error::from_thread());
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), p, wide.len());
            let _ = GlobalUnlock(h);
            // From here on the memory belongs to Windows.
            SetClipboardData(CF_UNICODETEXT, Some(HANDLE(h.0)))?;
            Ok(())
        };
        let done = run();
        let _ = CloseClipboard();
        done
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    /// Never takes focus: dock, menu bar, notifications.
    Bar,
    /// Takes focus and closes when it loses it: Control Centre, launcher, menus.
    Panel,
    /// An ordinary window that can sit behind others: settings.
    Window,
    /// Lies on the desktop behind every window and never takes focus: widgets.
    Desktop,
}

pub struct WindowPair {
    pub visual: HWND,
    pub input: HWND,
    pub role: Role,
}

impl WindowPair {
    pub fn new(role: Role, title: &str) -> Result<Self> {
        let title = crate::utils::hstr(title);
        let top = if matches!(role, Role::Window | Role::Desktop) { WINDOW_EX_STYLE(0) } else { WS_EX_TOPMOST };
        unsafe {
            let visual = CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP
                    | WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | top,
                VISUAL_CLASS,
                w!("Meniscus"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(instance()),
                None,
            )?;
            // Needed once so that a layered window is shown at all; per-pixel alpha comes from the visual.
            SetLayeredWindowAttributes(visual, COLORREF(0), 255, LWA_ALPHA)?;
            let ex = match role {
                Role::Bar | Role::Desktop => WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                Role::Panel => WS_EX_TOOLWINDOW,
                Role::Window => WS_EX_APPWINDOW,
            };
            let input = CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP | ex | top,
                INPUT_CLASS,
                &title,
                WS_POPUP,
                0,
                0,
                1,
                1,
                Some(visual),
                None,
                Some(instance()),
                None,
            )?;
            if unseen() {
                for h in [visual, input] {
                    DwmSetWindowAttribute(h, DWMWA_CLOAK, &BOOL(1) as *const _ as _, size_of::<BOOL>() as u32)?;
                }
            }
            Ok(Self { visual, input, role })
        }
    }

    pub fn place_visual(&self, r: RECT) {
        unsafe {
            let _ = SetWindowPos(
                self.visual,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER,
            );
        }
    }

    pub fn place_input(&self, r: RECT) {
        unsafe {
            let mut old = RECT::default();
            let _ = GetWindowRect(self.input, &mut old);
            if old != r {
                let _ = SetWindowPos(
                    self.input,
                    None,
                    r.left,
                    r.top,
                    (r.right - r.left).max(1),
                    (r.bottom - r.top).max(1),
                    SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER,
                );
            }
        }
    }

    pub fn show(&self, activate: bool) {
        unsafe {
            let _ = ShowWindow(self.visual, SW_SHOWNOACTIVATE);
            let _ = ShowWindow(self.input, SW_SHOWNOACTIVATE);
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
            match self.role {
                Role::Window => {}
                Role::Desktop => {
                    // The input window is owned by the visual one and goes down with it.
                    let _ = SetWindowPos(self.visual, Some(HWND_BOTTOM), 0, 0, 0, 0, flags);
                }
                _ => {
                    let _ = SetWindowPos(self.visual, Some(HWND_TOPMOST), 0, 0, 0, 0, flags | SWP_NOOWNERZORDER);
                    let _ = SetWindowPos(self.input, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
                }
            }
            if activate {
                activate_window(self.input);
            }
        }
    }

    pub fn hide(&self) {
        unsafe {
            let _ = ShowWindow(self.input, SW_HIDE);
            let _ = ShowWindow(self.visual, SW_HIDE);
        }
    }

    /// Keeps the surface out of desktop capture while the glass itself is fed by that capture.
    pub fn set_excluded(&self, on: bool) {
        unsafe {
            let _ = SetWindowDisplayAffinity(self.visual, if on { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE });
        }
    }
}

impl Drop for WindowPair {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.input);
            let _ = DestroyWindow(self.visual);
        }
    }
}

/// An invisible window that only notices the pointer. See `edge`.
pub fn create_strip() -> Result<HWND> {
    unsafe {
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            INPUT_CLASS,
            w!("Meniscus edge"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            Some(instance()),
            None,
        )?;
        if unseen() {
            DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, &BOOL(1) as *const _ as _, size_of::<BOOL>() as u32)?;
        }
        Ok(hwnd)
    }
}

/// Set by `--bystander`: automated tests run next to somebody's work. They take no focus, no screen
/// space and no keyboard shortcuts.
pub static BYSTANDER: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Set by `--unseen`: like a bystander, and the compositor does not show the windows either. They
/// are drawn and react to posted messages as usual, `--dump` shows what they look like.
pub static UNSEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn unseen() -> bool {
    UNSEEN.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn bystander() -> bool {
    BYSTANDER.load(std::sync::atomic::Ordering::Relaxed)
}

/// Brings a window of ours to the front. Windows only honours this after user input reached us,
/// which is the case for every caller (hotkey or click).
pub fn activate_window(hwnd: HWND) {
    if bystander() {
        return;
    }
    unsafe {
        if !SetForegroundWindow(hwnd).as_bool() {
            // The last process that received input may set the foreground. An Alt tap makes that us.
            let key = |flags| INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_MENU, dwFlags: flags, ..Default::default() } },
            };
            SendInput(&[key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)], size_of::<INPUT>() as i32);
            let _ = SetForegroundWindow(hwnd);
        }
        let _ = SetFocus(Some(hwnd));
    }
}

pub fn key_down(vk: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(vk.0 as i32) < 0 }
}

/// Sends a key chord to the window that currently has the focus.
pub fn send_chord(keys: &[VIRTUAL_KEY]) {
    let key = |vk: VIRTUAL_KEY, flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, dwFlags: flags, ..Default::default() } },
    };
    let mut seq: Vec<INPUT> = keys.iter().map(|k| key(*k, KEYBD_EVENT_FLAGS(0))).collect();
    seq.extend(keys.iter().rev().map(|k| key(*k, KEYEVENTF_KEYUP)));
    unsafe {
        SendInput(&seq, size_of::<INPUT>() as i32);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Monitor {
    pub handle: isize,
    pub name: String,
    pub bounds: RECT,
    pub work: RECT,
    pub scale: f32,
    pub primary: bool,
}

impl Monitor {
    pub fn size(&self) -> (u32, u32) {
        ((self.bounds.right - self.bounds.left) as u32, (self.bounds.bottom - self.bounds.top) as u32)
    }
}

/// All monitors, the primary one first.
pub fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn each(
        h: HMONITOR,
        _: windows::Win32::Graphics::Gdi::HDC,
        _: *mut RECT,
        l: LPARAM,
    ) -> BOOL {
        unsafe {
            // SAFETY: `l` is the list below. `EnumDisplayMonitors` calls back before it returns, from this thread.
            let out = &mut *(l.0 as *mut Vec<Monitor>);
            let mut mi = MONITORINFOEXW {
                monitorInfo: MONITORINFO { cbSize: size_of::<MONITORINFOEXW>() as u32, ..Default::default() },
                ..Default::default()
            };
            if GetMonitorInfoW(h, &mut mi as *mut _ as *mut MONITORINFO).as_bool() {
                let (mut dx, mut dy) = (96, 96);
                let _ = GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
                out.push(Monitor {
                    handle: h.0 as isize,
                    name: crate::utils::from_wide(&mi.szDevice),
                    bounds: mi.monitorInfo.rcMonitor,
                    work: mi.monitorInfo.rcWork,
                    scale: dx as f32 / 96.0,
                    primary: mi.monitorInfo.dwFlags & 1 != 0,
                });
            }
            true.into()
        }
    }
    let mut v: Vec<Monitor> = Vec::new();
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::EnumDisplayMonitors(
            None,
            None,
            Some(each),
            LPARAM(&mut v as *mut _ as isize),
        );
    }
    v.sort_by_key(|m| (!m.primary, m.bounds.left, m.bounds.top));
    v
}

/// Parses "Ctrl+Alt+Space" style shortcuts.
pub fn parse_shortcut(s: &str) -> Option<(HOT_KEY_MODIFIERS, VIRTUAL_KEY)> {
    let mut mods = MOD_NOREPEAT;
    let mut key = None;
    for part in s.split('+').map(|p| p.trim().to_ascii_lowercase()) {
        match part.as_str() {
            "alt" => mods |= MOD_ALT,
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "shift" => mods |= MOD_SHIFT,
            "win" | "super" => mods |= MOD_WIN,
            "space" => key = Some(VK_SPACE),
            "tab" => key = Some(VK_TAB),
            "enter" => key = Some(VK_RETURN),
            p if p.len() == 1 && p.as_bytes()[0].is_ascii_alphanumeric() => {
                key = Some(VIRTUAL_KEY(p.as_bytes()[0].to_ascii_uppercase() as u16));
            }
            p if p.starts_with('f') => {
                let n: u16 = p[1..].parse().ok().filter(|n| (1..=24).contains(n))?;
                key = Some(VIRTUAL_KEY(VK_F1.0 + n - 1));
            }
            _ => return None,
        }
    }
    // A global shortcut without a modifier would take that key away from every application.
    let key = key?;
    let function_key = (VK_F1.0..=VK_F24.0).contains(&key.0);
    (mods != MOD_NOREPEAT || function_key).then_some((mods, key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_parse() {
        assert_eq!(parse_shortcut("Alt+Space"), Some((MOD_NOREPEAT | MOD_ALT, VK_SPACE)));
        assert_eq!(
            parse_shortcut("ctrl + alt + c"),
            Some((MOD_NOREPEAT | MOD_CONTROL | MOD_ALT, VIRTUAL_KEY(b'C' as u16)))
        );
        assert_eq!(parse_shortcut("F13"), Some((MOD_NOREPEAT, VK_F13)));
        assert_eq!(parse_shortcut("Space"), None);
        assert_eq!(parse_shortcut("Ctrl+Banana"), None);
        assert_eq!(parse_shortcut(""), None);
    }
}
