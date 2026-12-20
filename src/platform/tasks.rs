//! Open application windows, and the events that tell us when they change.

use crate::config::workspaces::Stance;
use crate::platform::shell::class_name;
use crate::platform::window::{Event, push_event};
use std::cell::Cell;
use std::collections::HashMap;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, PWSTR};

#[derive(Clone, Debug, PartialEq)]
pub struct AppWindow {
    pub hwnd: isize,
    pub title: String,
    /// Application user model id, or the program path when there is none.
    pub app: String,
    /// Lower-case program path.
    pub exe: String,
    pub minimised: bool,
}

pub fn is_cloaked(hwnd: HWND) -> bool {
    let mut v = 0u32;
    unsafe {
        let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut v as *mut _ as _, 4);
    }
    v != 0
}

/// The same rule the taskbar uses: visible, top-level, not a tool window, not owned.
pub fn is_app_window(hwnd: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || is_cloaked(hwnd) {
            return false;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == GetCurrentProcessId() {
            return false;
        }
        let ex = WINDOW_EX_STYLE(GetWindowLongW(hwnd, GWL_EXSTYLE) as u32);
        if ex.contains(WS_EX_APPWINDOW) {
            return true;
        }
        if ex.contains(WS_EX_TOOLWINDOW) || ex.contains(WS_EX_NOACTIVATE) {
            return false;
        }
        GetWindow(hwnd, GW_OWNER).is_err() && GetWindowTextLengthW(hwnd) > 0 && !is_shell_surface(hwnd)
    }
}

pub fn is_shell_surface(hwnd: HWND) -> bool {
    matches!(
        class_name(hwnd).as_str(),
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "Windows.UI.Core.CoreWindow"
            | "XamlExplorerHostIslandWindow"
    )
}

pub fn title(hwnd: HWND) -> String {
    let mut b = [0u16; 256];
    let n = unsafe { GetWindowTextW(hwnd, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

/// Full path of a program, lower case. Empty when Windows does not tell.
pub fn program_path(pid: u32) -> String {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut b = [0u16; 1024];
        let mut n = b.len() as u32;
        let read = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(p);
        if read.is_ok() { String::from_utf16_lossy(&b[..n as usize]).to_lowercase() } else { String::new() }
    }
}

pub fn process_of(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

pub fn program_of(hwnd: HWND) -> String {
    program_path(process_of(hwnd))
}

/// Application id and program path of a window.
fn identify(hwnd: HWND) -> (String, String) {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let mut exe = String::new();
        let mut aumid = String::new();
        if let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut b = [0u16; 1024];
            let mut n = b.len() as u32;
            if QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok() {
                exe = String::from_utf16_lossy(&b[..n as usize]).to_lowercase();
            }
            let mut n = b.len() as u32;
            if GetApplicationUserModelId(p, &mut n, Some(PWSTR(b.as_mut_ptr()))) == ERROR_SUCCESS {
                aumid = crate::utils::from_wide(&b);
            }
            let _ = CloseHandle(p);
        }
        // A window may name its own application id, for example web apps and hosted store apps.
        if let Ok(store) = SHGetPropertyStoreForWindow::<IPropertyStore>(hwnd)
            && let Ok(v) = store.GetValue(&PKEY_AppUserModel_ID)
        {
            let s = v.to_string();
            if !s.is_empty() {
                aumid = s;
            }
        }
        if aumid.is_empty() {
            let explorer = exe.to_lowercase().ends_with("\\explorer.exe");
            aumid = if explorer { "Microsoft.Windows.Explorer".into() } else { exe.clone() };
        }
        (aumid, exe)
    }
}

#[derive(Default)]
pub struct Tasks {
    pub windows: Vec<AppWindow>,
    known: HashMap<isize, (u32, String, String)>,
    pub foreground: isize,
}

impl Tasks {
    /// Reads the list of open windows. New windows go to the end, so dock icons never jump around.
    /// Returns true when something changed.
    pub fn refresh(&mut self) -> bool {
        unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
            unsafe {
                if is_app_window(h) {
                    // SAFETY: `l` is the list below, which outlives `EnumWindows`.
                    (*(l.0 as *mut Vec<HWND>)).push(h);
                }
                true.into()
            }
        }
        let mut found: Vec<HWND> = Vec::new();
        unsafe {
            let _ = EnumWindows(Some(each), LPARAM(&mut found as *mut _ as isize));
        }
        let mut next: Vec<AppWindow> = Vec::with_capacity(found.len());
        for h in found {
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
            let key = h.0 as isize;
            let e = self.known.entry(key).or_insert_with(|| (u32::MAX, String::new(), String::new()));
            if e.0 != pid {
                let (app, exe) = identify(h);
                *e = (pid, app, exe);
            }
            next.push(AppWindow {
                hwnd: key,
                title: title(h),
                app: e.1.clone(),
                exe: e.2.clone(),
                minimised: unsafe { IsIconic(h).as_bool() },
            });
        }
        let order: HashMap<isize, usize> = self.windows.iter().enumerate().map(|(i, w)| (w.hwnd, i)).collect();
        // EnumWindows walks front to back; reversing puts the oldest of several new windows first.
        next.reverse();
        next.sort_by_key(|w| order.get(&w.hwnd).copied().unwrap_or(usize::MAX));
        self.known.retain(|k, _| next.iter().any(|w| w.hwnd == *k));
        let changed = next != self.windows;
        self.windows = next;
        changed
    }
}

pub fn foreground() -> HWND {
    unsafe { GetForegroundWindow() }
}

/// Visible frame without the invisible resize border.
pub fn frame_bounds(hwnd: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        if DwmGetWindowAttribute(hwnd, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, size_of::<RECT>() as u32)
            .is_err()
        {
            let _ = GetWindowRect(hwnd, &mut r);
        }
    }
    r
}

pub fn activate(hwnd: isize) {
    let h = HWND(hwnd as _);
    unsafe {
        if IsIconic(h).as_bool() {
            let _ = ShowWindowAsync(h, SW_RESTORE);
        }
        if !SetForegroundWindow(h).as_bool() {
            SwitchToThisWindow(h, true);
        }
    }
}

/// Lays windows on top of all others, the first one uppermost, where they are and as large as they are.
pub fn raise(windows: &[isize]) {
    for w in windows.iter().rev() {
        let h = HWND(*w as _);
        unsafe {
            if IsIconic(h).as_bool() {
                let _ = ShowWindowAsync(h, SW_SHOWNOACTIVATE);
            }
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
            let _ = SetWindowPos(h, Some(HWND_TOP), 0, 0, 0, 0, flags);
        }
    }
    if let Some(first) = windows.first() {
        activate(*first);
    }
}

/// Distance between the coordinates of `WINDOWPLACEMENT` and those of the screen.
fn placement_origin() -> POINT {
    let mut r = RECT::default();
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut r as *mut _ as _), Default::default());
    }
    POINT { x: r.left, y: r.top }
}

/// Where a window is, or where it returns to when it is maximised or minimised.
pub fn placement(hwnd: isize) -> ([i32; 4], Stance) {
    let h = HWND(hwnd as _);
    let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    unsafe {
        let _ = GetWindowPlacement(h, &mut p);
        let stance = if IsIconic(h).as_bool() {
            Stance::Minimised
        } else if IsZoomed(h).as_bool() {
            Stance::Maximised
        } else {
            Stance::Normal
        };
        let mut r = p.rcNormalPosition;
        if stance == Stance::Normal {
            // Snapped windows have a place of their own, which the normal one does not tell.
            let _ = GetWindowRect(h, &mut r);
        } else {
            let o = placement_origin();
            r = RECT { left: r.left + o.x, top: r.top + o.y, right: r.right + o.x, bottom: r.bottom + o.y };
        }
        ([r.left, r.top, r.right, r.bottom], stance)
    }
}

/// Puts a window somewhere without waiting for its program.
pub fn put(hwnd: isize, r: [i32; 4], stance: Stance) {
    let o = placement_origin();
    let show = match stance {
        Stance::Normal => SW_SHOWNOACTIVATE,
        Stance::Maximised => SW_SHOWMAXIMIZED,
        Stance::Minimised => SW_SHOWMINNOACTIVE,
    };
    let p = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        flags: WPF_ASYNCWINDOWPLACEMENT,
        showCmd: show.0 as u32,
        rcNormalPosition: RECT { left: r[0] - o.x, top: r[1] - o.y, right: r[2] - o.x, bottom: r[3] - o.y },
        ..Default::default()
    };
    unsafe {
        let _ = SetWindowPlacement(HWND(hwnd as _), &p);
    }
}

pub fn minimise(hwnd: isize) {
    unsafe {
        let _ = ShowWindowAsync(HWND(hwnd as _), SW_MINIMIZE);
    }
}

pub fn system_command(hwnd: isize, command: u32) {
    unsafe {
        let _ = PostMessageW(Some(HWND(hwnd as _)), WM_SYSCOMMAND, WPARAM(command as usize), LPARAM(0));
    }
}

pub fn close(hwnd: isize) {
    unsafe {
        let _ = PostMessageW(Some(HWND(hwnd as _)), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

// ------------------------------------------------------------------------------------ events

pub const EVENT_WINDOWS: u32 = 1;
pub const EVENT_FOREGROUND: u32 = 2;
pub const EVENT_MOVED: u32 = 3;
pub const EVENT_DRAG: u32 = 4;
pub const EVENT_DRAG_END: u32 = 5;
pub const EVENT_TASKBAR: u32 = 6;
/// Windows shows or hides the banner of a notification.
pub const EVENT_BANNER: u32 = 7;

thread_local! {
    static CONTROL: Cell<isize> = const { Cell::new(0) };
}

/// Codes above the shell-hook range carry WinEvent notifications through the same event type.
pub const WIN_EVENT: u32 = 0x10000;

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, hwnd: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object != OBJID_WINDOW.0 || child != 0 || hwnd.is_invalid() {
        return;
    }
    let code = match event {
        EVENT_SYSTEM_FOREGROUND => EVENT_FOREGROUND,
        EVENT_SYSTEM_MOVESIZESTART => EVENT_DRAG,
        EVENT_SYSTEM_MOVESIZEEND => EVENT_DRAG_END,
        EVENT_SYSTEM_MINIMIZESTART | EVENT_SYSTEM_MINIMIZEEND => EVENT_WINDOWS,
        EVENT_OBJECT_SHOW if super::shell::is_taskbar(hwnd) => EVENT_TASKBAR,
        EVENT_OBJECT_SHOW | EVENT_OBJECT_HIDE | EVENT_OBJECT_CLOAKED | EVENT_OBJECT_UNCLOAKED
            if super::shell::is_banner(hwnd) =>
        {
            EVENT_BANNER
        }
        EVENT_OBJECT_SHOW
        | EVENT_OBJECT_HIDE
        | EVENT_OBJECT_CLOAKED
        | EVENT_OBJECT_UNCLOAKED
        | EVENT_OBJECT_LOCATIONCHANGE => {
            // Child windows and menus raise these events too; only top-level windows are of interest.
            if unsafe { GetAncestor(hwnd, GA_ROOT) } != hwnd {
                return;
            }
            if event == EVENT_OBJECT_LOCATIONCHANGE { EVENT_MOVED } else { EVENT_WINDOWS }
        }
        _ => return,
    };
    push_event(HWND(CONTROL.get() as _), Event::Shell(WIN_EVENT + code, hwnd));
}

pub struct Hooks {
    foreground: HWINEVENTHOOK,
    windows: Vec<HWINEVENTHOOK>,
    moves: Option<HWINEVENTHOOK>,
}

fn hook(first: u32, last: u32) -> HWINEVENTHOOK {
    unsafe { SetWinEventHook(first, last, None, Some(on_event), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) }
}

impl Hooks {
    pub fn new(control: HWND) -> Self {
        CONTROL.set(control.0 as isize);
        let mut out = Self {
            foreground: hook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            windows: Vec::new(),
            moves: None,
        };
        out.rest(false);
        out
    }

    /// At rest only the change of the foreground window is reported.
    pub fn rest(&mut self, on: bool) {
        if on {
            for h in self.windows.drain(..).chain(self.moves.take()) {
                unsafe {
                    let _ = UnhookWinEvent(h);
                }
            }
        } else if self.windows.is_empty() {
            self.windows = vec![
                hook(EVENT_SYSTEM_MOVESIZESTART, EVENT_SYSTEM_MOVESIZEEND),
                hook(EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
                hook(EVENT_OBJECT_SHOW, EVENT_OBJECT_HIDE),
                hook(EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
            ];
        }
    }

    /// Position changes are only watched for the thread of the foreground window. A global hook would
    /// wake this process for every pointer movement on the system.
    pub fn follow(&mut self, hwnd: HWND) {
        unsafe {
            if let Some(h) = self.moves.take() {
                let _ = UnhookWinEvent(h);
            }
            let mut pid = 0;
            let tid = GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if tid != 0 && pid != GetCurrentProcessId() {
                self.moves = Some(SetWinEventHook(
                    EVENT_OBJECT_LOCATIONCHANGE,
                    EVENT_OBJECT_LOCATIONCHANGE,
                    None,
                    Some(on_event),
                    pid,
                    tid,
                    WINEVENT_OUTOFCONTEXT,
                ));
            }
        }
    }
}

impl Drop for Hooks {
    fn drop(&mut self) {
        self.rest(true);
        unsafe {
            let _ = UnhookWinEvent(self.foreground);
        }
    }
}
