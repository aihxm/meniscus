//! Turns input, window events and deadlines into state.

use super::*;

impl App {
    pub(super) fn index(&self, h: HWND) -> Option<usize> {
        self.surfaces.iter().position(|s| s.pair.input == h)
    }

    /// One layout pass with changed input, and whatever the component wants to happen because of it.
    fn feed(&mut self, h: HWND, f: impl FnOnce(&mut crate::ui::Input)) {
        let Some(i) = self.index(h) else { return };
        let s = &mut self.surfaces[i];
        if s.closing {
            return;
        }
        f(&mut s.ui.input);
        let mut out = Vec::new();
        s.pass(&mut self.kit, &self.cfg, &self.sys, 0.0, &mut out);
        let recording = match &s.comp {
            Component::Settings(st) => Some(st.is_recording()),
            _ => None,
        };
        if let Some(r) = recording.filter(|r| *r != self.recording) {
            self.recording = r;
            self.register_shortcuts();
        }
        self.perform(out, h);
    }

    fn point(&mut self, h: HWND, x: i32, y: i32) {
        if let Some(i) = self.index(h) {
            let s = &mut self.surfaces[i];
            s.ui.input.pos = s.local(x, y);
            s.ui.input.inside = true;
            s.dirty = true;
            if let Component::Dock(st) = &mut s.comp {
                // Whatever brought the dock here, it stays while the pointer is on it.
                st.revealed = true;
                self.timers.cancel(Due::DockHide(self.surfaces[i].screen));
            }
        }
    }

    fn leave(&mut self, h: HWND, dragging: bool) {
        if let Some(i) = self.index(h) {
            let s = &mut self.surfaces[i];
            s.ui.input.inside = dragging;
            s.dirty = true;
            let screen = s.screen;
            match s.kind() {
                Kind::Dock => self.timers.set(Due::DockHide(screen), presence::LINGER),
                Kind::PullDown => self.timers.set(Due::PullDownHide, 550),
                _ => {}
            }
        }
    }

    pub(super) fn event(&mut self, h: HWND, e: Event) {
        match e {
            Event::Move(x, y) => {
                self.test_pointer = POINT { x, y };
                if !self.edge_touched(h) {
                    self.point(h, x, y);
                }
            }
            // While the button is down a drag goes on outside of the window. Its end is in `Up`.
            Event::Leave => self.leave(h, key_down(VK_LBUTTON)),
            Event::Down(b, x, y) => {
                // A click outside of an open menu only closes it.
                let menu = self.find(Kind::Menu).map(|s| s.pair.input);
                if menu.is_some_and(|m| m != h) {
                    self.close(Kind::Menu);
                    return;
                }
                self.point(h, x, y);
                // Hover is known from the pass before, so the pointer has to arrive first.
                self.feed(h, |_| {});
                self.feed(h, |i| i.pressed = Some(b));
            }
            Event::Up(b, x, y) => {
                self.point(h, x, y);
                self.feed(h, |_| {});
                self.feed(h, |i| i.released = Some(b));
                // Released outside of the window: the notice about leaving came during the drag.
                if unsafe { WindowFromPoint(cursor()) } != h {
                    self.leave(h, false);
                }
            }
            Event::Wheel(d) => self.feed(h, |i| i.wheel += d),
            Event::Key(k) => self.feed(h, |i| i.keys.push(k)),
            Event::Char(c) => self.feed(h, |i| i.text.push(c)),
            Event::Focus(on) => {
                let menu = self.find(Kind::Menu).is_some();
                if let Some(i) = self.index(h)
                    && !on
                    // The system bar stays while its own menu is open.
                    && !(menu && self.surfaces[i].kind() == Kind::PullDown)
                    && role(self.surfaces[i].kind()) == Role::Panel
                    && !self.surfaces[i].closing
                {
                    let kind = self.surfaces[i].kind();
                    self.surfaces[i].close(self.cfg.motion);
                    if kind == Kind::Menu {
                        self.menus_closed();
                        self.timers.set(Due::PullDownHide, 500);
                    }
                }
            }
            Event::Close => match self.index(h).map(|i| self.surfaces[i].kind()) {
                Some(k) => self.close(k),
                None => self.quit = true,
            },
            Event::Moved => {}
            Event::Hotkey(n) => match n {
                1 => self.toggle(Kind::Launcher),
                2 => self.toggle(Kind::ControlCentre),
                3 => self.toggle(Kind::Settings),
                5 => self.toggle(Kind::PullDown),
                6 => self.summon_dock(),
                7 => self.toggle(Kind::Centre),
                8 => self.toggle(Kind::Groups),
                9 => self.next_workspace(),
                HOTKEY_GAMING => self.toggle_gaming(),
                _ => self.quit = true,
            },
            Event::Wake => {
                for m in worker::take() {
                    self.message(m);
                }
            }
            Event::Shell(code, hwnd) => self.shell_event(code, hwnd),
            Event::Displays => self.timers.set(Due::Displays, 350),
            Event::Settings(what) => {
                if what == "ImmersiveColorSet" || what.is_empty() {
                    let light = system::windows_is_light();
                    if light != self.sys.windows_light {
                        self.sys.windows_light = light;
                        self.kit.theme = Theme::resolve(&self.cfg, light);
                        self.redraw();
                    }
                }
                if what == "intl" {
                    self.tick_clock();
                }
            }
            Event::Power => {
                self.read_battery();
                self.redraw_bars();
            }
            Event::Screen(on) => {
                self.screen_on = on;
                self.woken();
            }
            Event::Session(on) => {
                self.unlocked = on;
                self.woken();
            }
            // Without Explorer the message comes from our own tray.
            Event::ExplorerRestarted if self.sys.standalone => {}
            Event::ExplorerRestarted => {
                log::info("Explorer has been restarted");
                for s in &mut self.screens {
                    s.renew_layer(&self.kit.gpu, &self.cfg.wallpaper);
                }
                self.appbars.clear();
                self.sentinel = Some(shell::AppBar::register(self.control));
                self.timers.set(Due::Bars, 600);
                self.timers.set(Due::HideTaskbar, 100);
            }
            Event::AppBar(n) => {
                match n {
                    // Another bar moved. Only react when our own space is really gone.
                    1 => self.timers.ensure(Due::Bars, 250),
                    // Windows noticed that a full-screen program opened or closed.
                    2 => {
                        self.overlap_dirty = true;
                        self.timers.set(Due::Settle, 300);
                    }
                    _ => {}
                }
            }
            Event::Command(1) => self.show_settings(0),
            Event::Command(3) => self.dump(),
            Event::Command(4) => panic!("requested with --crash"),
            Event::Command(_) => self.quit = true,
        }
    }

    /// Writes what is on screen to `dump.png`, for tests and for bug reports about live glass.
    fn dump(&mut self) {
        for (i, s) in self.screens.iter().enumerate() {
            let size = s.mon.size();
            let run = || -> Result<(), String> {
                let mut canvas = s.picture(&self.kit.gpu)?;
                for f in self.surfaces.iter().filter(|f| f.screen == i && !f.hidden) {
                    let px = f.picture(&self.kit, &self.cfg, s)?;
                    let at = (f.origin.0 - s.mon.bounds.left, f.origin.1 - s.mon.bounds.top);
                    composite(&mut canvas, size, &px, f.size(), at);
                }
                let name = if i == 0 { "dump.png".to_owned() } else { format!("dump-{}.png", i + 1) };
                crate::utils::image::save_png(&data_dir().join(name), size.0, size.1, &canvas).map_err(|e| e.message())
            };
            if let Err(e) = run() {
                log::warn(format!("dump failed: {e}"));
            }
        }
        let m = system::memory();
        log::info(format!("memory: private {} MB, total {} MB, committed {} MB", m.0 >> 20, m.1 >> 20, m.2 >> 20));
        let w = std::mem::replace(&mut self.work, Work::new());
        let per = |n: u32| n as f32 / w.since.elapsed().as_secs_f32();
        log::info(format!(
            "per second: {:.1} rounds, {:.1} window events, {:.1} overlap checks ({:.2} ms each), {:.1} frames ({:.2} ms each), {:.1} surfaces drawn, {:.1} laid out",
            per(w.rounds),
            per(w.window_events),
            per(w.overlap_checks),
            w.overlap_time.as_secs_f32() * 1000.0 / w.overlap_checks.max(1) as f32,
            per(w.frames),
            w.frame_time.as_secs_f32() * 1000.0 / w.frames.max(1) as f32,
            per(w.drawn),
            per(w.laid_out),
        ));
        for s in &self.screens {
            log::info(format!("{}: {:?} covered {} live {}", s.mon.name, s.presence, s.covered, s.capture.is_some()));
            if let Some(c) = &s.capture {
                let (copies, area, delay) = c.report();
                log::info(format!(
                    "live glass by {:?} at {:.2} texels per pixel: {:.1} copies per second of {:.0} pixels, {delay:.1} ms after the screen, holes {}, masked {}, {} windows one by one",
                    c.method,
                    c.detail,
                    per(copies),
                    area,
                    s.holes,
                    c.masked(),
                    c.sources(),
                ));
            }
        }
        for f in &self.surfaces {
            log::info(format!(
                "{:?} at {:?} size {:?} overlapped {} hidden {}",
                f.kind(),
                f.origin,
                f.size(),
                f.overlapped,
                f.hidden
            ));
        }
    }

    /// The session was locked or unlocked, or the display was switched.
    fn woken(&mut self) {
        self.set_pace();
        self.overlap_dirty = true;
        for i in 0..self.screens.len() {
            self.sync_edges(i);
        }
    }

    fn shell_event(&mut self, code: u32, hwnd: HWND) {
        self.work.window_events += 1;
        if self.pace == Pace::Asleep {
            // Who is in front decides about waking up. The rest is read again afterwards.
            if code == tasks::WIN_EVENT + tasks::EVENT_FOREGROUND {
                self.overlap_dirty = true;
                self.timers.set(Due::Settle, 300);
            }
            return;
        }
        const CREATED: u32 = 1;
        const DESTROYED: u32 = 2;
        const REDRAW: u32 = 6;
        const LANGUAGE: u32 = 8;
        match code {
            CREATED | DESTROYED => self.timers.ensure(Due::Tasks, 40),
            REDRAW => self.timers.ensure(Due::Tasks, 400),
            LANGUAGE => self.timers.set(Due::Language, 30),
            c if c == tasks::WIN_EVENT + tasks::EVENT_FOREGROUND => {
                if tasks::is_app_window(hwnd) {
                    self.sys.tasks.foreground = hwnd.0 as isize;
                } else if matches!(shell::class_name(hwnd).as_str(), "Progman" | "WorkerW") {
                    self.sys.tasks.foreground = 0;
                }
                if self.sys.taskbar_shown && !shell::is_flyout(hwnd) {
                    self.timers.set(Due::HideTaskbar, 150);
                }
                if self.host.is_some() {
                    tray::raise();
                }
                self.hooks.follow(hwnd);
                // Some programs change to full screen a moment after they got the focus, or without
                // moving their window at all. This look back catches both.
                self.timers.set(Due::Settle, 300);
                self.timers.set(Due::Language, 30);
                self.timers.ensure(Due::Tasks, 40);
                self.overlap_dirty = true;
                self.redraw_bars();
            }
            c if c == tasks::WIN_EVENT + tasks::EVENT_WINDOWS => {
                self.timers.ensure(Due::Tasks, 60);
                self.timers.ensure(Due::Overlap, 16);
            }
            c if c == tasks::WIN_EVENT + tasks::EVENT_MOVED => self.timers.ensure(Due::Overlap, 8),
            c if c == tasks::WIN_EVENT + tasks::EVENT_DRAG => {
                self.dragging = true;
                self.overlap_dirty = true;
            }
            c if c == tasks::WIN_EVENT + tasks::EVENT_DRAG_END => {
                self.dragging = false;
                self.overlap_dirty = true;
            }
            c if c == tasks::WIN_EVENT + tasks::EVENT_BANNER => self.timers.set(Due::Notices, 300),
            c if c == tasks::WIN_EVENT + tasks::EVENT_TASKBAR && self.takes_taskbar() && !self.sys.taskbar_shown => {
                self.timers.ensure(Due::HideTaskbar, 30);
            }
            _ => {}
        }
    }

    pub(super) fn due(&mut self, d: Due) {
        match d {
            Due::Clock => {
                self.tick_clock();
                self.overlap_dirty = true;
                self.read_battery();
                self.query_bin();
                if self.kit.gpu.warm.is_some() {
                    self.timers.ensure(Due::Warm, 20);
                }
                self.timers.set(Due::Clock, system::milliseconds_to_next_minute() as u64);
            }
            Due::Stable => lifecycle::mark_stable(),
            Due::Tasks => self.refresh_tasks(),
            Due::Overlap | Due::Settle => self.overlap_dirty = true,
            Due::Language => {
                let l = system::keyboard_language(tasks::foreground());
                if !l.is_empty() && l != self.sys.language {
                    self.sys.language = l;
                    self.redraw_bars();
                }
            }
            Due::CaptureIdle(i) => self.stop_capture(i),
            Due::Displays => self.displays_changed(),
            Due::Bars => {
                let lost = window::monitors().iter().zip(&self.screens).any(|(now, s)| {
                    self.cfg.menu_bar
                        && now.work.top < s.mon.bounds.top + (menu_bar::HEIGHT * s.mon.scale).round() as i32
                });
                if self.appbars.is_empty() || lost {
                    self.reserve_space();
                }
            }
            Due::HideTaskbar => {
                if self.takes_taskbar() {
                    self.sys.taskbar_shown = false;
                    self.hide_taskbar();
                    self.redraw_bars();
                }
            }
            Due::Save => self.save(),
            Due::Chord => {
                let keys = std::mem::take(&mut self.chord);
                window::send_chord(&keys);
            }
            Due::DockHide(screen) => self.dock_hide(screen),
            Due::Edge(screen, top) => self.edge_due(screen, top),
            Due::PullDownHide => self.pull_down_hide(),
            Due::Notices => self.query_notices(),
            Due::Weather => self.refresh_weather(),
            Due::Files => {
                let q = self.file_query.clone();
                self.worker.call(move || {
                    let found = files::search(&q);
                    worker::post(Message::Files(q, found));
                });
            }
            Due::DeviceClose => {
                let busy = self.find(Kind::Device).is_some_and(|s| s.ui.input.inside);
                if busy {
                    self.timers.set(Due::DeviceClose, 1500);
                } else {
                    self.close(Kind::Device);
                }
            }
            Due::Toasts => {
                let mut next = None;
                if let Some(s) = self.find(Kind::Toast)
                    && let Component::Toast(t) = &mut s.comp
                {
                    next = t.expire();
                    s.dirty = true;
                }
                if let Some(n) = next {
                    self.timers.set(Due::Toasts, n.as_millis() as u64 + 10);
                }
            }
            Due::Memory => {
                if let Some(s) = self.find(Kind::Settings) {
                    s.dirty = true;
                    self.sys.memory = system::memory();
                    self.timers.set(Due::Memory, 2000);
                }
            }
            Due::Warm => {
                if let Some(ms) = self.kit.gpu.warm.as_ref().and_then(|w| w.look()) {
                    self.timers.set(Due::Warm, ms);
                }
            }
            Due::BarGlass => {
                for s in self.surfaces.iter_mut().filter(|s| s.kind() == Kind::MenuBar && s.overlapped) {
                    s.backdrop_dirty = true;
                }
            }
            Due::Devices => self.query_devices(),
            Due::Trim => {
                let _ = self.kit.gpu.device.poll(wgpu::PollType::Poll);
            }
        }
    }

    fn displays_changed(&mut self) {
        let now = window::monitors();
        let same = now.len() == self.screens.len()
            && now
                .iter()
                .zip(&self.screens)
                .all(|(a, b)| a.handle == b.mon.handle && a.bounds == b.mon.bounds && a.scale == b.mon.scale);
        if same {
            for (m, s) in now.into_iter().zip(&mut self.screens) {
                s.mon.work = m.work;
            }
            self.period = refresh_period();
            self.timers.ensure(Due::Bars, 100);
        } else {
            log::info("the displays have changed");
            self.build();
        }
        if self.takes_taskbar() && !self.sys.taskbar_shown {
            self.hide_taskbar();
        }
    }
}
