//! Who owns a monitor: nobody, windows that lie where the dock wants to be, or a full-screen program.
//!
//! The judgement looks at the windows of each monitor from front to back instead of only at the window
//! with the focus. A film on the second monitor stays undisturbed while somebody types on the first,
//! and the Alt+Tab switcher does not bring the dock back over a game.

use crate::platform::shell::class_name;
use crate::platform::tasks::{frame_bounds, is_cloaked, is_shell_surface};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Shell::{
    QUNS_BUSY, QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::BOOL;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Presence {
    /// Nothing is in the way of the dock.
    #[default]
    Free,
    /// A window covers the place of the dock: maximised, snapped or simply large.
    Obstructed,
    /// A program fills the monitor without a frame: game, film, slide show, browser in F11.
    Fullscreen,
}

/// A visible window of another program.
#[derive(Clone, Debug)]
pub struct Seen {
    pub hwnd: isize,
    /// What can be seen of it, without the invisible resize border.
    pub frame: RECT,
    pub client: RECT,
    /// Has a title bar or a border to resize it with.
    pub framed: bool,
    pub maximised: bool,
    /// Stays above others by its own wish: mini players, sticky notes.
    pub topmost: bool,
    /// Tooltips, tool palettes, invisible helpers. They never count as the program in front.
    pub minor: bool,
    /// Nothing can be seen through it.
    pub opaque: bool,
}

/// All foreign windows that can be seen, front to back.
pub fn visible_windows(own: &[isize]) -> Vec<Seen> {
    struct Ctx<'a> {
        own: &'a [isize],
        out: Vec<Seen>,
    }
    unsafe extern "system" fn each(h: HWND, l: LPARAM) -> BOOL {
        unsafe {
            // SAFETY: `l` is the context below. `EnumWindows` calls back before it returns, from this thread.
            let c = &mut *(l.0 as *mut Ctx);
            let ex = WINDOW_EX_STYLE(GetWindowLongW(h, GWL_EXSTYLE) as u32);
            // Click-through windows are overlays of drivers and recorders. They are not in anybody's way.
            if !IsWindowVisible(h).as_bool()
                || IsIconic(h).as_bool()
                || ex.contains(WS_EX_TRANSPARENT)
                || c.own.contains(&(h.0 as isize))
                || is_cloaked(h)
                || is_shell_surface(h)
                // Another Meniscus, as during development.
                || class_name(h).starts_with("Meniscus")
            {
                return true.into();
            }
            let frame = frame_bounds(h);
            if frame.right - frame.left <= 8 || frame.bottom - frame.top <= 8 {
                return true.into();
            }
            let style = WINDOW_STYLE(GetWindowLongW(h, GWL_STYLE) as u32);
            let mut client = RECT::default();
            let _ = GetClientRect(h, &mut client);
            let mut p = POINT::default();
            let _ = ClientToScreen(h, &mut p);
            c.out.push(Seen {
                hwnd: h.0 as isize,
                frame,
                client: RECT { left: p.x, top: p.y, right: p.x + client.right, bottom: p.y + client.bottom },
                framed: style.contains(WS_CAPTION) || style.contains(WS_THICKFRAME),
                maximised: style.contains(WS_MAXIMIZE),
                topmost: ex.contains(WS_EX_TOPMOST),
                minor: ex.contains(WS_EX_TOOLWINDOW)
                    || ex.contains(WS_EX_NOACTIVATE)
                    || frame.right - frame.left < 160
                    || frame.bottom - frame.top < 100,
                opaque: !ex.contains(WS_EX_LAYERED),
            });
            true.into()
        }
    }
    let mut c = Ctx { own, out: Vec::new() };
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut c as *mut _ as isize));
    }
    c.out
}

/// Windows itself reports a full-screen program, which also covers exclusive Direct3D modes whose
/// window says nothing useful. Only asked for a window that fills its monitor.
pub fn reported_fullscreen(foreground: HWND) -> bool {
    match unsafe { SHQueryUserNotificationState() } {
        Ok(s) if s == QUNS_RUNNING_D3D_FULL_SCREEN || s == QUNS_PRESENTATION_MODE => true,
        // "Busy" is also said of ordinary maximised windows while the taskbar hides. Store apps keep
        // their frame in full screen, so for them it is the only sign there is.
        Ok(s) if s == QUNS_BUSY => class_name(foreground) == "ApplicationFrameWindow",
        _ => false,
    }
}

/// `a` reaches every edge of `m`. Some programs stay a pixel short or stick out.
fn fills(a: &RECT, m: &RECT) -> bool {
    const SLACK: i32 = 2;
    a.left <= m.left + SLACK && a.top <= m.top + SLACK && a.right >= m.right - SLACK && a.bottom >= m.bottom - SLACK
}

fn overlap(a: &RECT, b: &RECT) -> i64 {
    let w = (a.right.min(b.right) - a.left.max(b.left)).max(0) as i64;
    let h = (a.bottom.min(b.bottom) - a.top.max(b.top)).max(0) as i64;
    w * h
}

impl Seen {
    /// Most of it lies on this monitor, or it fills it, as games across several monitors do.
    fn belongs_to(&self, m: &RECT) -> bool {
        let f = &self.frame;
        let area = (f.right - f.left) as i64 * (f.bottom - f.top) as i64;
        fills(f, m) || overlap(f, m) * 2 > area
    }

    fn is_fullscreen(&self, m: &RECT) -> bool {
        if !fills(&self.frame, m) {
            return false;
        }
        // A maximised window also fills the monitor while no taskbar takes space, but it keeps its frame.
        // A window with a frame that lies outside of the monitor shows nothing but its content.
        !self.framed || (!self.maximised && fills(&self.client, m))
    }
}

/// `windows` from front to back. `dock` is the place of the dock at rest. `reported` is the window that
/// Windows itself calls full-screen, if there is one.
pub fn judge(
    windows: &[Seen],
    monitor: &RECT,
    dock: Option<&RECT>,
    foreground: isize,
    reported: Option<isize>,
) -> Presence {
    let here = || windows.iter().filter(|w| w.belongs_to(monitor));
    // Mini players and notes float above a film without ending it.
    let front = here().find(|w| !w.minor && (!w.topmost || w.hwnd == foreground || w.is_fullscreen(monitor)));
    if front.is_some_and(|w| w.is_fullscreen(monitor) || (reported == Some(w.hwnd) && fills(&w.frame, monitor))) {
        return Presence::Fullscreen;
    }
    let blocked = dock.is_some_and(|d| windows.iter().any(|w| !w.minor && overlap(&w.frame, d) > 0));
    if blocked { Presence::Obstructed } else { Presence::Free }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: RECT = RECT { left: 0, top: 0, right: 2560, bottom: 1440 };
    /// A second monitor to the left with another size.
    const B: RECT = RECT { left: -1920, top: 120, right: 0, bottom: 1200 };
    const DOCK: RECT = RECT { left: 900, top: 1350, right: 1660, bottom: 1432 };
    const DOCK_B: RECT = RECT { left: -1300, top: 1120, right: -600, bottom: 1192 };

    fn window(hwnd: isize, l: i32, t: i32, r: i32, b: i32) -> Seen {
        let frame = RECT { left: l, top: t, right: r, bottom: b };
        let client = RECT { top: t + 32, ..frame };
        Seen { hwnd, frame, client, framed: true, maximised: false, topmost: false, minor: false, opaque: true }
    }

    fn borderless(hwnd: isize, m: RECT) -> Seen {
        Seen { hwnd, frame: m, client: m, framed: false, maximised: false, topmost: false, minor: false, opaque: true }
    }

    fn maximised(hwnd: isize, m: RECT) -> Seen {
        Seen { maximised: true, ..window(hwnd, m.left, m.top, m.right, m.bottom) }
    }

    fn on_a(w: &[Seen], front: isize) -> Presence {
        judge(w, &A, Some(&DOCK), front, None)
    }

    #[test]
    fn the_desktop_and_small_windows_leave_the_dock_alone() {
        assert_eq!(on_a(&[], 0), Presence::Free);
        assert_eq!(on_a(&[window(1, 100, 100, 900, 800)], 1), Presence::Free);
    }

    #[test]
    fn maximised_snapped_and_low_windows_move_it_out_of_the_way() {
        assert_eq!(on_a(&[maximised(1, A)], 1), Presence::Obstructed);
        assert_eq!(on_a(&[window(1, 0, 0, 1280, 1440)], 1), Presence::Obstructed);
        assert_eq!(on_a(&[window(1, 1000, 900, 1500, 1400)], 1), Presence::Obstructed);
    }

    #[test]
    fn borderless_windows_own_the_monitor() {
        assert_eq!(on_a(&[borderless(1, A)], 1), Presence::Fullscreen);
        // A pixel short, or sticking out.
        assert_eq!(on_a(&[borderless(1, RECT { bottom: 1439, ..A })], 1), Presence::Fullscreen);
        assert_eq!(
            on_a(&[borderless(1, RECT { left: -4, top: -4, right: 2564, bottom: 1444 })], 1),
            Presence::Fullscreen
        );
        // Browsers keep the maximised style when F11 takes their frame away.
        assert_eq!(on_a(&[Seen { maximised: true, ..borderless(1, A) }], 1), Presence::Fullscreen);
        // The frame is still there but outside of the monitor.
        let pushed = Seen { client: A, ..window(1, -8, -31, 2568, 1448) };
        assert_eq!(on_a(&[pushed], 1), Presence::Fullscreen);
    }

    #[test]
    fn alt_tab_keeps_the_game_until_another_window_is_in_front() {
        let game = borderless(1, A);
        // The switcher is a shell surface and not in the list; the focus is on it.
        assert_eq!(on_a(std::slice::from_ref(&game), 99), Presence::Fullscreen);
        let other = window(2, 300, 200, 1500, 1000);
        assert_eq!(on_a(&[other.clone(), game.clone()], 2), Presence::Obstructed);
        assert_eq!(on_a(&[game, other], 1), Presence::Fullscreen);
    }

    #[test]
    fn floating_helpers_do_not_end_a_film() {
        let mini = Seen { topmost: true, ..window(3, 2000, 100, 2500, 400) };
        let tip = Seen { minor: true, ..window(4, 1000, 1300, 1400, 1430) };
        assert_eq!(on_a(&[mini.clone(), tip.clone(), borderless(1, A)], 1), Presence::Fullscreen);
        assert_eq!(on_a(&[mini, tip], 0), Presence::Free);
    }

    #[test]
    fn monitors_are_judged_separately() {
        let film = borderless(1, B);
        let editor = window(2, 100, 100, 900, 800);
        let list = [editor, film];
        assert_eq!(judge(&list, &A, Some(&DOCK), 2, None), Presence::Free);
        assert_eq!(judge(&list, &B, Some(&DOCK_B), 2, None), Presence::Fullscreen);
        // One picture across both monitors.
        let wide = [borderless(5, RECT { left: -1920, top: 0, right: 2560, bottom: 1440 })];
        assert_eq!(judge(&wide, &A, Some(&DOCK), 5, None), Presence::Fullscreen);
        assert_eq!(judge(&wide, &B, Some(&DOCK_B), 5, None), Presence::Fullscreen);
    }

    #[test]
    fn windows_own_report_counts_for_framed_programs() {
        let store = maximised(7, A);
        assert_eq!(judge(std::slice::from_ref(&store), &A, Some(&DOCK), 7, Some(7)), Presence::Fullscreen);
        assert_eq!(judge(&[store], &A, Some(&DOCK), 7, None), Presence::Obstructed);
    }
}
