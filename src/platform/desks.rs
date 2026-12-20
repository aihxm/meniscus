//! Virtual desktops of Windows.
//!
//! The documented `IVirtualDesktopManager` tells on which desktop a window is, and moves windows of the
//! calling program only. Everything else is closed. What Meniscus does about it:
//!
//! * The list with the names is read from the place Explorer keeps it in the registry. Read only, and
//!   when it is not there the desktops simply do not show up.
//! * Switching presses Ctrl+Win+Left or Right, the documented shortcut.
//! * Moving the window of another program needs the internal service of the shell. It is asked for by an
//!   interface id that Microsoft changes whenever the methods change, so an unknown version answers "no"
//!   instead of doing something else. The call is made by a helper process that lives for a moment
//!   (`--move-to-desktop`), and the documented interface confirms the result.

use windows::Win32::Foundation::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};
use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, PCWSTR, Result, interface, w};

#[derive(Clone, Debug, PartialEq)]
pub struct Desk {
    pub id: GUID,
    pub name: String,
    pub current: bool,
}

const KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\VirtualDesktops");

fn bytes(key: PCWSTR, value: PCWSTR, kind: REG_ROUTINE_FLAGS) -> Option<Vec<u8>> {
    unsafe {
        let mut n = 0;
        RegGetValueW(HKEY_CURRENT_USER, key, value, kind, None, None, Some(&mut n)).ok().ok()?;
        let mut b = vec![0u8; n as usize];
        RegGetValueW(HKEY_CURRENT_USER, key, value, kind, None, Some(b.as_mut_ptr() as _), Some(&mut n)).ok().ok()?;
        b.truncate(n as usize);
        Some(b)
    }
}

/// All desktops from left to right. Empty when Windows does not say, or when there is only one.
pub fn list() -> Vec<Desk> {
    // SAFETY: only called with 16 bytes. They need not be aligned.
    let guid = |b: &[u8]| unsafe { std::ptr::read_unaligned(b.as_ptr() as *const GUID) };
    let Some(ids) = bytes(KEY, w!("VirtualDesktopIDs"), RRF_RT_REG_BINARY) else { return Vec::new() };
    let now = bytes(KEY, w!("CurrentVirtualDesktop"), RRF_RT_REG_BINARY).filter(|b| b.len() == 16).map(|b| guid(&b));
    let mut out: Vec<Desk> = ids
        .as_chunks::<16>()
        .0
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let id = guid(b);
            let key = crate::utils::hstr(format!("{}\\Desktops\\{{{id:?}}}", unsafe { KEY.display() }));
            let name = bytes(PCWSTR(key.as_ptr()), w!("Name"), RRF_RT_REG_SZ)
                .map(|b| {
                    crate::utils::from_wide(
                        &b.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>(),
                    )
                })
                .filter(|s| !s.is_empty());
            Desk { id, name: name.unwrap_or_else(|| format!("Desktop {}", i + 1)), current: now == Some(id) }
        })
        .collect();
    if out.len() < 2 || !out.iter().any(|d| d.current) {
        out.clear();
    }
    out
}

fn manager() -> Result<IVirtualDesktopManager> {
    unsafe { CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_INPROC_SERVER) }
}

/// Desktop of a window, documented. `None` for windows that are on all of them.
pub fn of(hwnd: isize) -> Option<GUID> {
    let id = manager().and_then(|m| unsafe { m.GetWindowDesktopId(HWND(hwnd as _)) }).ok()?;
    (id != GUID::zeroed()).then_some(id)
}

/// Moves windows of other programs, through the helper process. Returns how many arrived.
pub fn send(windows: &[isize], to: GUID) -> std::result::Result<usize, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut c = std::process::Command::new(exe);
    c.arg("--move-to-desktop").arg(format!("{to:?}")).args(windows.iter().map(|w| w.to_string()));
    let status = c.status().map_err(|e| e.to_string())?;
    let there = windows.iter().filter(|w| of(**w) == Some(to)).count();
    match (there, status.code()) {
        (0, Some(2)) => {
            Err("This version of Windows does not let other programs move windows between desktops.".into())
        }
        (0, _) => Err("Windows did not move the window.".into()),
        (n, _) => Ok(n),
    }
}

// ----------------------------------------------------------------------------- helper process

// Layout of Windows 11 24H2 and later. The ids belong to exactly these methods.

#[interface("1841c6d7-4f9d-42c0-af41-8747538f10e5")]
unsafe trait IApplicationViewCollection: IUnknown {
    unsafe fn get_views(&self, out: *mut *mut std::ffi::c_void) -> HRESULT;
    unsafe fn get_views_by_z_order(&self, out: *mut *mut std::ffi::c_void) -> HRESULT;
    unsafe fn get_views_by_app(&self, app: PCWSTR, out: *mut *mut std::ffi::c_void) -> HRESULT;
    unsafe fn get_view_for_hwnd(&self, hwnd: HWND, view: *mut Option<IUnknown>) -> HRESULT;
}

#[interface("53f5ca0b-158f-4124-900c-057158060b27")]
unsafe trait IVirtualDesktopManagerInternal: IUnknown {
    unsafe fn get_count(&self, n: *mut u32) -> HRESULT;
    unsafe fn move_view_to_desktop(&self, view: *mut std::ffi::c_void, desktop: *mut std::ffi::c_void) -> HRESULT;
    unsafe fn can_view_move_desktops(&self, view: *mut std::ffi::c_void, can: *mut i32) -> HRESULT;
    unsafe fn get_current_desktop(&self, out: *mut Option<IUnknown>) -> HRESULT;
    unsafe fn get_desktops(&self, out: *mut Option<IUnknown>) -> HRESULT;
    unsafe fn get_adjacent_desktop(
        &self,
        from: *mut std::ffi::c_void,
        direction: i32,
        out: *mut Option<IUnknown>,
    ) -> HRESULT;
    unsafe fn switch_desktop(&self, desktop: *mut std::ffi::c_void) -> HRESULT;
    unsafe fn switch_desktop_and_move_foreground_view(&self, desktop: *mut std::ffi::c_void) -> HRESULT;
    unsafe fn create_desktop(&self, out: *mut Option<IUnknown>) -> HRESULT;
    unsafe fn move_desktop(&self, desktop: *mut std::ffi::c_void, index: i32) -> HRESULT;
    unsafe fn remove_desktop(&self, desktop: *mut std::ffi::c_void, fallback: *mut std::ffi::c_void) -> HRESULT;
    unsafe fn find_desktop(&self, id: *const GUID, out: *mut Option<IUnknown>) -> HRESULT;
}

const IMMERSIVE_SHELL: GUID = GUID::from_u128(0xc2f03a33_21f5_47fa_b4bb_156362a2f239);
const SERVICE: GUID = GUID::from_u128(0xc5e0cdca_7b6e_41b2_9fc4_d93975cc467b);

/// Body of `--move-to-desktop <id> <window>…`. Exit code 0: asked, 1: failed, 2: not possible here.
pub fn helper(args: &[String]) -> i32 {
    let run = || -> Result<i32> {
        unsafe {
            let Some(id) = args.first().and_then(|s| parse(s)) else { return Ok(1) };
            let shell: IServiceProvider = CoCreateInstance(&IMMERSIVE_SHELL, None, CLSCTX_LOCAL_SERVER)?;
            let views: Result<IApplicationViewCollection> = shell.QueryService(&IApplicationViewCollection::IID);
            let desks: Result<IVirtualDesktopManagerInternal> = shell.QueryService(&SERVICE);
            let (Ok(views), Ok(desks)) = (views, desks) else { return Ok(2) };
            // A first harmless question. Its answer is known, so a wrong layout shows before anything moves.
            let mut n = 0;
            desks.get_count(&mut n).ok()?;
            if n as usize != list().len().max(1) {
                return Ok(2);
            }
            let mut desk = None;
            desks.find_desktop(&id, &mut desk).ok()?;
            let Some(desk) = desk else { return Ok(1) };
            for w in args[1..].iter().filter_map(|w| w.parse::<isize>().ok()) {
                let mut view = None;
                views.get_view_for_hwnd(HWND(w as _), &mut view).ok()?;
                if let Some(v) = view {
                    desks.move_view_to_desktop(v.as_raw(), desk.as_raw()).ok()?;
                }
            }
            Ok(0)
        }
    };
    run().unwrap_or(1)
}

pub fn parse(s: &str) -> Option<GUID> {
    let hex: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    (hex.len() == 32).then(|| u128::from_str_radix(&hex, 16).ok()).flatten().map(GUID::from_u128)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_survive_the_command_line() {
        let g = GUID::from_u128(0x0123_4567_89ab_cdef_0011_2233_4455_6677);
        assert_eq!(parse(&format!("{g:?}")), Some(g));
        assert_eq!(parse(&format!("{{{g:?}}}")), Some(g));
        assert_eq!(parse("nonsense"), None);
    }

    /// Moves a window of this test to another desktop and back, with the calls that work for any program.
    #[test]
    #[ignore]
    fn a_window_changes_desktops() {
        use windows::Win32::UI::WindowsAndMessaging::*;
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let desks = list();
            println!("{} desktops, current {:?}", desks.len(), desks.iter().position(|d| d.current));
            let (Some(now), Some(other)) = (desks.iter().find(|d| d.current), desks.iter().find(|d| !d.current)) else {
                return;
            };
            let h = CreateWindowExW(
                Default::default(),
                w!("STATIC"),
                w!("Meniscus test"),
                WS_OVERLAPPEDWINDOW,
                2300,
                20,
                200,
                80,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            let pump = |ms: u64| {
                let t = std::time::Instant::now();
                let mut m = MSG::default();
                while t.elapsed().as_millis() < ms as u128 {
                    while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                        DispatchMessageW(&m);
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            };
            pump(400);
            let id = h.0 as isize;
            let go = |d: &Desk| {
                let args = [format!("{:?}", d.id), id.to_string()];
                let t = std::thread::spawn(move || {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    helper(&args)
                });
                while !t.is_finished() {
                    pump(20);
                }
                let code = t.join().unwrap();
                pump(300);
                (code, of(id) == Some(d.id))
            };
            assert_eq!(of(id), Some(now.id));
            assert_eq!(go(other), (0, true));
            assert_eq!(go(now), (0, true));
            let _ = DestroyWindow(h);
        }
    }
}
