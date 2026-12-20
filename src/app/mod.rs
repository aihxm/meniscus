//! The application: owns all state, turns events into state, and state into frames.

mod actions;
mod banners;
mod desktop;
mod events;
mod gaming;
mod messages;
mod panels;
mod presence;
#[cfg(feature = "tools")]
pub mod preview;
mod queries;
mod surface;
mod timers;
mod upkeep;
mod workspaces;

use crate::components::pages::Page;
use crate::components::*;
use crate::config::settings::*;
use crate::lifecycle;
use crate::platform::calendar::{self, Day};
use crate::platform::capture::{self, Method};
use crate::platform::presence::Presence;
use crate::platform::window::{self, Event, Role, key_down};
use crate::platform::worker::{self, Message, Worker};
use crate::platform::{
    apps, audio, brightness, devices, files, media, notices, policy, quiet, radios, shell, system, tasks, tray,
    weather, wifi, winkey,
};
use crate::renderer::draw::Rect;
use crate::renderer::gpu::Gpu;
use crate::renderer::icons::IconStore;
use crate::renderer::text::TextEngine;
use crate::themes::Theme;
use crate::ui::glyph;
use crate::utils::log;
use desktop::Screen;
use gaming::{Pace, Playing};
use std::collections::HashSet;
use std::time::{Duration, Instant};
use surface::{Component, Kit, Place, Surface, composite, icon_pixels, role, scene_pixels};
use timers::{Due, Timers};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::DirectComposition::DCompositionWaitForCompositorClock;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, VIRTUAL_KEY, VK_LBUTTON};
use windows::Win32::UI::Shell::{ABE_BOTTOM, ABE_TOP};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Number of global shortcuts, and the two that stay in force during a game.
const SHORTCUTS: i32 = 10;
const HOTKEY_QUIT: i32 = 4;
const HOTKEY_GAMING: i32 = 10;

pub struct App {
    control: HWND,
    cfg: Config,
    sys: Sys,
    kit: Kit,
    worker: Worker,
    hooks: tasks::Hooks,
    audio_watch: Option<audio::Watcher>,
    /// Our own tray, while the user wants one.
    host: Option<tray::Host>,
    win_key: Option<winkey::WinKey>,
    /// Tray icon pressed last, and when.
    pressed: Option<(u64, Instant)>,
    /// Windows a workspace waits for.
    awaited: Vec<workspaces::Awaited>,
    /// Windows is silenced because of our focus mode.
    silencing: bool,
    screens: Vec<Screen>,
    surfaces: Vec<Surface>,
    timers: Timers,
    appbars: Vec<(usize, bool, shell::AppBar)>,
    /// Takes no space. Windows tells registered bars when a full-screen program opens or closes.
    sentinel: Option<shell::AppBar>,
    /// How much may happen at the moment.
    pace: Pace,
    playing: Option<Playing>,
    /// Process for which the user has switched Gaming Mode off.
    excused: Option<u32>,
    /// The shortcuts have been left to a game.
    gave_way: bool,
    /// Hints that came while nobody looked.
    missed: Vec<Message>,
    /// Icons that have been asked for and not answered, or that do not exist.
    requested: HashSet<u64>,
    /// Window that had the focus before one of our panels took it.
    previous: HWND,
    chord: Vec<VIRTUAL_KEY>,
    overlap_dirty: bool,
    dragging: bool,
    /// Refresh period of the display in seconds.
    period: f32,
    last_frame: Instant,
    wall_due: Instant,
    unlocked: bool,
    screen_on: bool,
    volume_hold: Instant,
    /// The user picked an output here, so its change needs no announcement.
    expected_output: Option<String>,
    audio_known: bool,
    audio_pending: bool,
    apps_at: Option<Instant>,
    recording: bool,
    low_battery_told: bool,
    /// Started without the parts that could have made the last starts fail.
    safe: bool,
    quit: bool,
    /// Number of the next message for the Notification Centre.
    next_message: u64,
    load_at: Instant,
    weather_at: Option<Instant>,
    /// Latest query of the launcher for files.
    file_query: String,
    work: Work,
    /// Where the pointer is for automated runs, which must not move the real one.
    test_pointer: POINT,
}

/// How much a message matters to somebody who does not want to be disturbed.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Weight {
    Asked,
    Important,
    Casual,
}

/// What the main thread has been doing since the last `--dump`, which writes it to the log.
struct Work {
    since: Instant,
    rounds: u32,
    window_events: u32,
    overlap_checks: u32,
    overlap_time: Duration,
    frames: u32,
    drawn: u32,
    laid_out: u32,
    frame_time: Duration,
}

impl Work {
    fn new() -> Self {
        Self {
            since: Instant::now(),
            rounds: 0,
            window_events: 0,
            overlap_checks: 0,
            overlap_time: Duration::ZERO,
            frames: 0,
            drawn: 0,
            laid_out: 0,
            frame_time: Duration::ZERO,
        }
    }
}

fn intersects(a: &RECT, b: &RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

fn cursor() -> POINT {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    p
}

fn refresh_period() -> f32 {
    use windows::Win32::Graphics::Dwm::{DWM_TIMING_INFO, DwmGetCompositionTimingInfo};
    let mut t = DWM_TIMING_INFO { cbSize: size_of::<DWM_TIMING_INFO>() as u32, ..Default::default() };
    let ok = unsafe { DwmGetCompositionTimingInfo(HWND::default(), &mut t).is_ok() };
    let (n, d) = (t.rateRefresh.uiNumerator, t.rateRefresh.uiDenominator);
    if ok && n > 0 && d > 0 { (d as f32 / n as f32).clamp(0.002, 0.05) } else { 1.0 / 60.0 }
}

impl App {
    pub fn new(cfg: Config, safe: bool, started: Instant) -> Result<Self, String> {
        window::register_classes();
        let control = window::create_control_window().map_err(|e| format!("control window: {}", e.message()))?;
        worker::set_target(control);
        let worker = Worker::new();

        // The list of applications takes longest, so it starts before the graphics device.
        worker.scan(|| worker::post(Message::Apps(apps::list())));

        let gpu = Gpu::new()?;
        gpu.device.set_device_lost_callback(|reason, text| {
            if reason != wgpu::DeviceLostReason::Destroyed {
                worker::post(Message::DeviceLost(text));
            }
        });
        log::info(format!("graphics ready after {:?}, private {} MB", started.elapsed(), system::memory().0 >> 20));
        let mut text = TextEngine::new(&gpu).map_err(|e| format!("text: {}", e.message()))?;
        text.set_typeface(cfg.typeface);
        log::info(format!("typeface: {}", text.typeface()));
        let icons = IconStore::new(&gpu);
        let light = system::windows_is_light();
        let theme = Theme::resolve(&cfg, light);
        let (date, time) = system::clock();
        let mut sys = Sys {
            date,
            time,
            windows_light: light,
            battery: system::battery(),
            installed: lifecycle::is_installed(),
            gpu_name: gpu.adapter.get_info().name,
            typeface: text.typeface().to_owned(),
            focus: cfg.attention.focus,
            lively: true,
            notices_allowed: true,
            standalone: crate::shell_mode::standalone(),
            edition: system::edition(),
            workspaces: crate::config::workspaces::load(),
            ..Default::default()
        };
        sys.tasks.refresh();
        let front = tasks::foreground();
        if tasks::is_app_window(front) {
            sys.tasks.foreground = front.0 as isize;
        }
        sys.language = system::keyboard_language(front);
        let now = Instant::now();
        let mut app = Self {
            control,
            cfg,
            sys,
            kit: Kit { gpu, text, icons, theme, missing: Vec::new(), start: now },
            worker,
            hooks: tasks::Hooks::new(control),
            audio_watch: audio::Watcher::new()
                .map_err(|e| log::warn(format!("audio notifications: {}", e.message())))
                .ok(),
            host: None,
            win_key: None,
            pressed: None,
            awaited: Vec::new(),
            silencing: false,
            screens: Vec::new(),
            surfaces: Vec::new(),
            timers: Timers::default(),
            appbars: Vec::new(),
            sentinel: Some(shell::AppBar::register(control)),
            pace: Pace::Lively,
            playing: None,
            excused: None,
            gave_way: false,
            missed: Vec::new(),
            requested: HashSet::new(),
            previous: HWND::default(),
            chord: Vec::new(),
            overlap_dirty: true,
            dragging: false,
            period: refresh_period(),
            last_frame: now - Duration::from_secs(1),
            wall_due: now,
            unlocked: true,
            screen_on: true,
            volume_hold: now - Duration::from_secs(10),
            expected_output: None,
            audio_known: false,
            audio_pending: false,
            apps_at: None,
            recording: false,
            low_battery_told: false,
            safe,
            quit: false,
            next_message: 0,
            load_at: now - Duration::from_secs(10),
            weather_at: None,
            file_query: String::new(),
            work: Work::new(),
            test_pointer: POINT { x: -1, y: -1 },
        };
        app.hooks.follow(front);
        if app.sys.standalone {
            shell::act_as_shell();
        }
        app.build();
        log::info(format!("desktop visible after {:?}", started.elapsed()));

        if app.takes_taskbar() {
            app.hide_taskbar();
        }
        app.register_shortcuts();
        app.query_audio();
        app.query_system();
        app.query_bin();
        app.query_notices();
        app.query_quiet();
        app.worker.scan(devices::watch);
        app.keep_tray();
        app.keep_key();
        app.keep_quiet();
        app.timers.set(Due::Clock, system::milliseconds_to_next_minute() as u64);
        app.timers.set(Due::Stable, 15_000);
        if safe {
            app.toast(
                glyph::WARNING,
                "Started in safe mode",
                "The last two starts failed. Taskbar and live glass are untouched.",
                Some(Action::Settings(settings::PAGE_STARTUP)),
            );
        }
        Ok(app)
    }

    // ------------------------------------------------------------------------------ main loop

    pub fn run(&mut self) {
        while !self.quit {
            self.work.rounds += 1;
            self.pump();
            while let Some((h, e)) = window::next_event() {
                self.event(h, e);
            }
            for due in self.timers.take_due() {
                self.due(due);
            }
            if self.quit {
                break;
            }
            if self.unlocked && self.screen_on && std::mem::take(&mut self.overlap_dirty) {
                let t = Instant::now();
                self.check_overlap();
                self.work.overlap_checks += 1;
                self.work.overlap_time += t.elapsed();
            }
            if self.pace == Pace::Asleep {
                self.sleep(self.timers.next());
                continue;
            }
            let tick = self.tick_surfaces();
            let fading = self.screens.iter().any(|s| s.fading());
            let busy = fading || self.surfaces.iter().any(|s| s.wants_frame());
            let wall = self.wallpaper_due();
            if busy {
                let limit = match self.cfg.performance.max_fps {
                    0 => self.period * 0.7,
                    n => (1.0 / n as f32 - self.period * 0.5).max(self.period * 0.7),
                };
                if self.last_frame.elapsed().as_secs_f32() < limit {
                    // Paced by the compositor, so every frame lands on its own refresh.
                    unsafe {
                        DCompositionWaitForCompositorClock(None, 40);
                    }
                    continue;
                }
                self.last_frame = Instant::now();
                if fading || wall.is_some_and(|w| w <= self.last_frame) {
                    self.wallpaper_frame();
                }
                let t = Instant::now();
                self.frame();
                if self.kit.gpu.newborn.replace(false) && self.kit.gpu.warm.is_some() {
                    self.timers.ensure(Due::Warm, 450);
                }
                self.work.frames += 1;
                self.work.frame_time += t.elapsed();
            } else if wall.is_some_and(|w| w <= Instant::now()) {
                self.wallpaper_frame();
            } else {
                let next = [self.timers.next(), wall, tick].into_iter().flatten().min();
                self.sleep(next);
            }
        }
    }

    fn pump(&mut self) {
        unsafe {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                if m.message == WM_QUIT {
                    self.quit = true;
                }
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
    }

    /// Blocks until something happens or the next deadline arrives. No wake-ups in between.
    fn sleep(&mut self, until: Option<Instant>) {
        self.timers.wait(until);
    }

    /// Wakes surfaces with clocks and progress bars. Returns when the next one wants a frame.
    fn tick_surfaces(&mut self) -> Option<Instant> {
        let now = Instant::now();
        let mut next: Option<Instant> = None;
        for s in &mut self.surfaces {
            // Widgets on the desktop rest while windows cover them.
            if s.kind() == Kind::Board && self.screens[s.screen].covered {
                continue;
            }
            match s.next_tick() {
                Some(t) if t <= now => s.tick(),
                Some(t) => next = Some(next.map_or(t, |n| n.min(t))),
                None => {}
            }
        }
        next
    }

    fn wallpaper_due(&self) -> Option<Instant> {
        let on = !self.safe
            && self.pace == Pace::Lively
            && self.screens.iter().any(|s| s.animates(&self.cfg.wallpaper, self.cfg.motion));
        on.then_some(self.wall_due)
    }

    fn wallpaper_frame(&mut self) {
        let step = Duration::from_secs_f32(1.0 / self.cfg.performance.wallpaper_fps as f32);
        let now = Instant::now();
        self.wall_due = if now > self.wall_due + step * 4 { now + step } else { self.wall_due + step };
        for i in 0..self.screens.len() {
            let s = &mut self.screens[i];
            if !s.fading() && !s.animates(&self.cfg.wallpaper, self.cfg.motion) {
                continue;
            }
            if s.tick(&self.kit.gpu, &self.cfg.wallpaper, self.cfg.motion) {
                for f in self.surfaces.iter_mut().filter(|f| f.screen == i && !f.overlapped) {
                    f.backdrop_dirty = true;
                }
            }
        }
    }

    fn frame(&mut self) {
        for s in &mut self.screens {
            if let Some(c) = &mut s.capture {
                c.sync(&self.kit.gpu);
            }
        }
        let curious = self.surfaces.iter().any(|s| s.wants_frame() && s.ui.wants_load);
        if curious && self.load_at.elapsed() > Duration::from_millis(1500) {
            self.load_at = Instant::now();
            self.sys.load = self.sys.load.next();
        }
        let mut done: Vec<(HWND, Vec<Action>)> = Vec::new();
        for s in self.surfaces.iter_mut().filter(|s| s.wants_frame()) {
            let mut out = Vec::new();
            self.work.drawn += 1;
            self.work.laid_out += s.dirty as u32;
            s.frame(&mut self.kit, &self.cfg, &self.sys, &self.screens[s.screen], self.period, &mut out);
            if !out.is_empty() {
                done.push((s.pair.input, out));
            }
        }
        // The dock swells all the time under the pointer, but never to where no window was before.
        let moved = self
            .surfaces
            .iter_mut()
            .filter(|s| s.kind() != Kind::Dock)
            .fold(false, |m, s| m | std::mem::take(&mut s.shifted));
        if moved {
            self.timers.ensure(Due::Overlap, 16);
        }
        self.retire_docks();
        if self.kit.text.end_frame() {
            self.redraw();
        }
        self.request_icons();
        self.sweep();
        for (from, actions) in done {
            self.perform(actions, from);
        }
    }

    /// Drops surfaces that have finished closing.
    fn sweep(&mut self) {
        let before = self.surfaces.len();
        let searching = self.surfaces.iter().any(|s| s.kind() == Kind::Launcher);
        self.surfaces.retain(|s| {
            let empty = matches!(&s.comp, Component::Toast(t) if t.list.is_empty());
            !s.gone() && !empty
        });
        if self.surfaces.len() != before {
            self.overlap_dirty = true;
            // Returns the textures of the closed surface to the driver now instead of with the next frame.
            let _ = self.kit.gpu.device.poll(wgpu::PollType::Poll);
            self.timers.set(Due::Trim, 400);
            if searching && !self.surfaces.iter().any(|s| s.kind() == Kind::Launcher) {
                self.sys.files = Default::default();
                self.worker.call(files::release);
            }
            for i in 0..self.screens.len() {
                self.sync_edges(i);
            }
        }
    }

    fn redraw(&mut self) {
        for s in &mut self.surfaces {
            s.dirty = true;
        }
    }

    fn redraw_bars(&mut self) {
        const LIVE: [Kind; 7] =
            [Kind::MenuBar, Kind::Dock, Kind::ControlCentre, Kind::Device, Kind::PullDown, Kind::Centre, Kind::Board];
        for s in self.surfaces.iter_mut().filter(|s| LIVE.contains(&s.kind())) {
            s.dirty = true;
        }
    }

    fn save(&mut self) {
        if let Err(e) = self.cfg.save() {
            log::error(format!("settings were not saved: {e}"));
            self.toast(glyph::WARNING, "Settings were not saved", e, None);
        }
    }

    /// Orderly end: everything on screen goes, the taskbar returns, settings are on disk.
    pub fn shutdown(&mut self) {
        self.unregister_shortcuts();
        lifecycle::restore();
        self.appbars.clear();
        self.sentinel = None;
        self.surfaces.clear();
        self.screens.clear();
        if let Err(e) = self.cfg.save() {
            log::error(format!("settings were not saved: {e}"));
        }
        self.audio_watch = None;
        self.host = None;
        self.win_key = None;
        media::shutdown();
        radios::shutdown();
        wifi::shutdown();
        devices::shutdown();
        quiet::shutdown();
        notices::shutdown();
        lifecycle::mark_stable();
        log::info("ended normally");
    }
}
