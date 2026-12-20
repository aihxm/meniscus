//! Tray icons of other programs.
//!
//! Windows offers no list of them. Two ways lead there, and the first one is always available:
//!
//! **The native overflow.** `open_overflow` presses the "show hidden icons" button of the hidden taskbar
//! through UI Automation, a documented interface made for exactly that: operating the controls of other
//! programs. The flyout that opens is the one of Windows, with every icon, menu and tooltip working.
//!
//! **A tray of our own**, only when the user switches it on. Programs hand their icons to
//! `Shell_NotifyIcon`, which looks for a window of the class `Shell_TrayWnd` and sends it a message.
//! `Host` is such a window, placed in front of the one of Explorer. It notes what it sees and passes
//! every message on, so the native taskbar stays complete. Neither the window class nor the layout of the
//! message is documented. Both have been the same since Windows 2000, and other desktop replacements
//! depend on them too. What can go wrong, and what was done about it:
//!
//! * A host that hangs would hold up every program that changes an icon. It therefore runs on a thread
//!   of its own that does nothing else, and gives Explorer two seconds at most to answer.
//! * A host that ends leaves nothing behind: the next lookup finds Explorer again, which knows all icons.
//! * Programs that look for children of the taskbar, for instance to place a window next to the clock,
//!   do not find any in ours. They fall back to their defaults.
//! * Should the layout ever change, the signature or the size no longer fit. The message is then
//!   passed on without being read, and our tray stays empty while the one of Windows goes on working.
//!
//! In shell mode there is no Explorer to pass anything on to, and `Host` is the only tray there is.

use crate::platform::shell::explorer_tray;
use crate::platform::worker::{Message, post};
use crate::renderer::icons::IconPixels;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Mutex, mpsc};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BSTR, GUID, Interface, PCWSTR, w};

// ---------------------------------------------------------------------------- native overflow

/// Opens the flyout with the hidden icons of Windows. Fails when there is none.
pub fn open_overflow() -> Result<(), String> {
    let run = || -> windows::core::Result<bool> {
        unsafe {
            let Some(tray) = explorer_tray() else { return Ok(false) };
            // The controls live in a child window that shows the XAML part of the taskbar.
            let bridge =
                FindWindowExW(Some(tray), None, w!("Windows.UI.Composition.DesktopWindowContentBridge"), None)?;
            let a: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            let is = |id, v: &str| {
                a.CreatePropertyCondition(id, &windows::Win32::System::Variant::VARIANT::from(BSTR::from(v)))
            };
            let wanted = a.CreateAndCondition(
                &is(UIA_AutomationIdPropertyId, "SystemTrayIcon")?,
                &is(UIA_ClassNamePropertyId, "SystemTray.NormalButton")?,
            )?;
            let all = a.ElementFromHandle(bridge)?.FindAll(TreeScope_Descendants, &wanted)?;
            for i in 0..all.Length()? {
                let press = all.GetElement(i)?.GetCurrentPattern(UIA_InvokePatternId);
                if let Ok(p) = press.and_then(|p| p.cast::<IUIAutomationInvokePattern>()) {
                    p.Invoke()?;
                    return Ok(true);
                }
            }
            Ok(false)
        }
    };
    match run() {
        Ok(true) => Ok(()),
        Ok(false) => Err("Windows keeps no hidden icons at the moment.".into()),
        Err(e) => Err(e.message()),
    }
}

// -------------------------------------------------------------------------------------- items

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Left,
    Double,
    Right,
    Middle,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    /// Also the key of its picture.
    pub key: u64,
    pub tip: String,
    /// Program behind it, lower case.
    pub exe: String,
    window: isize,
    id: u32,
    callback: u32,
    version: u32,
    hidden: bool,
    picture: u64,
}

static ITEMS: Mutex<Vec<Item>> = Mutex::new(Vec::new());
static TOLD: AtomicBool = AtomicBool::new(false);
static WINDOW: AtomicIsize = AtomicIsize::new(0);

fn items_mut<T>(f: impl FnOnce(&mut Vec<Item>) -> T) -> T {
    f(&mut ITEMS.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Icons that are to be seen now. Programs that ended without saying goodbye are dropped.
pub fn items() -> Vec<Item> {
    TOLD.store(false, Ordering::Release);
    items_mut(|l| {
        l.retain(|i| unsafe { IsWindow(Some(HWND(i.window as _))).as_bool() });
        l.iter().filter(|i| !i.hidden).cloned().collect()
    })
}

fn changed() {
    if !TOLD.swap(true, Ordering::AcqRel) {
        post(Message::TrayChanged);
    }
}

/// Tells the program that its icon was pressed, the way the taskbar does.
pub fn press(item: &Item, how: Press, at: POINT) {
    const NIN_SELECT: u32 = WM_USER;
    let window = HWND(item.window as _);
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(window, Some(&mut pid));
        // Its menu closes by itself only when it may come to the front.
        let _ = AllowSetForegroundWindow(pid);
        let send = |m: u32| {
            let (w, l) = if item.version >= 4 {
                (
                    ((at.y as u32 & 0xFFFF) << 16 | at.x as u32 & 0xFFFF) as usize,
                    ((item.id & 0xFFFF) << 16 | m & 0xFFFF) as isize,
                )
            } else {
                (item.id as usize, m as isize)
            };
            let _ = SendNotifyMessageW(window, item.callback, WPARAM(w), LPARAM(l));
        };
        send(WM_MOUSEMOVE);
        match how {
            Press::Left => {
                send(WM_LBUTTONDOWN);
                send(WM_LBUTTONUP);
                if item.version >= 3 {
                    send(NIN_SELECT);
                }
            }
            Press::Double => {
                send(WM_LBUTTONDBLCLK);
                send(WM_LBUTTONUP);
            }
            Press::Right => {
                send(WM_RBUTTONDOWN);
                send(WM_RBUTTONUP);
                if item.version >= 3 {
                    send(WM_CONTEXTMENU);
                }
            }
            Press::Middle => {
                send(WM_MBUTTONDOWN);
                send(WM_MBUTTONUP);
            }
        }
    }
}

// --------------------------------------------------------------------------------- the message

const SIGNATURE: u32 = 0x3475_3423;
const ADD: u32 = 0;
const MODIFY: u32 = 1;
const DELETE: u32 = 2;
const SET_VERSION: u32 = 4;

/// What a program sends. The same layout for 32-bit and 64-bit programs, handles have 32 bits.
#[derive(Debug, Default, PartialEq)]
struct Request {
    message: u32,
    window: u32,
    id: u32,
    callback: Option<u32>,
    icon: Option<u32>,
    tip: Option<String>,
    /// New state and which bits of it count.
    state: Option<(u32, u32)>,
    version: u32,
    guid: Option<GUID>,
    /// Title and text of a balloon.
    info: Option<(String, String)>,
}

fn parse(b: &[u8]) -> Option<Request> {
    let u = |at: usize| b.get(at..at + 4).map(|s| u32::from_le_bytes(s.try_into().unwrap()));
    let text = |at: usize, n: usize| -> Option<String> {
        let w: Vec<u16> = b
            .get(at..at + n * 2)?
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|c| *c != 0)
            .collect();
        Some(String::from_utf16_lossy(&w))
    };
    if u(0)? != SIGNATURE {
        return None;
    }
    // The structure of the program begins after signature and message.
    const N: usize = 8;
    let size = u(N)? as usize;
    // Every size programs have used since Windows 2000. Anything else is a layout we do not know.
    if !(152..=1024).contains(&size) || b.len() < N + 24 {
        return None;
    }
    let flags = u(N + 12)?;
    let on = |f: u32| flags & f != 0;
    let long = size >= 900;
    Some(Request {
        message: u(4)?,
        window: u(N + 4)?,
        id: u(N + 8)?,
        callback: on(1).then(|| u(N + 16)).flatten(),
        icon: on(2).then(|| u(N + 20)).flatten(),
        tip: on(4).then(|| text(N + 24, if long { 128 } else { 64 })).flatten(),
        state: (on(8) && long).then(|| Some((u(N + 280)?, u(N + 284)?))).flatten(),
        version: if long { u(N + 800).unwrap_or(0) } else { 0 },
        guid: (on(0x20) && size >= 952)
            .then(|| b.get(N + 936..N + 952).map(|g| unsafe { std::ptr::read_unaligned(g.as_ptr() as *const GUID) }))
            .flatten(),
        info: (on(0x10) && long).then(|| Some((text(N + 804, 64)?, text(N + 288, 256)?))).flatten(),
    })
}

/// Takes the request into the list. Returns whether the icon was known, and its key.
fn apply(list: &mut Vec<Item>, r: &Request) -> (bool, u64) {
    let key = match r.guid {
        Some(g) => crate::utils::hash(&format!("tray {g:?}")),
        None => crate::utils::hash(&format!("tray {} {}", r.window, r.id)),
    };
    let at = list.iter().position(|i| i.key == key);
    match r.message {
        DELETE => {
            if let Some(i) = at {
                list.remove(i);
            }
        }
        ADD | MODIFY => {
            // Some programs only ever change their icon, and Explorer does not mind. After a restart of
            // Meniscus this is also how the list fills up again.
            if at.is_none() && r.window != 0 {
                list.push(Item { key, ..Default::default() });
            }
            let i = at.or(list.len().checked_sub(1)).filter(|i| list[*i].key == key);
            if let Some(i) = i.map(|i| &mut list[i]) {
                i.id = r.id;
                // Handles are sign extended, as Windows does between 32 and 64 bits.
                i.window = if r.window != 0 { r.window as i32 as isize } else { i.window };
                i.callback = r.callback.unwrap_or(i.callback);
                if let Some(t) = &r.tip {
                    i.tip = t.replace("\r\n", "\n").replace('\r', "\n").trim().to_owned();
                }
                if let Some((state, mask)) = r.state {
                    const HIDDEN: u32 = 1;
                    if mask & HIDDEN != 0 {
                        i.hidden = state & HIDDEN != 0;
                    }
                }
            }
        }
        SET_VERSION => {
            if let Some(i) = at {
                list[i].version = r.version;
            }
        }
        _ => {}
    }
    (at.is_some(), key)
}

// --------------------------------------------------------------------------------------- host

/// Our window in front of the taskbar. Ends with this object.
pub struct Host {
    thread: u32,
    join: Option<std::thread::JoinHandle<()>>,
}

impl Host {
    /// `announce` asks all programs to register their icons again, which they do for every new taskbar.
    pub fn new(announce: bool) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel();
        let join = std::thread::Builder::new()
            .name("meniscus-tray".into())
            .spawn(move || unsafe {
                let instance = crate::platform::window::instance();
                let class = WNDCLASSW {
                    lpfnWndProc: Some(proc),
                    hInstance: instance,
                    lpszClassName: w!("Shell_TrayWnd"),
                    ..Default::default()
                };
                RegisterClassW(&class);
                let style = WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE;
                // Programs read the place of the taskbar from its window, so ours has the same one.
                let mut r = RECT::default();
                if let Some(t) = explorer_tray() {
                    let _ = GetWindowRect(t, &mut r);
                }
                let (x, y, w, h) = (r.left, r.top, r.right - r.left, r.bottom - r.top);
                let made = CreateWindowExW(
                    style,
                    w!("Shell_TrayWnd"),
                    PCWSTR::null(),
                    WS_POPUP,
                    x,
                    y,
                    w,
                    h,
                    None,
                    None,
                    Some(instance),
                    None,
                );
                match made {
                    Ok(hwnd) => {
                        WINDOW.store(hwnd.0 as isize, Ordering::Release);
                        raise();
                        let _ = tx.send(Ok(GetCurrentThreadId()));
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e.message()));
                        return;
                    }
                }
                if announce {
                    let _ = SendNotifyMessageW(
                        HWND_BROADCAST,
                        RegisterWindowMessageW(w!("TaskbarCreated")),
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
                let mut m = MSG::default();
                while GetMessageW(&mut m, None, 0, 0).as_bool() {
                    DispatchMessageW(&m);
                }
                let _ = DestroyWindow(HWND(WINDOW.swap(0, Ordering::AcqRel) as _));
                let _ = UnregisterClassW(w!("Shell_TrayWnd"), Some(instance));
            })
            .map_err(|e| e.to_string())?;
        let thread = rx.recv().map_err(|e| e.to_string())??;
        Ok(Self { thread, join: Some(join) })
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        unsafe {
            let _ = PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
        items_mut(|l| l.clear());
    }
}

/// Explorer comes to the front now and then. The first window of the class is the one programs find.
pub fn raise() {
    let h = WINDOW.load(Ordering::Acquire);
    if h != 0 {
        unsafe {
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS | SWP_NOSENDCHANGING;
            let _ = SetWindowPos(HWND(h as _), Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
        }
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let forward = || {
            let t = explorer_tray()?;
            let mut out = 0usize;
            let sent = SendMessageTimeoutW(t, msg, wp, lp, SMTO_ABORTIFHUNG, 2000, Some(&mut out));
            (sent.0 != 0).then_some(LRESULT(out as isize))
        };
        match msg {
            WM_COPYDATA if lp.0 != 0 => {
                // SAFETY: Windows copies the structure and its data into this process and frees them after the answer.
                let d = &*(lp.0 as *const COPYDATASTRUCT);
                const ICONS: usize = 1;
                let known = if d.dwData == ICONS && !d.lpData.is_null() {
                    parse(std::slice::from_raw_parts(d.lpData as *const u8, d.cbData as usize)).map(|r| note(&r))
                } else {
                    None
                };
                // Without Explorer the answer is what it would have said.
                forward().unwrap_or(LRESULT(known.unwrap_or(false) as isize))
            }
            // Programs use these to minimise all windows or to open the dialogue for running a program.
            WM_COMMAND => forward().unwrap_or(LRESULT(0)),
            WM_CLOSE | WM_DESTROY => LRESULT(0),
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}

fn note(r: &Request) -> bool {
    let (known, key, exe) = items_mut(|l| {
        let (known, key) = apply(l, r);
        let i = l.iter().find(|i| i.key == key);
        (known, key, i.filter(|i| i.exe.is_empty()).map(|i| i.window))
    });
    if let Some(window) = exe {
        let path = crate::platform::tasks::program_of(HWND(window as _));
        items_mut(|l| {
            if let Some(i) = l.iter_mut().find(|i| i.key == key) {
                i.exe = path;
            }
        });
    }
    // The program may destroy its icon right after this call, so the picture is taken now.
    if let Some(icon) = r.icon.filter(|i| *i != 0 && r.message != DELETE)
        && let Some(rgba) = crate::platform::apps::icon_pixels(HICON(icon as i32 as isize as _))
    {
        let print = rgba.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x0100_0000_01b3));
        let new = items_mut(|l| {
            l.iter_mut().find(|i| i.key == key).is_some_and(|i| std::mem::replace(&mut i.picture, print) != print)
        });
        if new {
            post(Message::Icon(key, Some(IconPixels::new(rgba))));
        }
    }
    if let Some((title, text)) = r.info.as_ref().filter(|i| !i.1.is_empty())
        && explorer_tray().is_none()
    {
        // Explorer turns balloons into notifications. Without it that is our job.
        post(Message::Balloon(title.clone(), text.clone()));
    }
    changed();
    match r.message {
        ADD => !known,
        _ => known,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds the message the way `Shell_NotifyIcon` does.
    fn message(kind: u32, window: u32, id: u32, flags: u32, tip: &str) -> Vec<u8> {
        let mut b = vec![0u8; 8 + 956];
        let mut put = |at: usize, v: u32| b[at..at + 4].copy_from_slice(&v.to_le_bytes());
        put(0, SIGNATURE);
        put(4, kind);
        put(8, 956);
        put(12, window);
        put(16, id);
        put(20, flags);
        put(24, 0x8001);
        put(8 + 800, 4);
        for (i, c) in tip.encode_utf16().enumerate() {
            b[32 + i * 2..34 + i * 2].copy_from_slice(&c.to_le_bytes());
        }
        b
    }

    #[test]
    fn requests_are_read_and_carried_out() {
        let mut l = Vec::new();
        let r = parse(&message(ADD, 77, 5, 1 | 4, "Volume: 40%")).unwrap();
        assert_eq!((r.callback, r.tip.as_deref(), r.icon), (Some(0x8001), Some("Volume: 40%"), None));
        assert!(!apply(&mut l, &r).0);
        assert!(apply(&mut l, &parse(&message(SET_VERSION, 77, 5, 0, "")).unwrap()).0);
        assert!(apply(&mut l, &parse(&message(MODIFY, 77, 5, 4, "Muted")).unwrap()).0);
        assert_eq!((l.len(), l[0].tip.as_str(), l[0].version, l[0].callback), (1, "Muted", 4, 0x8001));
        apply(&mut l, &parse(&message(ADD, 77, 6, 4, "Second")).unwrap());
        apply(&mut l, &parse(&message(DELETE, 77, 5, 0, "")).unwrap());
        assert_eq!(l.iter().map(|i| i.tip.as_str()).collect::<Vec<_>>(), ["Second"]);
    }

    #[test]
    fn unknown_layouts_are_left_alone() {
        let mut m = message(ADD, 1, 1, 0, "");
        m[0] ^= 1;
        assert_eq!(parse(&m), None);
        let mut m = message(ADD, 1, 1, 0, "");
        m[8..12].copy_from_slice(&5000u32.to_le_bytes());
        assert_eq!(parse(&m), None);
        assert_eq!(parse(&[0x23, 0x34]), None);
        // Cut off in the middle of the text.
        assert!(parse(&message(ADD, 1, 1, 4, "x")[..60]).is_some_and(|r| r.tip.is_none()));
    }

    /// Puts a tray in front of the real one for a moment. Prints numbers only, no names.
    #[test]
    #[ignore]
    fn programs_find_the_host() {
        use windows::Win32::UI::Shell::*;
        unsafe {
            use std::sync::atomic::AtomicU32;
            static GOT: AtomicU32 = AtomicU32::new(0);
            unsafe extern "system" fn mine(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
                if m == WM_APP {
                    GOT.store(GOT.load(Ordering::Relaxed) * 100 + (l.0 as u32 & 0xFFFF) % 100, Ordering::Relaxed);
                }
                unsafe { DefWindowProcW(h, m, w, l) }
            }
            let c = WNDCLASSW { lpfnWndProc: Some(mine), lpszClassName: w!("MeniscusTrayTest"), ..Default::default() };
            RegisterClassW(&c);
            let window = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("MeniscusTrayTest"),
                None,
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let host = Host::new(false).unwrap();
            assert_eq!(FindWindowW(w!("Shell_TrayWnd"), None).unwrap().0 as isize, WINDOW.load(Ordering::Relaxed));
            let mut n = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: window,
                uID: 9,
                uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                uCallbackMessage: WM_APP,
                hIcon: LoadIconW(None, IDI_INFORMATION).unwrap(),
                ..Default::default()
            };
            "Meniscus test".encode_utf16().enumerate().for_each(|(i, c)| n.szTip[i] = c);
            let t = std::time::Instant::now();
            assert!(Shell_NotifyIconW(NIM_ADD, &n).as_bool());
            println!("added in {:?}", t.elapsed());
            n.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            assert!(Shell_NotifyIconW(NIM_SETVERSION, &n).as_bool());
            let l = items();
            assert_eq!(l.len(), 1);
            assert!(
                l[0].tip == "Meniscus test" && l[0].version == 4 && l[0].picture != 0 && l[0].exe.ends_with(".exe")
            );
            // Explorer has been told as well: it knows where its own icon is.
            let who = NOTIFYICONIDENTIFIER {
                cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
                hWnd: window,
                uID: 9,
                ..Default::default()
            };
            println!("Explorer knows the icon: {}", Shell_NotifyIconGetRect(&who).is_ok());
            press(&l[0], Press::Right, POINT { x: 10, y: 20 });
            let mut m = MSG::default();
            let t = std::time::Instant::now();
            while t.elapsed().as_millis() < 200 {
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            // Move 200h, down 204h, up 205h, menu 7Bh.
            assert_eq!(GOT.load(Ordering::Relaxed), 12_16_17_23);
            assert!(Shell_NotifyIconW(NIM_DELETE, &n).as_bool());
            assert!(items().is_empty());
            drop(host);
            assert!(FindWindowW(w!("Shell_TrayWnd"), None).is_ok_and(|h| Some(h) == explorer_tray()));

            if std::env::var_os("MENISCUS_ANNOUNCE").is_some() {
                let host = Host::new(true).unwrap();
                std::thread::sleep(std::time::Duration::from_secs(4));
                let l = items();
                println!(
                    "{} icons, {} with a picture, {} with a text",
                    l.len(),
                    l.iter().filter(|i| i.picture != 0).count(),
                    l.iter().filter(|i| !i.tip.is_empty()).count()
                );
                drop(host);
            }
            let _ = DestroyWindow(window);
        }
    }
}
