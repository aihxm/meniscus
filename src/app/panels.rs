//! Opening, placing and closing surfaces.

use super::*;
use crate::platform::identity;
use crate::platform::window::activate_window;
use crate::shell_mode;

impl App {
    /// Creates screens, menu bars and docks. Open panels are closed.
    pub(super) fn build(&mut self) {
        self.appbars.clear();
        self.surfaces.clear();
        self.screens.clear();
        self.period = refresh_period();
        for m in window::monitors() {
            log::info(format!("display {} {:?} scale {}", m.name, m.size(), m.scale));
            self.screens.push(Screen::new(&self.kit.gpu, m, &self.cfg.wallpaper));
        }
        if self.cfg.wallpaper.scene == Scene::Mine {
            self.request_picture();
        }
        self.build_bars();
    }

    pub(super) fn build_bars(&mut self) {
        self.appbars.clear();
        self.surfaces.retain(|s| !matches!(s.kind(), Kind::MenuBar | Kind::Dock));
        for i in 0..self.screens.len() {
            if self.cfg.menu_bar {
                self.open(i, Component::MenuBar(Default::default()), None, false);
            }
            if i == 0 || self.cfg.dock.all_displays {
                self.open(i, Component::Dock(Default::default()), None, false);
            }
        }
        self.reserve_space();
        self.sync_docks();
        self.build_board();
        self.overlap_dirty = true;
    }

    /// Widgets on the desktop of the first display.
    pub(super) fn build_board(&mut self) {
        self.surfaces.retain(|s| s.kind() != Kind::Board);
        self.timers.cancel(Due::Weather);
        if self.cfg.widgets.on_desktop && !self.cfg.widgets.order.is_empty() && !self.screens.is_empty() {
            self.sys.load = self.sys.load.next();
            self.open(0, Component::Board, None, false);
            self.query_month(Day::today());
            self.refresh_weather();
        }
    }

    /// Screen space that maximised windows must leave free, through the application-bar protocol.
    pub(super) fn reserve_space(&mut self) {
        if window::bystander() {
            return;
        }
        if self.sys.standalone {
            for s in &self.screens {
                let (m, mut r) = (&s.mon, s.mon.bounds);
                if self.cfg.menu_bar {
                    r.top += (menu_bar::HEIGHT * m.scale).round() as i32;
                }
                if self.cfg.dock.visibility == Visibility::Always {
                    r.bottom -= ((dock::bar_height(&self.cfg) + dock::GAP * 2.0) * m.scale).round() as i32;
                }
                shell::set_work_area(r);
            }
            return;
        }
        for i in 0..self.screens.len() {
            let m = self.screens[i].mon.clone();
            let mut want = Vec::new();
            if self.cfg.menu_bar {
                want.push((false, Kind::MenuBar, (menu_bar::HEIGHT * m.scale).round() as i32));
            }
            if self.cfg.dock.visibility == Visibility::Always {
                want.push((
                    true,
                    Kind::Dock,
                    ((dock::bar_height(&self.cfg) + dock::GAP * 2.0) * m.scale).round() as i32,
                ));
            }
            for bottom in [false, true] {
                if !want.iter().any(|w| w.0 == bottom) {
                    self.appbars.retain(|b| !(b.0 == i && b.1 == bottom));
                }
            }
            for (bottom, kind, thickness) in want {
                let Some(hwnd) = self.surfaces.iter().find(|s| s.screen == i && s.kind() == kind).map(|s| s.pair.input)
                else {
                    continue;
                };
                if !self.appbars.iter().any(|b| b.0 == i && b.1 == bottom) {
                    self.appbars.push((i, bottom, shell::AppBar::register(hwnd)));
                }
                if let Some(b) = self.appbars.iter().find(|b| b.0 == i && b.1 == bottom) {
                    b.2.reserve(if bottom { ABE_BOTTOM } else { ABE_TOP }, m.bounds, thickness);
                }
            }
        }
    }

    pub(super) fn find(&mut self, kind: Kind) -> Option<&mut Surface> {
        self.surfaces.iter_mut().find(|s| s.kind() == kind && !s.closing)
    }

    /// Index of the screen the user is working on.
    pub(super) fn active_screen(&self) -> usize {
        let p = cursor();
        let inside = |r: &RECT| p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom;
        self.screens.iter().position(|s| inside(&s.mon.bounds)).unwrap_or(0)
    }

    fn layout(&mut self, screen: usize, comp: &Component, near: Option<(Rect, bool)>) -> Place {
        let mon = &self.screens[screen].mon;
        let cx = Context { cfg: &self.cfg, sys: &self.sys };
        comp.place(&mut self.kit.text, &cx, mon.size(), mon.scale, near)
    }

    /// Opens a component. The first frame is ready before the window appears.
    pub(super) fn open(&mut self, screen: usize, comp: Component, near: Option<(Rect, bool)>, activate: bool) {
        let kind = comp.kind();
        let t = Instant::now();
        let place = self.layout(screen, &comp, near);
        let mut s = match Surface::new(&self.kit, screen, &self.screens[screen], comp, place, self.cfg.motion) {
            Ok(s) => s,
            Err(e) => {
                log::error(format!("{kind:?} could not open: {e}"));
                return;
            }
        };
        if self.screens[screen].capture.as_ref().is_some_and(|c| c.method == Method::Desktop) {
            s.pair.set_excluded(true);
        }
        let p = cursor();
        s.ui.input.pos = s.local(p.x, p.y);
        let mut out = Vec::new();
        s.frame(&mut self.kit, &self.cfg, &self.sys, &self.screens[screen], self.period, &mut out);
        if activate && role(kind) != Role::Bar {
            let front = tasks::foreground();
            if !self.owns(front) {
                self.previous = front;
            }
        }
        let by_itself = matches!(role(kind), Role::Bar | Role::Desktop);
        s.hidden = self.veiled(screen) && by_itself;
        if !s.hidden {
            s.pair.show(activate);
        }
        self.surfaces.push(s);
        self.request_icons();
        self.overlap_dirty = true;
        if !by_itself {
            log::debug(format!("{kind:?} open in {:.1} ms", t.elapsed().as_secs_f32() * 1000.0));
        }
    }

    pub(super) fn owns(&self, h: HWND) -> bool {
        h == self.control || self.surfaces.iter().any(|s| s.pair.input == h || s.pair.visual == h)
    }

    /// Closes panels. `refocus` gives the keyboard back to the window that had it.
    pub(super) fn close_panels(&mut self, refocus: bool) {
        let front = tasks::foreground();
        let mut had_focus = false;
        for s in self.surfaces.iter_mut().filter(|s| role(s.kind()) == Role::Panel && !s.closing) {
            had_focus |= s.pair.input == front;
            s.close(self.cfg.motion);
        }
        self.menus_closed();
        if had_focus && refocus {
            self.refocus();
        }
    }

    /// Gives the keyboard to one of our panels and remembers who had it.
    pub(super) fn take_focus(&mut self, h: HWND) {
        let front = tasks::foreground();
        if !self.owns(front) {
            self.previous = front;
        }
        window::activate_window(h);
    }

    fn refocus(&mut self) {
        let h = std::mem::take(&mut self.previous);
        if !h.is_invalid() {
            unsafe {
                let _ = SetForegroundWindow(h);
            }
        }
    }

    pub(super) fn close(&mut self, kind: Kind) {
        let front = tasks::foreground();
        let mut had_focus = false;
        for s in self.surfaces.iter_mut().filter(|s| s.kind() == kind && !s.closing) {
            had_focus |= s.pair.input == front;
            s.close(self.cfg.motion);
        }
        if kind == Kind::Menu {
            self.menus_closed();
            // The bar the menu belonged to is next.
            self.timers.set(Due::PullDownHide, 500);
            if had_focus && let Some(h) = self.find(Kind::PullDown).map(|s| s.pair.input) {
                window::activate_window(h);
                return;
            }
        }
        if had_focus {
            self.refocus();
        }
    }

    pub(super) fn menus_closed(&mut self) {
        for s in &mut self.surfaces {
            match &mut s.comp {
                Component::MenuBar(st) if st.open.is_some() => {
                    st.open = None;
                    s.dirty = true;
                }
                Component::Dock(st) if st.pinned_open => {
                    st.pinned_open = false;
                    s.dirty = true;
                }
                _ => {}
            }
        }
    }

    /// Gives a surface the size its content asks for by now.
    pub(super) fn resize(&mut self, kind: Kind) {
        let Some(i) = self.surfaces.iter().position(|s| s.kind() == kind && !s.closing) else { return };
        let screen = self.surfaces[i].screen;
        let mon = self.screens[screen].mon.clone();
        let cx = Context { cfg: &self.cfg, sys: &self.sys };
        let place = self.surfaces[i].comp.place(&mut self.kit.text, &cx, mon.size(), mon.scale, None);
        let want = ((place.rect.w * mon.scale).ceil() as u32, (place.rect.h * mon.scale).ceil() as u32);
        if self.surfaces[i].size() != want {
            self.surfaces[i].place(&self.kit, &self.screens[screen], place);
            self.overlap_dirty = true;
        }
        self.surfaces[i].dirty = true;
    }

    /// Where the dock stands after its content or size changed.
    pub(super) fn place_docks(&mut self) {
        for i in 0..self.surfaces.len() {
            if self.surfaces[i].kind() != Kind::Dock {
                continue;
            }
            let screen = self.surfaces[i].screen;
            let place = self.layout(screen, &Component::Dock(Default::default()), None);
            let scale = self.surfaces[i].scale;
            let want = ((place.rect.w * scale).ceil() as u32, (place.rect.h * scale).ceil() as u32);
            if self.surfaces[i].size() != want {
                self.surfaces[i].place(&self.kit, &self.screens[screen], place);
                self.overlap_dirty = true;
            }
            self.surfaces[i].dirty = true;
        }
    }

    pub(super) fn stop_capture(&mut self, i: usize) {
        let Some(screen) = self.screens.get_mut(i) else { return };
        if screen.capture.take().is_some() {
            log::debug(format!("live glass off on {}", screen.mon.name));
            for s in self.surfaces.iter_mut().filter(|s| s.screen == i) {
                s.pair.set_excluded(false);
                s.dirty = true;
                s.backdrop_dirty = true;
            }
            self.overlap_dirty = true;
        }
    }

    /// Rectangle of a surface in logical pixels of its screen.
    pub(super) fn on_screen(&self, i: usize, r: Rect) -> Rect {
        let s = &self.surfaces[i];
        let b = self.screens[s.screen].mon.bounds;
        let (x, y) = ((s.origin.0 - b.left) as f32 / s.scale, (s.origin.1 - b.top) as f32 / s.scale);
        Rect::new(r.x + x, r.y + y, r.w, r.h)
    }

    pub(super) fn toggle(&mut self, kind: Kind) {
        if kind != Kind::PullDown && self.find(kind).is_some() {
            self.close(kind);
            return;
        }
        match kind {
            Kind::Launcher => {
                self.close_others(Kind::Launcher);
                if self.apps_at.is_some_and(|t| t.elapsed() > Duration::from_secs(600)) {
                    self.apps_at = Some(Instant::now());
                    self.worker.scan(|| worker::post(Message::Apps(apps::list())));
                }
                let screen = self.active_screen();
                self.open(screen, Component::Launcher(Default::default()), None, true);
                if self.cfg.launcher.recent_documents {
                    self.worker.shell(|| worker::post(Message::Recent(files::recent(5))));
                }
            }
            Kind::PullDown => {
                let screen = self.active_screen();
                self.pull_down(screen, true);
            }
            Kind::Centre => {
                self.close_others(Kind::Centre);
                self.sys.load = self.sys.load.next();
                self.load_at = Instant::now();
                let screen = self.active_screen();
                self.open(screen, Component::Centre(Default::default()), None, true);
                self.query_system();
                self.query_notices();
                self.query_month(Day::today());
                self.refresh_weather();
            }
            Kind::Groups => {
                self.close_others(Kind::Groups);
                self.sys.tasks.refresh();
                self.picture_windows();
                self.query_desks();
                let screen = self.active_screen();
                self.open(screen, Component::Groups(Default::default()), None, true);
            }
            Kind::ControlCentre => {
                self.close_others(Kind::ControlCentre);
                let screen = self.active_screen();
                self.open(screen, Component::ControlCentre(Default::default()), None, true);
                self.query_system();
            }
            Kind::Settings => self.show_settings(0),
            _ => {}
        }
    }

    /// Panels replace each other. The window before the first one keeps its claim on the focus.
    pub(super) fn close_others(&mut self, kind: Kind) {
        for s in self.surfaces.iter_mut().filter(|s| role(s.kind()) == Role::Panel && s.kind() != kind && !s.closing) {
            s.close(self.cfg.motion);
        }
        self.menus_closed();
    }

    pub fn show_settings(&mut self, page: usize) {
        self.sys.memory = system::memory();
        self.sys.shell = shell_mode::status();
        self.sys.identity = identity::current().is_some();
        self.sys.developer = identity::developer_mode();
        self.query_quiet();
        self.timers.set(Due::Memory, 2000);
        self.close_others(Kind::Settings);
        if let Some(s) = self.find(Kind::Settings) {
            if let Component::Settings(st) = &mut s.comp {
                st.page = page;
            }
            s.dirty = true;
            let h = s.pair.input;
            activate_window(h);
            return;
        }
        let screen = self.active_screen();
        self.open(screen, Component::Settings(settings::State::at(page)), None, true);
    }

    pub(super) fn show_menu(&mut self, from: HWND, r: Rect, above: bool, items: Vec<MenuItem>) {
        // Moving along the menu bar swaps menus without animating the old one out.
        self.surfaces.retain(|s| s.kind() != Kind::Menu);
        let Some(i) = self.index(from) else { return };
        let near = self.on_screen(i, r);
        let screen = self.surfaces[i].screen;
        if self.surfaces[i].kind() != Kind::PullDown {
            self.close_others(Kind::Menu);
        }
        // `close_others` has cleared the marks of open menus, the one that opens now is set again.
        match &mut self.surfaces[i].comp {
            Component::MenuBar(st) => st.open = st.last,
            Component::Dock(st) => st.pinned_open = true,
            _ => {}
        }
        self.open(screen, Component::Menu(menu::State::new(items)), Some((near, above)), true);
    }
}
