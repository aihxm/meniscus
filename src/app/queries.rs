//! Asks Windows for what the surfaces show. Answers come back as messages.

use super::*;

impl App {
    pub(super) fn tick_clock(&mut self) {
        let (date, time) = system::clock();
        if (&date, &time) != (&self.sys.date, &self.sys.time) {
            let tomorrow = !self.sys.date.is_empty() && date != self.sys.date;
            self.sys.date = date;
            self.sys.time = time;
            self.redraw_bars();
            if tomorrow && self.cfg.widgets.on_desktop {
                self.query_month(Day::today());
            }
        }
    }

    pub(super) fn read_battery(&mut self) {
        self.sys.battery = system::battery();
        match self.sys.battery {
            Some(b) if b.percent <= 15 && !b.charging => {
                if !std::mem::replace(&mut self.low_battery_told, true) {
                    let body = format!("{} % left. Connect the charger soon.", b.percent);
                    let open = Action::Open("ms-settings:batterysaver".into());
                    self.say(Weight::Important, glyph::WARNING, "Battery is low", body, Some(open));
                }
            }
            _ => self.low_battery_told = false,
        }
    }

    pub(super) fn refresh_tasks(&mut self) {
        let key = |t: &tasks::Tasks| -> Vec<(isize, String, bool)> {
            t.windows.iter().map(|w| (w.hwnd, w.app.clone(), w.minimised)).collect()
        };
        let before = key(&self.sys.tasks);
        self.sys.tasks.refresh();
        // A program that just started gets the focus before its window is visible. The event for that came
        // too early to recognise the window, so the focus is read again here.
        let old = self.sys.tasks.foreground;
        let f = tasks::foreground();
        if tasks::is_app_window(f) {
            self.sys.tasks.foreground = f.0 as isize;
        } else if !self.sys.tasks.windows.iter().any(|w| w.hwnd == old) {
            self.sys.tasks.foreground = 0;
        }
        // New titles are read when a menu opens. They do not need a frame.
        let known: Vec<isize> = before.iter().map(|w| w.0).collect();
        self.settle(&known);
        if key(&self.sys.tasks) != before || self.sys.tasks.foreground != old {
            self.place_docks();
            self.redraw_bars();
            let open = |w: &isize| self.sys.tasks.windows.iter().any(|t| t.hwnd == *w);
            let mut groups = std::mem::take(&mut self.sys.groups);
            for g in &mut groups {
                g.retain(open);
            }
            groups.retain(|g| !g.is_empty());
            self.sys.groups = groups;
            self.resize(Kind::Groups);
        }
    }

    pub(super) fn query_audio(&mut self) {
        if !std::mem::replace(&mut self.audio_pending, true) {
            self.worker.call(|| worker::post(Message::Audio(audio::query())));
        }
    }

    pub(super) fn query_devices(&self) {
        self.worker.scan(|| worker::post(Message::Devices(devices::query())));
    }

    pub(super) fn query_bin(&self) {
        self.worker.scan(|| worker::post(Message::Bin(shell::recycle_bin_count() > 0)));
    }

    /// Reads the notifications of other programs, on events only.
    pub(super) fn query_notices(&self) {
        if self.cfg.attention.notifications == Consent::Yes {
            self.worker.call(|| worker::post(Message::Notices(notices::query())));
        }
    }

    pub(super) fn query_month(&self, month: Day) {
        let month = Day { day: 1, ..month };
        self.worker.call(move || worker::post(Message::Appointments(month, calendar::appointments(month))));
    }

    /// Asks for the weather when somebody looks at it and the last answer is old.
    pub(super) fn refresh_weather(&mut self) {
        const FRESH: Duration = Duration::from_secs(20 * 60);
        let w = &self.cfg.widgets;
        if w.place.is_empty() || !w.order.contains(&Widget::Weather) {
            return;
        }
        if w.on_desktop {
            self.timers.set(Due::Weather, 30 * 60 * 1000);
        }
        if self.weather_at.is_some_and(|t| t.elapsed() < FRESH) {
            return;
        }
        self.weather_at = Some(Instant::now());
        let (place, lat, lon, f) = (w.place.clone(), w.latitude, w.longitude, w.fahrenheit);
        self.worker
            .scan(move || worker::post(Message::Weather(weather::query(&place, lat, lon, f).map_err(|e| e.message()))));
    }

    /// Everything the panels show that has no change notification of its own.
    pub(super) fn query_system(&mut self) {
        self.worker.call(|| {
            worker::post(Message::Radios(radios::query()));
            worker::post(Message::Media(media::query()));
        });
        self.query_displays();
        self.query_devices();
    }

    /// DDC/CI takes its time, so this runs beside everything else.
    fn query_displays(&self) {
        self.worker.scan(|| worker::post(Message::Displays(brightness::query())));
    }

    pub(super) fn query_quiet(&self) {
        self.worker.call(|| worker::post(Message::Quiet(quiet::session_active(), quiet::silenced())));
    }

    /// Page of the Control Centre that is on screen.
    pub(super) fn page(&mut self) -> Option<Page> {
        self.find(Kind::ControlCentre)
            .and_then(|s| if let Component::ControlCentre(st) = &s.comp { Some(st.page) } else { None })
    }

    pub(super) fn query_wifi(&self) {
        self.worker.call(|| worker::post(Message::Wifi(wifi::query())));
    }

    pub(super) fn scan_wifi(&mut self) {
        self.sys.wifi.scanning = true;
        self.worker.call(|| {
            worker::post(Message::Wifi(wifi::query()));
            wifi::scan();
        });
    }

    /// Reads what a page of the Control Centre shows.
    fn enter_page(&mut self, p: Page) {
        match p {
            Page::Wifi => self.scan_wifi(),
            Page::Bluetooth => self.query_devices(),
            Page::Sound => self.query_audio(),
            Page::Tray => self.sys.tray = tray::items(),
            Page::Main => {}
        }
    }

    pub(super) fn show_page(&mut self, p: Page) {
        if self.page().is_none() {
            self.toggle(Kind::ControlCentre);
        }
        if let Some(s) = self.find(Kind::ControlCentre)
            && let Component::ControlCentre(st) = &mut s.comp
        {
            st.go(p);
            s.dirty = true;
        }
        self.enter_page(p);
    }

    pub(super) fn request_icons(&mut self) {
        for (key, path) in std::mem::take(&mut self.kit.missing) {
            if !self.requested.insert(key) {
                continue;
            }
            if let Some(px) = path.strip_prefix("scene:").and_then(|s| scene_pixels(&self.kit.gpu, s)) {
                self.kit.icons.insert(key, &px);
                self.requested.remove(&key);
                self.redraw();
                continue;
            }
            self.worker.scan(move || {
                let px = icon_pixels(&path);
                if px.is_none() {
                    log::warn(format!("no icon for {path}"));
                }
                worker::post(Message::Icon(key, px));
            });
        }
    }

    pub(super) fn request_picture(&self) {
        for (i, s) in self.screens.iter().enumerate() {
            let (w, h) = s.mon.size();
            let handle = s.mon.handle;
            self.worker.scan(move || {
                worker::post(match shell::wallpaper_pixels(i, w, h) {
                    Ok(px) => Message::Picture(handle, px),
                    Err(e) => Message::Failed("Your wallpaper could not be read".into(), e),
                });
            });
        }
    }
}
