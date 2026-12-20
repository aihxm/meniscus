//! Carries out what the components ask for. Every side effect of the interface is in this file.

use super::*;
use crate::platform::audio::Flow;
use crate::platform::identity;
use crate::shell_mode;
use std::rc::Rc;
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, SetForegroundWindow};

/// Lets the program we are about to start come to the front.
pub(super) fn allow_foreground() {
    const ANY: u32 = u32::MAX;
    unsafe {
        let _ = AllowSetForegroundWindow(ANY);
    }
}

impl App {
    pub(super) fn perform(&mut self, actions: Vec<Action>, from: HWND) {
        // Something new comes to the front, so the old window does not need the focus back first.
        let leaves = actions.iter().any(|a| {
            matches!(
                a,
                Action::Launch(_)
                    | Action::Activate(_)
                    | Action::Open(_)
                    | Action::OpenWith(..)
                    | Action::Toggle(_)
                    | Action::Settings(_)
                    | Action::RevealTaskbar
                    | Action::EmptyBin
                    | Action::PowerMenu
            )
        });
        for a in actions {
            self.act(a, from, leaves);
        }
    }

    pub(super) fn start(&self, what: String, run: impl FnOnce() -> Result<(), String> + Send + 'static) {
        allow_foreground();
        self.worker.shell(move || {
            if let Err(e) = run() {
                worker::post(Message::Failed(format!("{what} could not be opened"), e));
            }
        });
    }

    fn act(&mut self, a: Action, from: HWND, leaves: bool) {
        match a {
            Action::Launch(id) => {
                let n = self.cfg.launcher.usage.entry(id.clone()).or_insert(0);
                *n = n.saturating_add(1);
                self.timers.set(Due::Save, 1500);
                let name = self.sys.name_of(&id).unwrap_or_else(|| "The application".into());
                self.start(name, move || apps::launch(&id));
            }
            Action::Activate(h) => {
                tasks::activate(h);
                self.sys.tasks.foreground = h;
                self.redraw_bars();
            }
            Action::Minimise(h) => tasks::minimise(h),
            Action::Close(h) => tasks::close(h),
            Action::System(h, c) => tasks::system_command(h, c),
            Action::Open(t) => self.start(nice_name(&t), move || shell::open(&t)),
            Action::OpenWith(p, args) => self.start(nice_name(&p), move || shell::open_with(&p, Some(&args))),
            Action::Toggle(k) => self.toggle(k),
            Action::Settings(page) => self.show_settings(page),
            Action::Dismiss => self.close_panels(!leaves),
            Action::Menu(r, above, items) => self.show_menu(from, r, above, items),
            Action::Device(r) => {
                if self.find(Kind::Device).is_some() {
                    self.close(Kind::Device);
                } else if let Some(i) = self.index(from) {
                    let near = self.on_screen(i, r);
                    let above = self.surfaces[i].kind() == Kind::Dock;
                    let screen = self.surfaces[i].screen;
                    self.timers.cancel(Due::DeviceClose);
                    self.query_devices();
                    self.open(screen, Component::Device(Default::default()), Some((near, above)), true);
                }
            }
            Action::Volume(flow, v) => {
                self.volume_hold = Instant::now();
                let a = &mut self.sys.audio;
                let (level, muted) = match flow {
                    Flow::Output => (&mut a.volume, &mut a.muted),
                    Flow::Input => (&mut a.gain, &mut a.mic_muted),
                };
                if (v - *level).abs() > 0.0005 || *muted {
                    (*level, *muted) = (v, v <= 0.0);
                    audio::request_volume(&self.worker, flow, v);
                    self.redraw_bars();
                }
            }
            Action::Mute(flow) => {
                let a = &mut self.sys.audio;
                let muted = if flow == Flow::Output { &mut a.muted } else { &mut a.mic_muted };
                *muted = !*muted;
                self.worker.call(move || audio::toggle_mute(flow));
                self.redraw_bars();
            }
            Action::Endpoint(flow, id) => {
                if flow == Flow::Output {
                    self.expected_output = Some(id.clone());
                }
                self.worker.call(move || {
                    if let Err(e) = policy::set_default(flow, &id) {
                        log::warn(format!("default device {id}: {e:?}"));
                        worker::post(Message::Failed(
                            "The device could not be changed".into(),
                            format!("{e} The sound settings are open instead."),
                        ));
                        let _ = shell::open("ms-settings:sound");
                    }
                    worker::post(Message::AudioChanged);
                });
            }
            Action::Brightness(monitor, v) => {
                self.volume_hold = Instant::now();
                if let Some(d) = self.sys.displays.iter_mut().find(|d| d.monitor == monitor)
                    && d.level.is_none_or(|b| (b - v).abs() > 0.004)
                {
                    d.level = Some(v);
                    brightness::request(&self.worker, monitor, v);
                    self.redraw_bars();
                }
            }
            Action::Page(p) => self.show_page(p),
            Action::Wifi(ask) => self.wifi(ask),
            Action::OpenTray => {
                if self.host.is_some() {
                    self.show_page(Page::Tray);
                } else {
                    self.close_panels(false);
                    // The list of hidden icons belongs to the taskbar, which has to be there for it.
                    self.reveal_taskbar();
                    self.worker.shell(|| {
                        if let Err(e) = tray::open_overflow() {
                            log::debug(format!("hidden tray icons: {e}"));
                        }
                    });
                }
            }
            Action::Tray(key, how) => {
                if let Some(i) = self.sys.tray.iter().find(|i| i.key == key).cloned() {
                    // Menus of other programs open at the pointer and need the foreground.
                    allow_foreground();
                    // Many programs open their window only at the second press.
                    let soon = Duration::from_millis(unsafe { GetDoubleClickTime() } as u64);
                    let twice =
                        how == tray::Press::Left && self.pressed.is_some_and(|(k, t)| k == key && t.elapsed() < soon);
                    self.pressed = (!twice).then(|| (key, Instant::now()));
                    tray::press(&i, if twice { tray::Press::Double } else { how }, cursor());
                }
            }
            Action::MoveWindow(dx, dy) => {
                if let Some(i) = self.index(from) {
                    self.surfaces[i].move_by(dx, dy);
                    // The pointer stays where it is on the glass.
                    let p = &mut self.surfaces[i].ui.input.pos;
                    *p = (p.0 - dx, p.1 - dy);
                    self.timers.ensure(Due::Overlap, 8);
                }
            }
            Action::Radio { wifi, on } => {
                self.worker.call(move || {
                    if let Err(e) = radios::set(wifi, on) {
                        let name = if wifi { "Wi-Fi" } else { "Bluetooth" };
                        worker::post(Message::Failed(format!("{name} could not be switched"), e));
                    }
                    worker::post(Message::RadiosChanged);
                });
            }
            Action::WindowsLight(on) => {
                self.sys.windows_light = on;
                self.worker.call(move || {
                    if let Err(e) = system::set_windows_light(on) {
                        worker::post(Message::Failed("The Windows app mode could not be changed".into(), e));
                    }
                });
                self.kit.theme = Theme::resolve(&self.cfg, on);
                self.redraw();
            }
            Action::Media(c) => self.worker.call(move || media::send(c)),
            Action::Edit(Edit(f)) => self.edit(f),
            Action::Gaming => self.toggle_gaming(),
            Action::PickGame => {
                allow_foreground();
                self.worker.shell(|| {
                    if let Some(path) = shell::pick_program() {
                        worker::post(Message::Game(path));
                    }
                });
            }
            Action::Chord(keys) => {
                self.chord = keys;
                self.timers.set(Due::Chord, 90);
            }
            Action::EmptyBin => {
                allow_foreground();
                self.worker.shell(|| {
                    shell::empty_recycle_bin();
                    worker::post(Message::Bin(shell::recycle_bin_count() > 0));
                });
            }
            Action::RevealTaskbar => self.reveal_taskbar(),
            Action::TakeFocus => self.take_focus(from),
            Action::Forget(windows, own) => {
                self.sys.notices.retain(|n| !windows.contains(&n.id));
                self.sys.messages.retain(|m| !own.contains(&m.id));
                if !windows.is_empty() {
                    self.worker.call(move || notices::remove(&windows));
                }
                self.redraw_bars();
            }
            Action::ClearHistory => {
                self.sys.history.clear();
                self.redraw_bars();
            }
            Action::Month(m) => self.query_month(m),
            Action::Files(q) => {
                self.file_query = q;
                self.timers.set(Due::Files, 60);
            }
            Action::Copy(text) => {
                if let Err(e) = window::set_clipboard_text(&text) {
                    self.toast(glyph::WARNING, "Nothing was copied", e.message(), None);
                }
            }
            Action::Place(name) => self.worker.scan(move || worker::post(Message::Place(weather::locate(&name)))),
            Action::Stage(windows) => {
                self.previous = HWND::default();
                self.close_panels(false);
                if self.cfg.group_alone {
                    for w in self.sys.tasks.windows.iter().filter(|w| !w.minimised && !windows.contains(&w.hwnd)) {
                        tasks::minimise(w.hwnd);
                    }
                }
                allow_foreground();
                tasks::raise(&windows);
            }
            Action::Combine(a, b) => {
                let g = &mut self.sys.groups;
                g.retain(|s| !s.iter().any(|w| a.contains(w) || b.contains(w)));
                g.push(a.into_iter().chain(b).collect());
                self.resize(Kind::Groups);
            }
            Action::Separate(w) => {
                self.sys.groups.retain(|s| !s.iter().any(|x| w.contains(x)));
                self.resize(Kind::Groups);
            }
            Action::KeepWorkspace(at) => self.keep_workspace(at),
            Action::RenameWorkspace(i, name) => self.rename_workspace(i, name),
            Action::DropWorkspace(i) => self.drop_workspace(i),
            Action::Workspace(i) => self.switch_workspace(i),
            Action::Desk(id) => self.go_to_desk(id),
            Action::SendToDesk(w, id) => self.send_to_desk(w, id),
            Action::PowerMenu => {
                allow_foreground();
                self.worker.shell(shell::shutdown_dialog);
            }
            Action::SignOut | Action::Restart | Action::ShutDown => {
                let how = match a {
                    Action::SignOut => system::End::SignOut,
                    Action::Restart => system::End::Restart,
                    _ => system::End::ShutDown,
                };
                if let Err(e) = system::end_session(how) {
                    self.toast(glyph::WARNING, "Windows did not end the session", e, None);
                }
            }
            Action::Identity(on) => self.worker.shell(move || {
                let r = if on { identity::register() } else { identity::unregister() };
                worker::post(match (r, on) {
                    (Ok(()), true) => Message::Told(
                        "Package identity is registered".into(),
                        "Windows uses it from the next start of Meniscus on.".into(),
                    ),
                    (Ok(()), false) => Message::Told(
                        "Package identity is removed".into(),
                        "Meniscus works without it as before.".into(),
                    ),
                    (Err(e), _) => Message::Failed("The package identity could not be changed".into(), e),
                });
            }),
            Action::ShellMode(on) => {
                let r = if on { shell_mode::enable() } else { shell_mode::disable() };
                self.sys.shell = shell_mode::status();
                match r {
                    Ok(()) if on => self.toast(
                        glyph::INFO,
                        "Meniscus replaces Explorer",
                        "From the next sign-in on. Windows will ask you once.",
                        None,
                    ),
                    Ok(()) => self.toast(
                        glyph::INFO,
                        "Explorer stays your desktop",
                        "Nothing changes at the next sign-in.",
                        None,
                    ),
                    Err(e) => self.toast(glyph::WARNING, "The shell could not be changed", e, None),
                }
                self.redraw();
            }
            Action::Lock => system::lock(),
            Action::Sleep => self.worker.shell(system::sleep),
            Action::ResetSettings => self.reset_settings(),
            Action::Install => match lifecycle::install().and_then(|exe| lifecycle::hand_over(&exe, &["--settings"])) {
                Ok(()) => self.quit = true,
                Err(e) => {
                    log::error(format!("installation failed: {e}"));
                    self.toast(glyph::WARNING, "Meniscus could not be installed", e, None);
                }
            },
            Action::Uninstall => {
                let run = std::env::current_exe()
                    .and_then(|exe| std::process::Command::new(exe).args(["--uninstall", "--quiet"]).spawn())
                    .map_err(|e| e.to_string());
                match run {
                    Ok(_) => self.quit = true,
                    Err(e) => self.toast(glyph::WARNING, "Meniscus could not be removed", e, None),
                }
            }
            Action::Quit => self.quit = true,
        }
    }

    fn wifi(&mut self, ask: WifiAsk) {
        match ask {
            WifiAsk::Scan => self.scan_wifi(),
            WifiAsk::Connect(n, password) => {
                self.sys.wifi.joining = Some(n.name.clone());
                self.sys.wifi.failed = None;
                self.worker.call(move || {
                    if let Err(e) = wifi::connect(&n, &password) {
                        worker::post(Message::WifiOutcome(wifi::Outcome::Failed(n.name.clone(), e, false)));
                    }
                });
            }
            WifiAsk::Disconnect => self.worker.call(|| {
                if let Err(e) = wifi::disconnect() {
                    worker::post(Message::Failed("Wi-Fi could not be disconnected".into(), e));
                }
            }),
            WifiAsk::Forget(profile) => self.worker.call(move || {
                if let Err(e) = wifi::forget(&profile) {
                    worker::post(Message::Failed(format!("{profile} could not be forgotten"), e));
                }
                worker::post(Message::WifiChanged);
            }),
        }
        self.redraw_bars();
    }

    fn reveal_taskbar(&mut self) {
        unsafe {
            shell::set_taskbar_visible(true);
            self.sys.taskbar_shown = self.takes_taskbar();
            if let Some(h) = shell::explorer_tray() {
                // An auto-hidden taskbar slides in as soon as it is active.
                let _ = SetForegroundWindow(h);
            }
        }
        self.sync_docks();
        self.redraw_bars();
    }

    fn reset_settings(&mut self) {
        self.save();
        let path = Config::path();
        if let Err(e) = std::fs::copy(&path, path.with_file_name("config.before-reset.toml")) {
            log::warn(format!("the old settings could not be kept: {e}"));
        }
        let mut fresh = Config::default();
        fresh.dock.pinned = Some(messages::first_pins(&self.sys));
        self.edit(Rc::new(move |c| *c = fresh.clone()));
        self.toast(glyph::INFO, "Settings have been reset", "The old ones are kept in the settings folder.", None);
    }

    /// Applies a change and everything that follows from it.
    pub(super) fn edit(&mut self, f: Rc<dyn Fn(&mut Config)>) {
        let old = self.cfg.clone();
        f(&mut self.cfg);
        self.cfg = std::mem::take(&mut self.cfg).sanitised();
        if self.cfg == old {
            return;
        }
        self.timers.set(Due::Save, 500);
        let (new, gpu) = (&self.cfg, &self.kit.gpu);

        if (new.theme, new.appearance) != (old.theme, old.appearance) || new.clarity != old.clarity {
            self.kit.theme = Theme::resolve(new, self.sys.windows_light);
        }
        let (a, b) = (&new.wallpaper, &old.wallpaper);
        if a.scene != b.scene || (a.tone != b.tone && a.scene != Scene::Mine) {
            if a.scene == Scene::Mine {
                self.request_picture();
            } else {
                for s in &mut self.screens {
                    s.change(gpu, a, new.motion);
                }
            }
            for s in &mut self.surfaces {
                s.backdrop_dirty = true;
            }
        }
        if a.animated != b.animated {
            for s in &mut self.screens {
                s.resume();
            }
            self.wall_due = Instant::now();
        }
        if new.performance.glass != old.performance.glass {
            for s in &mut self.screens {
                s.no_duplication = false;
                s.capture_failed = false;
            }
            self.overlap_dirty = true;
        }
        if new.performance.live_fps != old.performance.live_fps
            || new.performance.live_detail != old.performance.live_detail
        {
            for i in 0..self.screens.len() {
                self.stop_capture(i);
            }
        }
        if self.cfg.windows_key != old.windows_key {
            self.keep_key();
        }
        if self.cfg.replace_taskbar != old.replace_taskbar && !self.safe && !self.sys.standalone {
            if self.cfg.replace_taskbar {
                self.hide_taskbar();
            } else {
                self.sys.taskbar_shown = false;
                lifecycle::restore();
            }
        }
        if self.cfg.start_with_windows != old.start_with_windows
            && let Err(e) = system::set_autostart(self.cfg.start_with_windows)
        {
            self.cfg.start_with_windows = old.start_with_windows;
            self.toast(glyph::WARNING, "The startup entry could not be changed", e, None);
        }
        if self.cfg.own_tray != old.own_tray {
            self.keep_tray();
        }
        if self.cfg.shortcuts != old.shortcuts {
            self.recording = false;
            self.register_shortcuts();
        }
        if self.cfg.typeface != old.typeface && self.kit.text.set_typeface(self.cfg.typeface) {
            self.sys.typeface = self.kit.text.typeface().to_owned();
        }
        if self.cfg.attention != old.attention {
            if self.cfg.attention.notifications != Consent::Yes {
                self.sys.notices.clear();
                self.sys.history.clear();
                self.worker.call(notices::shutdown);
            } else if old.attention.notifications != Consent::Yes {
                self.query_notices();
            }
            self.overlap_dirty = true;
        }
        if self.cfg.gaming != old.gaming {
            self.overlap_dirty = true;
        }
        if self.cfg.widgets.fahrenheit != old.widgets.fahrenheit || self.cfg.widgets.place != old.widgets.place {
            self.weather_at = None;
            if self.cfg.widgets.place.is_empty() {
                self.sys.weather = None;
            }
        }
        if self.cfg.menu_bar != old.menu_bar || self.cfg.dock.all_displays != old.dock.all_displays {
            self.build_bars();
        } else {
            if self.cfg.dock != old.dock {
                self.place_docks();
                self.reserve_space();
            }
            if self.cfg.widgets != old.widgets {
                let (a, b) = (&self.cfg.widgets, &old.widgets);
                if a.on_desktop != b.on_desktop || a.order.is_empty() != b.order.is_empty() {
                    self.build_board();
                } else {
                    self.resize(Kind::Board);
                }
                self.refresh_weather();
            }
            self.sync_docks();
        }
        self.redraw();
    }
}

/// Name for an error message.
fn nice_name(target: &str) -> String {
    if target.starts_with("ms-") {
        return "The Windows page".into();
    }
    if target.starts_with("http") {
        return "The browser".into();
    }
    let file = target.rsplit('\\').next().unwrap_or(target);
    file.trim_end_matches(".exe").to_owned()
}
