//! Takes in the answers of the worker threads and the callbacks of Windows.

use super::*;

impl App {
    pub(super) fn message(&mut self, m: Message) {
        if self.pace == Pace::Asleep && m.is_hint() {
            let kind = std::mem::discriminant(&m);
            if self.missed.iter().all(|o| std::mem::discriminant(o) != kind) {
                self.missed.push(m);
            }
            return;
        }
        match m {
            Message::Ended(pid) => self.game_ended(pid),
            Message::Game(path) => self.add_game(path),
            Message::Icon(key, px) => {
                if let Some(px) = px {
                    self.kit.icons.insert(key, &px);
                    self.requested.remove(&key);
                    self.redraw();
                }
            }
            Message::Apps(list) => {
                self.apps_at = Some(Instant::now());
                self.sys.index = apps::Index::new(list);
                if self.cfg.dock.pinned.is_none() {
                    self.cfg.dock.pinned = Some(first_pins(&self.sys));
                    self.timers.set(Due::Save, 400);
                }
                self.refresh_launcher();
                self.place_docks();
                self.redraw();
            }
            Message::AudioChanged => self.query_audio(),
            Message::Audio(new) => {
                self.audio_pending = false;
                self.audio_changed(new);
            }
            Message::MediaChanged => self.worker.call(|| worker::post(Message::Media(media::query()))),
            Message::Media(m) => {
                if m != self.sys.media {
                    self.sys.media = m;
                    self.redraw_bars();
                }
            }
            Message::TimelineChanged => {
                // Between these reports the position is arithmetic, and nobody needs it while no bar shows it.
                const SHOWN: [Kind; 3] = [Kind::PullDown, Kind::Centre, Kind::Board];
                if self.surfaces.iter().any(|s| SHOWN.contains(&s.kind()) && !s.hidden) {
                    self.worker.call(|| {
                        if let Some((at, length)) = media::position() {
                            worker::post(Message::Timeline(at, length));
                        }
                    });
                }
            }
            Message::Timeline(at, length) => {
                if let Some(m) = &mut self.sys.media {
                    let jumped = (m.elapsed() - at).abs() > 1.2 || (m.length - length).abs() > 0.5;
                    (m.position, m.length, m.read) = (at, length, Instant::now());
                    if jumped {
                        self.redraw_bars();
                    }
                }
            }
            Message::Notices(list) => {
                self.sys.notices_allowed = list.is_some();
                let list = list.unwrap_or_default();
                if list != self.sys.notices {
                    notices::remember(&mut self.sys.history, &self.sys.notices, &list);
                    self.sys.notices = list;
                    self.redraw_bars();
                }
            }
            Message::Appointments(month, list) => {
                let a = &mut self.sys.appointments;
                a.retain(|a| (a.day.year, a.day.month) != (month.year, month.month));
                a.extend(list);
                self.redraw_bars();
            }
            Message::Weather(w) => {
                match w {
                    Ok(w) => self.sys.weather = Some(w),
                    Err(e) => {
                        log::warn(format!("weather: {e}"));
                        // The next look may try again, but not at once.
                        self.weather_at = Some(Instant::now() - Duration::from_secs(17 * 60));
                    }
                }
                self.redraw_bars();
            }
            Message::Place(Ok((name, lat, lon))) => {
                self.weather_at = None;
                self.sys.weather = None;
                self.edit(std::rc::Rc::new(move |c| {
                    let w = &mut c.widgets;
                    (w.place, w.latitude, w.longitude) = (name.clone(), lat, lon);
                    if !w.order.contains(&Widget::Weather) {
                        w.order.push(Widget::Weather);
                    }
                }));
                self.refresh_weather();
            }
            Message::Place(Err(e)) => self.toast(glyph::CLOUD, "The place was not found", e, None),
            Message::Files(q, list) => {
                if q == self.file_query {
                    self.sys.files = (q, list);
                    self.refresh_launcher();
                }
            }
            Message::Recent(list) => {
                self.sys.recent = list;
                self.refresh_launcher();
            }
            Message::RadiosChanged => {
                self.worker.call(|| worker::post(Message::Radios(radios::query())));
                self.query_devices();
            }
            Message::Radios(r) => {
                if r != self.sys.radios {
                    self.sys.radios = r;
                    self.redraw_bars();
                }
            }
            Message::Devices(d) => {
                if d != self.sys.devices {
                    self.sys.devices = d;
                    self.redraw_bars();
                }
            }
            Message::DevicesChanged => self.timers.ensure(Due::Devices, 400),
            Message::Displays(d) => {
                let same = d.len() == self.sys.displays.len();
                self.sys.displays = d;
                if !same {
                    self.resize(Kind::ControlCentre);
                }
                self.redraw_bars();
            }
            Message::BrightnessSet(monitor, level) => {
                if self.volume_hold.elapsed() > Duration::from_millis(350)
                    && let Some(d) = self.sys.displays.iter_mut().find(|d| d.monitor == monitor)
                {
                    d.level = Some(level);
                    self.redraw_bars();
                }
            }
            Message::WifiChanged | Message::WifiSignal => {
                if self.page() == Some(Page::Wifi) {
                    self.query_wifi();
                }
            }
            Message::WifiScanned => {
                self.sys.wifi.scanning = false;
                if self.page() == Some(Page::Wifi) {
                    self.query_wifi();
                }
            }
            Message::Wifi(new) => {
                let w = &mut self.sys.wifi;
                let old = std::mem::replace(w, new);
                (w.scanning, w.joining, w.failed) = (old.scanning, old.joining, old.failed);
                self.redraw_bars();
            }
            Message::NoticesChanged => self.timers.ensure(Due::Notices, 120),
            Message::WindowsKey => self.toggle(Kind::Launcher),
            Message::WifiOutcome(o) => self.wifi_outcome(o),
            Message::TrayChanged => {
                self.sys.tray = tray::items();
                self.redraw_bars();
            }
            Message::Balloon(title, text) => self.say(Weight::Casual, glyph::INFO, title, text, None),
            Message::QuietChanged => self.query_quiet(),
            Message::Quiet(session, silenced) => {
                (self.sys.session, self.sys.silenced) = (session, silenced);
                self.redraw();
            }
            Message::Desks(d) => {
                self.sys.desks = d;
                self.resize(Kind::Groups);
            }
            Message::Bin(full) => {
                if full != self.sys.bin_full {
                    self.sys.bin_full = full;
                    self.redraw_bars();
                }
            }
            Message::Picture(monitor, px) => {
                if self.cfg.wallpaper.scene == Scene::Mine
                    && let Some(i) = self.screens.iter().position(|s| s.mon.handle == monitor)
                {
                    self.screens[i].set_picture(&self.kit.gpu, &px);
                    for s in self.surfaces.iter_mut().filter(|s| s.screen == i) {
                        s.dirty = true;
                        s.backdrop_dirty = true;
                    }
                }
            }
            Message::Told(title, body) => self.toast(glyph::INFO, title, body, None),
            Message::Failed(title, body) => {
                log::warn(format!("{title}: {body}"));
                self.toast(glyph::WARNING, title, body, None);
            }
            Message::Frame(monitor, changed) => self.glass_changed(monitor, &changed),
            Message::ProtectionChanged => self.overlap_dirty = true,
            Message::CaptureEnded(monitor, id, why) => self.capture_ended(monitor, id, &why),
            Message::DeviceLost(why) => {
                log::error(format!("graphics device lost: {why}"));
                // A fresh process is the only clean way to get every GPU object back.
                if self.kit.start.elapsed() > Duration::from_secs(30)
                    && let Ok(exe) = std::env::current_exe()
                {
                    let _ = lifecycle::hand_over(&exe, &[]);
                }
                self.quit = true;
            }
        }
    }

    /// The live capture of a display has new pixels in these places.
    fn glass_changed(&mut self, monitor: isize, changed: &[RECT]) {
        let Some(i) = self.screens.iter().position(|s| s.mon.handle == monitor) else { return };
        let m = self.screens[i].mon.bounds;
        for s in self.surfaces.iter_mut().filter(|s| s.screen == i && s.overlapped) {
            let b = s.bounds();
            let b =
                RECT { left: b.left - m.left, top: b.top - m.top, right: b.right - m.left, bottom: b.bottom - m.top };
            if !changed.iter().any(|c| intersects(c, &b)) {
                continue;
            }
            if s.kind() == Kind::MenuBar && !self.dragging {
                // Behind the strongest frost a lower rate looks the same.
                self.timers.ensure(Due::BarGlass, 66);
            } else {
                s.backdrop_dirty = true;
            }
        }
    }

    fn capture_ended(&mut self, monitor: isize, id: u64, why: &str) {
        let hit = |s: &Screen| s.mon.handle == monitor && s.capture.as_ref().is_some_and(|c| c.id == id);
        let Some(i) = self.screens.iter().position(hit) else { return };
        let duplicated = self.screens[i].capture.as_ref().is_some_and(|c| c.method == Method::Desktop);
        log::warn(format!("live glass ended: {why}"));
        self.stop_capture(i);
        // A display of another graphics card, or too many programs that duplicate: there is a second way to
        // look behind the glass before the wallpaper has to do.
        if duplicated && capture::windows::supported() {
            self.screens[i].no_duplication = true;
        } else {
            self.screens[i].capture_failed = true;
        }
    }

    fn wifi_outcome(&mut self, o: wifi::Outcome) {
        self.sys.wifi.joining = None;
        match o {
            wifi::Outcome::Connected(_) => self.sys.wifi.failed = None,
            wifi::Outcome::Failed(name, why, wrong) => {
                let shown = self.page() == Some(Page::Wifi);
                if wrong
                    && let Some(ssid) = self.sys.wifi.networks.iter().find(|n| n.name == name).map(|n| n.ssid.clone())
                    && let Some(Component::ControlCentre(st)) = self.find(Kind::ControlCentre).map(|s| &mut s.comp)
                {
                    st.ask_again(&ssid);
                }
                if !shown {
                    let open = Some(Action::Page(Page::Wifi));
                    self.say(Weight::Asked, glyph::OFFLINE, format!("{name}: no connection"), why.clone(), open);
                }
                self.sys.wifi.failed = Some((name, why));
            }
        }
        if self.page() == Some(Page::Wifi) {
            self.query_wifi();
        }
        self.redraw_bars();
    }

    fn audio_changed(&mut self, mut new: audio::State) {
        // While the slider moves, answers to earlier steps would pull it back.
        if self.volume_hold.elapsed() < Duration::from_millis(350) {
            let a = &self.sys.audio;
            (new.volume, new.muted, new.gain, new.mic_muted) = (a.volume, a.muted, a.gain, a.mic_muted);
        }
        if new == self.sys.audio {
            return;
        }
        let old = std::mem::replace(&mut self.sys.audio, new);
        if let Some(w) = &mut self.audio_watch {
            w.follow(audio::Flow::Output, self.sys.audio.current().map_or("", |o| &o.id));
            w.follow(audio::Flow::Input, self.sys.audio.microphone().map_or("", |o| &o.id));
        }
        let ready = |l: &[audio::Endpoint]| l.iter().filter(|o| o.ready).map(|o| o.id.clone()).collect::<Vec<_>>();
        let (before, now) = (ready(&old.outputs), ready(&self.sys.audio.outputs));
        let same_list = before == now;
        if std::mem::replace(&mut self.audio_known, true) {
            let added = self.sys.audio.outputs.iter().find(|o| o.ready && !before.contains(&o.id)).cloned();
            let current = self.sys.audio.current().cloned();
            let before = old.current().map(|o| o.id.clone());
            let expected = self.expected_output.take();
            if let Some(o) = added {
                if self.cfg.device_panels {
                    self.announce(o.id);
                }
            } else if let Some(c) = current
                && before.as_ref() != Some(&c.id)
            {
                if expected.as_ref() != Some(&c.id) && self.find(Kind::Device).is_none() {
                    let symbol = if c.headphones { glyph::HEADPHONES } else { glyph::SPEAKER };
                    let open = Action::Open("ms-settings:sound".into());
                    let back = before.filter(|b| self.sys.audio.outputs.iter().any(|o| o.ready && o.id == *b));
                    let back = back.map(|b| ("Switch back".to_owned(), Action::Endpoint(audio::Flow::Output, b)));
                    self.say_with(
                        Weight::Casual,
                        symbol,
                        format!("Sound plays on {}", c.name),
                        c.device,
                        Some(open),
                        back.into_iter().collect(),
                    );
                }
            } else if expected.is_some() {
                self.expected_output = expected;
            }
        }
        if !same_list {
            self.query_devices();
        }
        self.redraw_bars();
    }

    /// Opens the device panel for an output that has just appeared.
    fn announce(&mut self, id: String) {
        let quiet = self.quiet_screen().filter(|_| self.sys.focus.cards());
        let Some(quiet) = quiet else {
            if let Some(o) = self.sys.audio.outputs.iter().find(|o| o.id == id).cloned() {
                let open = Action::Open("ms-settings:sound".into());
                self.say(Weight::Casual, glyph::HEADPHONES, format!("{} connected", o.name), o.device, Some(open));
            }
            return;
        };
        self.surfaces.retain(|s| s.kind() != Kind::Device);
        let at = self.active_screen();
        let screen = if self.veiled(at) { quiet } else { at };
        self.open(screen, Component::Device(device_panel::State { arrived: Some(id) }), None, false);
        self.timers.set(Due::DeviceClose, 6500);
    }

    fn refresh_launcher(&mut self) {
        for s in &mut self.surfaces {
            if let Component::Launcher(st) = &mut s.comp {
                st.invalidate();
                s.dirty = true;
            }
        }
    }
}

/// First start: the dock takes over what the user had pinned to the taskbar.
pub(super) fn first_pins(sys: &Sys) -> Vec<String> {
    let known = |id: &str| sys.index.by_id(id).map(|a| a.id.clone());
    let mut pins: Vec<String> = Vec::new();
    let explorer = known("Microsoft.Windows.Explorer");
    let taskbar = apps::taskbar_pins().into_iter().map(|(path, args)| {
        let exact = sys.index.list.iter().find(|a| !args.is_empty() && a.args == args);
        match exact.or_else(|| sys.index.by_target(&path)) {
            Some(a) => a.id.clone(),
            None => path,
        }
    });
    let extra = [
        "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel",
        "Microsoft.WindowsStore_8wekyb3d8bbwe!App",
    ];
    for id in explorer.into_iter().chain(taskbar).chain(extra.into_iter().filter_map(known)) {
        if !pins.iter().any(|p| p.eq_ignore_ascii_case(&id)) && sys.name_of(&id).is_some() {
            pins.push(id);
        }
    }
    pins.truncate(12);
    pins
}
