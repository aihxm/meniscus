//! The parts of the Windows shell Meniscus works with: taskbar, application bars, desktop layer.

use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, Result, w};

/// The main taskbar of Explorer. `tray::Host` uses the same class in our own process.
pub fn explorer_tray() -> Option<HWND> {
    unsafe {
        let me = windows::Win32::System::Threading::GetCurrentProcessId();
        let mut last = None;
        while let Ok(h) = FindWindowExW(None, last, w!("Shell_TrayWnd"), None) {
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            if pid != me && is_explorer(pid) {
                return Some(h);
            }
            last = Some(h);
        }
        None
    }
}

/// Another desktop replacement may have a tray window too. Only the one of Explorer counts.
fn is_explorer(pid: u32) -> bool {
    crate::platform::tasks::program_path(pid).ends_with("\\explorer.exe")
}

fn taskbars() -> Vec<HWND> {
    let mut out = Vec::new();
    unsafe {
        out.extend(explorer_tray());
        let mut last = None;
        while let Ok(h) = FindWindowExW(None, last, w!("Shell_SecondaryTrayWnd"), None) {
            out.push(h);
            last = Some(h);
        }
    }
    out
}

pub fn taskbar_state() -> u32 {
    unsafe {
        let mut d = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, ..Default::default() };
        SHAppBarMessage(ABM_GETSTATE, &mut d) as u32
    }
}

pub fn set_taskbar_state(state: u32) {
    unsafe {
        let mut d = APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, ..Default::default() };
        if let Some(h) = taskbars().first() {
            d.hWnd = *h;
        }
        d.lParam = LPARAM(state as isize);
        SHAppBarMessage(ABM_SETSTATE, &mut d);
    }
}

/// Auto-hide releases the space the taskbar reserves, hiding the window keeps it from sliding in.
pub fn hide_taskbar() {
    if taskbar_state() != ABS_AUTOHIDE {
        set_taskbar_state(ABS_AUTOHIDE);
    }
    set_taskbar_visible(false);
}

pub fn set_taskbar_visible(on: bool) {
    unsafe {
        for h in taskbars() {
            if IsWindowVisible(h).as_bool() != on {
                let _ = ShowWindow(h, if on { SW_SHOWNOACTIVATE } else { SW_HIDE });
            }
        }
    }
}

pub fn is_taskbar(hwnd: HWND) -> bool {
    matches!(class_name(hwnd).as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
}

/// Surfaces that belong to the taskbar: while one of them is active, the taskbar stays.
pub fn is_flyout(hwnd: HWND) -> bool {
    is_taskbar(hwnd)
        || matches!(
            class_name(hwnd).as_str(),
            "NotifyIconOverflowWindow"
                | "TopLevelWindowForOverflowXamlIsland"
                | "Windows.UI.Core.CoreWindow"
                | "XamlExplorerHostIslandWindow"
                | "ControlCenterWindow"
                | "Shell_InputSwitchTopLevelWindow"
        )
}

/// The window in which Windows shows notifications while they are new. It belongs to the shell
/// experience host, whose other windows have other names.
pub fn is_banner(hwnd: HWND) -> bool {
    if class_name(hwnd) != "Windows.UI.Core.CoreWindow" {
        return false;
    }
    use windows::Win32::System::Threading::*;
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        let mut b = [0u16; 520];
        let mut n = b.len() as u32;
        let ok =
            QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, windows::core::PWSTR(b.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(p);
        ok && String::from_utf16_lossy(&b[..n as usize]).ends_with("\\ShellExperienceHost.exe")
    }
}

/// The dialogue in which Windows itself asks what to do: shut down, restart, sleep or sign out.
pub fn shutdown_dialog() {
    use windows::Win32::UI::Shell::{IShellDispatch, Shell};
    unsafe {
        let shell: Result<IShellDispatch> = CoCreateInstance(&Shell, None, CLSCTX_ALL);
        if let Ok(s) = shell {
            let _ = s.ShutdownWindows();
        }
    }
}

pub fn class_name(hwnd: HWND) -> String {
    let mut b = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

/// What Explorer does for the session apart from drawing: minimised windows vanish instead of lying
/// around as title bars. Lasts until the user signs out.
pub fn act_as_shell() {
    unsafe {
        let mut m = MINIMIZEDMETRICS { cbSize: size_of::<MINIMIZEDMETRICS>() as u32, ..Default::default() };
        let _ =
            SystemParametersInfoW(SPI_GETMINIMIZEDMETRICS, m.cbSize, Some(&mut m as *mut _ as _), Default::default());
        m.iArrange = MINIMIZEDMETRICS_ARRANGE(ARW_HIDE);
        let _ =
            SystemParametersInfoW(SPI_SETMINIMIZEDMETRICS, m.cbSize, Some(&mut m as *mut _ as _), Default::default());
    }
}

/// Area for maximised windows. Application bars need Explorer, this works without.
pub fn set_work_area(mut r: RECT) {
    use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect};
    unsafe {
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        // Every program is told about a change, so there had better be one.
        if GetMonitorInfoW(MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST), &mut i).as_bool() && i.rcWork == r {
            return;
        }
        let _ = SystemParametersInfoW(SPI_SETWORKAREA, 0, Some(&mut r as *mut _ as _), SPIF_SENDCHANGE);
    }
}

/// Reserves screen space for a bar through the documented application-bar protocol.
pub struct AppBar {
    hwnd: HWND,
}

impl AppBar {
    pub fn register(hwnd: HWND) -> Self {
        unsafe {
            let mut d = Self::data(hwnd);
            d.uCallbackMessage = crate::platform::window::WM_APPBAR;
            SHAppBarMessage(ABM_NEW, &mut d);
        }
        Self { hwnd }
    }

    fn data(hwnd: HWND) -> APPBARDATA {
        APPBARDATA { cbSize: size_of::<APPBARDATA>() as u32, hWnd: hwnd, ..Default::default() }
    }

    pub fn reserve(&self, edge: u32, monitor: RECT, thickness: i32) {
        unsafe {
            let mut d = Self::data(self.hwnd);
            d.uEdge = edge;
            d.rc = monitor;
            if edge == ABE_TOP {
                d.rc.bottom = d.rc.top + thickness;
            } else {
                d.rc.top = d.rc.bottom - thickness;
            }
            SHAppBarMessage(ABM_QUERYPOS, &mut d);
            if edge == ABE_TOP {
                d.rc.bottom = d.rc.top + thickness;
            } else {
                d.rc.top = d.rc.bottom - thickness;
            }
            SHAppBarMessage(ABM_SETPOS, &mut d);
        }
    }
}

impl Drop for AppBar {
    fn drop(&mut self) {
        unsafe {
            SHAppBarMessage(ABM_REMOVE, &mut Self::data(self.hwnd));
        }
    }
}

/// Creates a window between the wallpaper and the desktop icons. The user's own wallpaper is never
/// touched: when this window goes away, for whatever reason, the old picture is simply visible again.
pub fn create_desktop_window() -> Result<HWND> {
    if crate::shell_mode::standalone() {
        // Without Explorer there is nothing to slip under. The window lies below all others.
        return unsafe {
            CreateWindowExW(
                WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("MeniscusVisual"),
                w!("Meniscus wallpaper"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                Some(crate::platform::window::instance()),
                None,
            )
        };
    }
    unsafe {
        let progman = FindWindowW(w!("Progman"), None)?;
        // Asks Explorer to split the wallpaper from the icon view. It ignores the message when that
        // has already happened.
        let mut r = 0usize;
        SendMessageTimeoutW(progman, 0x052C, WPARAM(0xD), LPARAM(1), SMTO_NORMAL, 1000, Some(&mut r));

        let view = FindWindowExW(Some(progman), None, w!("SHELLDLL_DefView"), None).ok();
        // Windows 11 24H2 and later keep icons and wallpaper inside Progman. Earlier versions move the
        // icons to a top-level WorkerW and leave an empty one behind it.
        let (parent, above) = if let Some(v) = view {
            (progman, Some(v))
        } else {
            (legacy_worker().ok_or_else(|| windows::core::Error::from(E_FAIL))?, None)
        };
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_NOREDIRECTIONBITMAP | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE,
            w!("MeniscusVisual"),
            w!("Meniscus wallpaper"),
            WS_CHILD,
            0,
            0,
            1,
            1,
            Some(parent),
            None,
            Some(crate::platform::window::instance()),
            None,
        )?;
        SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
        if let Some(v) = above {
            let _ = SetWindowPos(hwnd, Some(v), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        Ok(hwnd)
    }
}

fn legacy_worker() -> Option<HWND> {
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        unsafe {
            if FindWindowExW(Some(h), None, w!("SHELLDLL_DefView"), None).is_ok()
                && let Ok(w) = FindWindowExW(None, Some(h), w!("WorkerW"), None)
            {
                // SAFETY: `l` is the variable below, which outlives `EnumWindows`.
                *(l.0 as *mut HWND) = w;
            }
            true.into()
        }
    }
    let mut out = HWND::default();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut out as *mut _ as isize));
    }
    (!out.is_invalid()).then_some(out)
}

/// Moves a desktop-layer window over one monitor. Coordinates are relative to its parent.
pub fn place_desktop_window(hwnd: HWND, bounds: RECT) {
    unsafe {
        let mut origin = RECT::default();
        if let Ok(p) = GetParent(hwnd) {
            let _ = GetWindowRect(p, &mut origin);
        }
        let alone = crate::shell_mode::standalone();
        let _ = SetWindowPos(
            hwnd,
            alone.then_some(HWND_BOTTOM),
            bounds.left - origin.left,
            bounds.top - origin.top,
            bounds.right - bounds.left,
            bounds.bottom - bounds.top,
            SWP_NOACTIVATE | SWP_SHOWWINDOW | if alone { Default::default() } else { SWP_NOZORDER },
        );
    }
}

/// The desktop background set in Windows for one monitor, as RGBA: its picture, or its plain colour.
pub fn wallpaper_pixels(index: usize, w: u32, h: u32) -> std::result::Result<Vec<u8>, String> {
    unsafe {
        let desk: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL).map_err(|e| e.message())?;
        let path = || -> Result<std::path::PathBuf> {
            let id = desk.GetMonitorDevicePathAt(index as u32)?;
            let p = desk.GetWallpaper(PCWSTR(id.0));
            windows::Win32::System::Com::CoTaskMemFree(Some(id.0 as _));
            let p = p?;
            let s = p.to_string();
            windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as _));
            Ok(s.unwrap_or_default().into())
        };
        match path() {
            Ok(p) if p.is_file() => {
                crate::utils::image::load_cover(&p, w, h).map_err(|e| format!("{}: {}", p.display(), e.message()))
            }
            _ => {
                let c = desk.GetBackgroundColor().map_err(|e| e.message())?.0.to_le_bytes();
                Ok([c[0], c[1], c[2], 255].repeat((w * h) as usize))
            }
        }
    }
}

/// Opens a document, folder, program or `ms-settings:` address.
pub fn open(target: &str) -> std::result::Result<(), String> {
    open_with(target, None)
}

/// Lets the user choose a program in the file dialogue of Windows.
pub fn pick_program() -> Option<String> {
    unsafe {
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
        let kinds = [Common::COMDLG_FILTERSPEC { pszName: w!("Programs"), pszSpec: w!("*.exe") }];
        d.SetFileTypes(&kinds).ok()?;
        d.SetTitle(w!("Choose the program of a game")).ok()?;
        d.Show(None).ok()?;
        let name = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(name.0 as _));
        path
    }
}

pub fn open_with(target: &str, args: Option<&str>) -> std::result::Result<(), String> {
    let t = HSTRING::from(target);
    let a = args.map(HSTRING::from);
    let info = unsafe {
        let mut i = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_ASYNCOK,
            lpFile: PCWSTR(t.as_ptr()),
            lpParameters: a.as_ref().map_or(PCWSTR::null(), |a| PCWSTR(a.as_ptr())),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        ShellExecuteExW(&mut i)
    };
    info.map_err(|e| format!("{target}: {}", e.message()))
}

/// Number of items in the recycle bin.
pub fn recycle_bin_count() -> i64 {
    unsafe {
        let mut i = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
        let _ = SHQueryRecycleBinW(None, &mut i);
        i.i64NumItems
    }
}

/// Windows shows its own confirmation before anything is deleted.
pub fn empty_recycle_bin() {
    unsafe {
        let _ = SHEmptyRecycleBinW(None, None, 0);
    }
}

/// After sign-in the program may start before Explorer has built the desktop.
pub fn wait_for_desktop() {
    for _ in 0..150 {
        unsafe {
            if FindWindowW(w!("Shell_TrayWnd"), None).is_ok() && FindWindowW(w!("Progman"), None).is_ok() {
                return;
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}
