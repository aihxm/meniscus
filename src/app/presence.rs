//! Keeps the surfaces out of everybody's way: decides per monitor whether the dock stands, steps aside
//! or disappears, watches the screen edges, and switches the live glass on and off.

use super::gaming::CONFIRM;
use super::*;
use crate::platform::calendar::Day;
use crate::platform::capture::{Capture, Method, Pane, Wish, affinity, cut, visible};
use crate::platform::edge::{self, Strip};
use crate::platform::presence::{Presence, Seen, judge, reported_fullscreen, visible_windows};
use windows::Win32::UI::WindowsAndMessaging::WDA_MONITOR;

/// How long the pointer has to rest at an edge. The top is the place of tabs and title bars, so it
/// asks for more patience than the bottom.
const DWELL_BOTTOM: u64 = 110;
const DWELL_TOP: u64 = 320;
/// A dock that slid in stays this long after the pointer has left it.
pub(super) const LINGER: u64 = 450;

/// Windows captured one by one at the same time. What lies deeper hardly shows through glass.
const MOST_PANES: usize = 5;

/// The windows that show behind the glass, front to back, in pixels of the monitor `m`.
fn panes(windows: &[Seen], m: &RECT, regions: &[RECT], method: Method) -> Vec<Pane> {
    let mut covers: Vec<RECT> = Vec::new();
    let mut out = Vec::new();
    for w in windows {
        let f = RECT {
            left: w.frame.left - m.left,
            top: w.frame.top - m.top,
            right: w.frame.right - m.left,
            bottom: w.frame.bottom - m.top,
        };
        let shows = regions.iter().filter_map(|r| cut(r, &f)).any(|r| !visible(&r, &covers).is_empty());
        if shows && out.len() < MOST_PANES {
            let a = affinity(w.hwnd);
            // "Excluded" windows are black to nobody: the duplicated desktop shows what is behind them.
            let protected = a == WDA_MONITOR.0 || a != 0 && method == Method::Windows;
            out.push(Pane { hwnd: w.hwnd, frame: f, affinity: a, protected });
        }
        if w.opaque {
            covers.push(f);
        }
    }
    out
}

/// The two edge strips of one monitor and what they are waiting for.
#[derive(Default)]
pub struct Edges {
    top: Option<Strip>,
    bottom: Option<Strip>,
    /// Where the pointer arrived at the edge.
    from: i32,
    /// The gesture has been used, the pointer has to leave the edge before it counts again.
    spent: [bool; 2],
}

impl Edges {
    pub fn new(bounds: RECT) -> Self {
        let make = |top| Strip::new(bounds, top).map_err(|e| log::warn(format!("screen edge: {}", e.message()))).ok();
        Self { top: make(true), bottom: make(false), ..Default::default() }
    }

    fn strip(&mut self, top: bool) -> Option<&mut Strip> {
        if top { self.top.as_mut() } else { self.bottom.as_mut() }
    }

    fn owns(&self, h: HWND) -> Option<bool> {
        if self.top.as_ref().is_some_and(|s| s.hwnd == h) {
            return Some(true);
        }
        self.bottom.as_ref().is_some_and(|s| s.hwnd == h).then_some(false)
    }

    pub fn windows(&self) -> impl Iterator<Item = isize> {
        self.top.iter().chain(&self.bottom).map(|s| s.hwnd.0 as isize)
    }
}

impl App {
    /// Reads the windows of all monitors and brings every surface in line with them.
    pub(super) fn check_overlap(&mut self) {
        let mut own: Vec<isize> =
            self.surfaces.iter().flat_map(|s| [s.pair.input.0 as isize, s.pair.visual.0 as isize]).collect();
        own.extend(self.screens.iter().filter_map(|s| s.window()).map(|h| h.0 as isize));
        own.extend(self.screens.iter().flat_map(|s| s.edges.windows()));
        own.push(self.control.0 as isize);
        let windows = visible_windows(&own);
        let front = tasks::foreground();
        let fills = |f: &RECT, m: &RECT| {
            f.left <= m.left + 2 && f.top <= m.top + 2 && f.right >= m.right - 2 && f.bottom >= m.bottom - 2
        };
        let candidate = windows
            .iter()
            .any(|w| w.hwnd == front.0 as isize && self.screens.iter().any(|s| fills(&w.frame, &s.mon.bounds)));
        let reported = (candidate && reported_fullscreen(front)).then_some(front.0 as isize);

        for i in 0..self.screens.len() {
            let rest = self.dock_at_rest(i);
            let now = judge(&windows, &self.screens[i].mon.bounds, rest.as_ref(), front.0 as isize, reported);
            self.set_presence(i, now);
        }
        self.follow_game();

        for s in &mut self.surfaces {
            let on = !s.hidden && s.region().is_some_and(|r| windows.iter().any(|w| intersects(&w.frame, &r)));
            if s.overlapped != on {
                s.overlapped = on;
                s.dirty = true;
                s.backdrop_dirty = true;
            }
        }

        let glass = self.cfg.performance.glass;
        let allowed = glass != GlassSource::Wallpaper && !self.safe && self.pace == Pace::Lively;
        let mut any = false;
        for i in 0..self.screens.len() {
            let screen = &mut self.screens[i];
            let was = screen.covered;
            screen.covered = windows.iter().any(|w| {
                let (f, m) = (&w.frame, &screen.mon.work);
                f.left <= m.left + 8 && f.top <= m.top + 8 && f.right >= m.right - 8 && f.bottom >= m.bottom - 8
            });
            if was && !screen.covered {
                screen.resume();
                for s in self.surfaces.iter_mut().filter(|s| s.screen == i && s.kind() == Kind::Board) {
                    s.dirty = true;
                }
            }
            let behind = self.surfaces.iter().any(|s| s.screen == i && s.overlapped && !s.hidden);
            let shown = self.surfaces.iter().any(|s| s.screen == i && !s.hidden);
            // While a window is dragged the capture starts early, so the glass is live on arrival.
            let want = allowed && !screen.capture_failed && (behind || self.dragging && shown);
            let method = if glass == GlassSource::Recordable || screen.no_duplication {
                Method::Windows
            } else {
                Method::Desktop
            };
            // The settings ask for the other way now. The next round starts it.
            if screen.capture.as_ref().is_some_and(|c| c.method != method) {
                self.timers.set(Due::CaptureIdle(i), 0);
            } else if want && screen.capture.is_none() {
                let p = &self.cfg.performance;
                let wish = Wish {
                    monitor: screen.mon.handle,
                    size: screen.mon.size(),
                    method,
                    fps: p.live_fps,
                    detail: p.live_detail.of(screen.mon.scale),
                };
                match Capture::start(&self.kit.gpu, wish) {
                    Ok(c) => {
                        log::debug(format!("live glass on {} by {method:?}", screen.mon.name));
                        screen.capture = Some(c);
                        for s in self.surfaces.iter().filter(|s| s.screen == i && method == Method::Desktop) {
                            s.pair.set_excluded(true);
                        }
                    }
                    Err(e) => {
                        log::warn(e);
                        screen.capture_failed = true;
                    }
                }
            }
            if want && screen.capture.as_ref().is_none_or(|c| c.method == method) {
                self.timers.cancel(Due::CaptureIdle(i));
            } else if screen.capture.is_some() {
                // A full-screen program gets its graphics card back at once.
                let now = !allowed || screen.presence == Presence::Fullscreen;
                self.timers.ensure(Due::CaptureIdle(i), if now { 0 } else { 1500 });
            }
            if let Some(c) = &screen.capture {
                any = true;
                let m = screen.mon.bounds;
                let regions: Vec<RECT> = self
                    .surfaces
                    .iter()
                    .filter(|s| s.screen == i && !s.hidden && (s.overlapped || self.dragging))
                    .map(|s| {
                        let b = s.bounds();
                        let pad = (44.0 * s.scale) as i32;
                        RECT {
                            left: (b.left - pad - m.left).max(0),
                            top: (b.top - pad - m.top).max(0),
                            right: (b.right + pad - m.left).min(m.right - m.left),
                            bottom: (b.bottom + pad - m.top).min(m.bottom - m.top),
                        }
                    })
                    .filter(|r| r.right > r.left && r.bottom > r.top)
                    .collect();
                let panes = panes(&windows, &m, &regions, c.method);
                let holes = panes.iter().any(|p| p.protected);
                if std::mem::replace(&mut screen.holes, holes) != holes {
                    for s in self.surfaces.iter_mut().filter(|s| s.screen == i && s.overlapped) {
                        s.backdrop_dirty = true;
                    }
                }
                c.set_panes(panes);
                c.set_regions(regions);
                let fps = self.cfg.performance.live_fps;
                c.set_rate(if self.dragging { fps.max(60) } else { fps });
            }
        }
        if self.sys.live_glass != any {
            self.sys.live_glass = any;
            if let Some(s) = self.find(Kind::Settings) {
                s.dirty = true;
            }
        }
    }

    /// Place of the resting dock in screen pixels, whether it stands there at the moment or not.
    fn dock_at_rest(&self, i: usize) -> Option<RECT> {
        if i > 0 && !self.cfg.dock.all_displays {
            return None;
        }
        let m = &self.screens[i].mon;
        let (w, h) = (m.size().0 as f32 / m.scale, m.size().1 as f32 / m.scale);
        let r = dock::at_rest(&Context { cfg: &self.cfg, sys: &self.sys }, w, h);
        let px = |v: f32| (v * m.scale).round() as i32;
        Some(RECT {
            left: m.bounds.left + px(r.x),
            top: m.bounds.top + px(r.y),
            right: m.bounds.left + px(r.right()),
            bottom: m.bounds.top + px(r.bottom()),
        })
    }

    fn set_presence(&mut self, i: usize, now: Presence) {
        let screen = &mut self.screens[i];
        let before = screen.presence;
        if now == before {
            screen.leaving = None;
            return;
        }
        if before == Presence::Fullscreen {
            // Games recreate their window and players blink while they switch. Only a lasting change
            // brings anything back on screen.
            let since = *screen.leaving.get_or_insert_with(Instant::now);
            if since.elapsed() < CONFIRM {
                self.timers.ensure(Due::Overlap, 280);
                return;
            }
        }
        screen.leaving = None;
        screen.presence = now;
        screen.resume();
        log::debug(format!("{}: {before:?} to {now:?}", screen.mon.name));
    }

    /// Takes away or returns what stands on a monitor by itself.
    pub(super) fn sync_veil(&mut self, i: usize) {
        let veil = self.veiled(i);
        if std::mem::replace(&mut self.screens[i].veiled, veil) != veil {
            if veil {
                self.screens[i].summoned = false;
            }
            let motion = self.cfg.motion;
            for s in self.surfaces.iter_mut().filter(|s| s.screen == i) {
                match s.kind() {
                    // Surfaces that nobody asked for vanish at once, without an animation over the film.
                    Kind::MenuBar | Kind::Toast | Kind::Board => s.set_hidden(veil),
                    Kind::PullDown | Kind::Device if veil => s.close(motion),
                    _ => {}
                }
            }
        }
        self.sync_dock(i);
    }

    /// A full-screen program has the focus, so nothing may appear by itself.
    pub(super) fn absorbed(&self) -> bool {
        let front = tasks::foreground();
        let mut r = RECT::default();
        let placed = unsafe { GetWindowRect(front, &mut r) }.is_ok();
        self.screens.iter().any(|s| s.presence == Presence::Fullscreen && placed && intersects(&r, &s.mon.bounds))
    }

    /// Monitor for messages that come on their own: the first one without a full-screen program.
    pub(super) fn quiet_screen(&self) -> Option<usize> {
        if self.absorbed() {
            return None;
        }
        (0..self.screens.len()).find(|i| !self.veiled(*i))
    }

    // -------------------------------------------------------------------------------------- dock

    fn dock_wanted(&self, i: usize) -> bool {
        let s = &self.screens[i];
        if self.sys.taskbar_shown {
            return false;
        }
        let called = s.summoned
            || self
                .surfaces
                .iter()
                .any(|f| f.screen == i && matches!(&f.comp, Component::Dock(d) if d.revealed || d.pinned_open));
        match (s.presence, self.cfg.dock.visibility) {
            _ if self.veiled(i) => s.summoned,
            (_, Visibility::Always) | (Presence::Free, Visibility::Smart) => true,
            _ => called,
        }
    }

    /// Brings the dock of a monitor, and the edge strips, in line with the situation.
    pub(super) fn sync_dock(&mut self, i: usize) {
        let want = self.dock_wanted(i);
        let veil = self.veiled(i);
        let off = self.cfg.motion == Motion::Off;
        for s in self.surfaces.iter_mut().filter(|s| s.screen == i) {
            let Component::Dock(d) = &mut s.comp else { continue };
            if !want && veil {
                d.away = true;
                d.gone = true;
                s.set_hidden(true);
            } else if d.away == want {
                d.away = !want;
                if want {
                    d.gone = false;
                    s.set_hidden(false);
                } else if off {
                    d.gone = true;
                    s.set_hidden(true);
                }
                s.dirty = true;
                self.overlap_dirty = true;
            }
        }
        self.sync_edges(i);
    }

    pub(super) fn sync_docks(&mut self) {
        for i in 0..self.screens.len() {
            self.sync_dock(i);
        }
    }

    /// Docks that have finished sliding out leave the screen for good: no window stays behind that the
    /// compositor would have to consider.
    pub(super) fn retire_docks(&mut self) {
        for s in self.surfaces.iter_mut().filter(|s| !s.hidden) {
            if matches!(&s.comp, Component::Dock(d) if d.away && d.gone) {
                s.set_hidden(true);
                self.overlap_dirty = true;
            }
        }
    }

    /// The shortcut brings the dock anywhere, also over a full-screen program.
    pub(super) fn summon_dock(&mut self) {
        let i = self.active_screen();
        let standing = self.surfaces.iter().any(|s| s.screen == i && matches!(&s.comp, Component::Dock(d) if !d.away));
        let on = !self.screens[i].summoned && !standing;
        self.screens[i].summoned = on;
        if on {
            self.timers.set(Due::DockHide(i), 5000);
        } else {
            for s in self.surfaces.iter_mut().filter(|s| s.screen == i) {
                if let Component::Dock(d) = &mut s.comp {
                    d.revealed = false;
                }
            }
        }
        self.sync_dock(i);
    }

    /// Time is up for a dock that was only visiting.
    pub(super) fn dock_hide(&mut self, i: usize) {
        if i >= self.screens.len() {
            return;
        }
        let busy = self
            .surfaces
            .iter()
            .any(|s| s.screen == i && matches!(&s.comp, Component::Dock(d) if s.ui.input.inside || d.pinned_open));
        if busy {
            self.timers.set(Due::DockHide(i), 900);
            return;
        }
        self.screens[i].summoned = false;
        for s in self.surfaces.iter_mut().filter(|s| s.screen == i) {
            if let Component::Dock(d) = &mut s.comp {
                d.revealed = false;
            }
        }
        self.sync_dock(i);
    }

    // ------------------------------------------------------------------------------- pull-down bar

    /// Brings the system bar down, open at once when the keyboard asked for it.
    pub(super) fn pull_down(&mut self, screen: usize, open: bool) {
        if let Some(s) = self.find(Kind::PullDown) {
            let stays = matches!(&s.comp, Component::PullDown(st) if !st.expanded);
            if open && stays {
                if let Component::PullDown(st) = &mut s.comp {
                    st.expanded = true;
                }
                s.dirty = true;
                let h = s.pair.input;
                self.take_focus(h);
            } else if open {
                self.close(Kind::PullDown);
            }
            return;
        }
        if open {
            self.close_others(Kind::PullDown);
        }
        self.open(screen, Component::PullDown(pull_down::State::new(open)), None, open);
        self.query_system();
        self.query_notices();
        self.query_month(Day::today());
        self.sync_edges(screen);
        if !open {
            self.timers.set(Due::PullDownHide, 1500);
        }
    }

    /// The pointer has been away for a moment.
    pub(super) fn pull_down_hide(&mut self) {
        let p = self.pointer();
        let menu = self.find(Kind::Menu).is_some();
        let front = tasks::foreground();
        let Some(s) = self.find(Kind::PullDown) else { return };
        let over = s.region().is_some_and(|r| p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom);
        let open = matches!(&s.comp, Component::PullDown(st) if st.expanded);
        if open && s.pair.input == front {
            // Closes when it loses the keyboard.
            return;
        }
        if over || menu {
            self.timers.set(Due::PullDownHide, 600);
        } else {
            self.close(Kind::PullDown);
        }
    }

    // ------------------------------------------------------------------------------------- edges

    fn edge_wanted(&self, i: usize, top: bool) -> bool {
        if self.veiled(i) || self.pace == Pace::Asleep || self.cfg.attention.focus == Focus::Gaming {
            return false;
        }
        let has = |k: Kind| self.surfaces.iter().any(|s| s.screen == i && s.kind() == k && !s.closing);
        if top {
            self.cfg.pull_down && !has(Kind::PullDown) && !has(Kind::MenuBar)
        } else {
            has(Kind::Dock) && !self.sys.taskbar_shown && !self.dock_wanted(i)
        }
    }

    pub(super) fn sync_edges(&mut self, i: usize) {
        for top in [true, false] {
            let want = self.edge_wanted(i, top);
            let spent = self.screens[i].edges.spent[top as usize];
            if want && spent {
                // The pointer still rests where it made the gesture.
                self.timers.ensure(Due::Edge(i, top), 300);
            } else if let Some(s) = self.screens[i].edges.strip(top) {
                s.show(want);
            }
        }
    }

    /// Pointer position. Automated runs send messages instead of moving the real pointer.
    pub(super) fn pointer(&self) -> POINT {
        if window::unseen() { self.test_pointer } else { cursor() }
    }

    fn at_edge(&self, i: usize, top: bool) -> bool {
        let (p, m) = (self.pointer(), &self.screens[i].mon.bounds);
        let across = p.x >= m.left && p.x < m.right;
        across && if top { p.y <= m.top + 1 && p.y >= m.top } else { p.y >= m.bottom - 2 && p.y < m.bottom }
    }

    /// The pointer touched a strip. Returns false when the window is not one.
    pub(super) fn edge_touched(&mut self, h: HWND) -> bool {
        let Some((i, top)) = self.screens.iter().enumerate().find_map(|(i, s)| s.edges.owns(h).map(|t| (i, t))) else {
            return false;
        };
        let x = self.pointer().x;
        let edges = &mut self.screens[i].edges;
        edges.from = x;
        // Gone before the next click, which therefore lands where the user sees it.
        if let Some(s) = edges.strip(top) {
            s.show(false);
        }
        self.timers.set(Due::Edge(i, top), if top { DWELL_TOP } else { DWELL_BOTTOM });
        true
    }

    /// The pointer had time to show what it wants at the edge.
    pub(super) fn edge_due(&mut self, i: usize, top: bool) {
        if i >= self.screens.len() {
            return;
        }
        if !self.at_edge(i, top) {
            self.screens[i].edges.spent[top as usize] = false;
            self.sync_edges(i);
            return;
        }
        if self.screens[i].edges.spent[top as usize] {
            self.timers.set(Due::Edge(i, top), 300);
            return;
        }
        let x = self.pointer().x;
        let wandered = (x - self.screens[i].edges.from).abs() as f32 > 90.0 * self.screens[i].mon.scale;
        if !self.edge_wanted(i, top) || edge::button_held() || wandered {
            // Travelling along the tabs of a browser, or dragging a window to the edge.
            self.screens[i].edges.from = x;
            self.timers.set(Due::Edge(i, top), if top { DWELL_TOP } else { DWELL_BOTTOM });
            return;
        }
        self.screens[i].edges.spent[top as usize] = true;
        if top {
            self.pull_down(i, false);
        } else {
            for s in self.surfaces.iter_mut().filter(|s| s.screen == i) {
                if let Component::Dock(d) = &mut s.comp {
                    d.revealed = true;
                }
            }
            self.timers.set(Due::DockHide(i), 1400);
            self.sync_dock(i);
        }
    }
}
