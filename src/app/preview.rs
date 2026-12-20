//! Renders components into pictures through the same code that draws them on screen. For development:
//! looks can be checked without opening a window, at any size and scale.
//!
//! `--preview <dir> [--size 1600x1000] [--scale 1] [--only name] [--live-data]`

use super::surface::{Component, Kit, composite, icon_pixels, paint_picture, scene_pixels};
use crate::components::pages::Page;
use crate::components::*;
use crate::config::settings::*;
use crate::platform::{
    apps, audio, brightness, calendar, devices, media, notices, radios, system, tasks, weather, wifi,
};
use crate::renderer::draw::{DrawList, Rect};
use crate::renderer::gpu::{Gpu, SURFACE_FORMAT};
use crate::renderer::icons::IconStore;
use crate::renderer::surface::{Atlases, Globals, Painter, Source};
use crate::renderer::text::TextEngine;
use crate::renderer::wallpaper::Wallpaper as WallTexture;
use crate::themes::{LIGHT, Theme};
use crate::ui::{Ui, UiState, glyph};
use crate::utils::image::save_png;
use std::path::Path;
use std::time::Instant;

/// A component, the rectangle it opens at, the pointer, and what has been typed.
type Part<'a> = (Component, Option<(Rect, bool)>, Option<(f32, f32)>, &'a str);

struct Stage {
    kit: Kit,
    wall: WallTexture,
    canvas: Vec<u8>,
    size: (u32, u32),
    scale: f32,
}

impl Stage {
    fn begin(&mut self, cfg: &Config) -> Result<(), String> {
        self.kit.theme = Theme::resolve(cfg, cfg.appearance == Appearance::Light);
        self.wall.render(&self.kit.gpu, cfg.wallpaper.scene, cfg.wallpaper.tone, 0.0, 0.0);
        self.canvas = self.kit.gpu.read_texture(&self.wall.texture)?;
        Ok(())
    }

    /// Draws a component at rest, with the pointer at `pointer` in logical pixels of the monitor.
    fn add(
        &mut self,
        cfg: &Config,
        sys: &Sys,
        mut comp: Component,
        near: Option<(Rect, bool)>,
        pointer: Option<(f32, f32)>,
        typed: &str,
    ) -> Result<(), String> {
        let cx = Context { cfg, sys };
        let place = comp.place(&mut self.kit.text, &cx, self.size, self.scale, near);
        let px = |v: f32| (v * self.scale).ceil() as u32;
        let (w, h) = (px(place.rect.w), px(place.rect.h));
        let origin = ((place.rect.x * self.scale).round() as i32, (place.rect.y * self.scale).round() as i32);
        let logical = (w as f32 / self.scale, h as f32 / self.scale);
        let mut state = UiState::default();
        let mut dl = DrawList::new(self.scale);
        if let Some(p) = pointer {
            state.input.pos = (p.0 - origin.0 as f32 / self.scale, p.1 - origin.1 as f32 / self.scale);
            state.input.inside = true;
        }
        state.input.text = typed.to_owned();
        // Long enough for every spring to settle and for icons to be there.
        for _ in 0..90 {
            dl.reset(self.scale);
            let kit = &mut self.kit;
            kit.text.scale = self.scale;
            let mut ui = Ui::new(
                &mut dl,
                &mut kit.text,
                &mut kit.icons,
                &mut state,
                &kit.theme,
                1.0 / 30.0,
                cfg.motion,
                &mut kit.missing,
            );
            comp.draw(&mut ui, &cx, logical, false, &mut Vec::new());
            ui.finish();
            for (key, path) in std::mem::take(&mut kit.missing) {
                let px = match path.strip_prefix("scene:") {
                    Some(s) => scene_pixels(&kit.gpu, s).or_else(|| icon_pixels(&path)),
                    None => icon_pixels(&path),
                };
                if let Some(px) = px {
                    kit.icons.insert(key, &px);
                }
            }
        }
        let mut globals = Globals {
            size: [0.0; 2],
            scale: self.scale,
            time: 0.0,
            xform: [0.0, 0.0, 1.0, 1.0],
            backdrop: [0.0; 4],
            light: [LIGHT[0], LIGHT[1], state.input.pos.0 * self.scale, state.input.pos.1 * self.scale],
            misc: [pointer.is_some() as u32 as f32, 1.0, 0.0, self.kit.theme.text_contrast],
            materials: self.kit.theme.materials,
        };
        let size = (self.size.0 as f32, self.size.1 as f32);
        let source = Source::whole(&self.wall.view, size, (origin.0 as f32, origin.1 as f32), 1);
        let px = paint_picture(&self.kit, &dl, (w, h), &mut globals, &source)?;
        self.kit.text.end_frame();
        composite(&mut self.canvas, self.size, &px, (w, h), origin);
        Ok(())
    }

    fn save(&self, dir: &Path, name: &str) -> Result<(), String> {
        let file = dir.join(format!("{name}.png"));
        save_png(&file, self.size.0, self.size.1, &self.canvas).map_err(|e| e.message())?;
        println!("{}", file.display());
        Ok(())
    }
}

/// Invented data for pictures that may be published. Nothing of it reaches the running program.
fn example(sys: &mut Sys) {
    let output = |id: &str, name: &str, device: &str, current, headphones| audio::Endpoint {
        id: id.into(),
        name: name.into(),
        device: device.into(),
        picture: None,
        bluetooth: headphones,
        headphones,
        current,
        ready: true,
    };
    sys.audio = audio::State {
        outputs: vec![
            output("1", "Speakers", "Desk speakers", false, false),
            output("2", "Headphones", "Studio Buds", true, true),
        ],
        inputs: vec![
            output("3", "Microphone", "Desk microphone", true, false),
            audio::Endpoint { ready: false, ..output("4", "Headset", "Old Headset", false, true) },
        ],
        volume: 0.62,
        muted: false,
        gain: 0.8,
        mic_muted: false,
    };
    let device = |id: &str, name: &str, sort, connected, battery| devices::Device {
        id: id.into(),
        name: name.into(),
        connected,
        battery,
        audio: sort == devices::Sort::Headphones,
        sort,
        ..Default::default()
    };
    use devices::Sort;
    sys.devices = vec![
        device("1", "Studio Buds", Sort::Headphones, true, Some(84)),
        device("2", "Travel Mouse", Sort::Mouse, true, Some(37)),
        device("3", "Desk Keyboard", Sort::Keyboard, true, None),
        device("4", "Game Pad", Sort::Controller, false, None),
    ];
    let network = |name: &str, signal, security, known: bool, connected| wifi::Network {
        ssid: name.as_bytes().to_vec(),
        name: name.into(),
        signal,
        security,
        profile: if known { name.into() } else { String::new() },
        connected,
        refused: None,
    };
    sys.wifi = wifi::State {
        access: wifi::Access::Ready,
        adapter: "Example Wi-Fi Adapter".into(),
        networks: vec![
            network("Home", 92, wifi::Security::Wpa3, true, true),
            network("Workshop", 64, wifi::Security::Wpa2, true, false),
            network("Neighbours", 58, wifi::Security::Wpa2, false, false),
            network("Library", 41, wifi::Security::Open, false, false),
            network("Campus", 22, wifi::Security::Enterprise, false, false),
        ],
        speed: Some((866, 866)),
        ..Default::default()
    };
    sys.radios = radios::State {
        wifi: Some(true),
        bluetooth: Some(true),
        link: radios::Link::Wifi,
        network: "Home".into(),
        bars: 4,
        online: true,
    };
    let today = calendar::Day::today();
    let entry = |day: u32, time: &str, title: &str| calendar::Appointment {
        title: title.into(),
        place: String::new(),
        day: calendar::Day { day: day.clamp(1, 28), ..today },
        time: time.into(),
    };
    sys.appointments = vec![
        entry(today.day, "10:30", "Design review"),
        entry(today.day, "15:00", "Call with Sam"),
        entry(today.day.saturating_sub(5), "", "Holiday"),
        entry(today.day + 3, "09:00", "Dentist"),
    ];
    let now = calendar::now_ticks();
    let note = |id: u32, app: &str, app_id: &str, title: &str, body: &str, min: i64| notices::Notice {
        id,
        app: app.into(),
        app_id: app_id.into(),
        title: title.into(),
        body: body.into(),
        at: now - min * 600_000_000,
    };
    let photos = "Microsoft.Windows.Photos_8wekyb3d8bbwe!App";
    sys.notices = vec![
        note(1, "Photos", photos, "Import finished", "214 pictures were copied from the camera to Pictures.", 4),
        note(2, "Photos", photos, "New memory", "A week by the sea", 50),
        note(
            3,
            "Microsoft Store",
            "Microsoft.WindowsStore_8wekyb3d8bbwe!App",
            "Updates installed",
            "Paint and Notepad are up to date.",
            130,
        ),
    ];
    sys.messages = vec![centre::Message {
        id: 1,
        symbol: glyph::HEADPHONES,
        title: "Sound plays on Headphones".into(),
        body: "Studio Buds".into(),
        at: now - 9 * 600_000_000,
        action: None,
        buttons: vec![("Switch back".into(), Action::Dismiss)],
    }];
    sys.history = vec![note(9, "Photos", photos, "Album shared", "Summer walk", 400)];
    sys.media = Some(media::NowPlaying {
        title: "Slow Light".into(),
        artist: "The Example Band".into(),
        album: "First Record".into(),
        playing: true,
        has_art: true,
        tones: [[0.78, 0.32, 0.20], [0.16, 0.20, 0.52]],
        position: 74.0,
        length: 213.0,
        rate: 0.0,
        read: Instant::now(),
        can_skip: true,
        can_return: true,
        can_seek: true,
    });
    sys.weather = Some(weather::Weather {
        place: "Greenwich".into(),
        temperature: 11.0,
        high: 13.0,
        low: 6.0,
        rain: 35,
        code: 2,
        day: true,
        hours: vec![(15, 11.0, 2), (16, 11.0, 3), (17, 10.0, 61), (18, 9.0, 61), (19, 8.0, 2), (20, 8.0, 0)],
    });
    sys.load = system::Load {
        cpu: 0.18,
        memory: 0.46,
        memory_used: 7.3,
        memory_total: 16.0,
        disk_free: 212.0,
        disk_total: 476.0,
        ..Default::default()
    };
    let window = |hwnd: isize, app: &str, minimised: bool| tasks::AppWindow {
        hwnd,
        title: "Window".into(),
        app: app.into(),
        exe: String::new(),
        minimised,
    };
    sys.tasks.windows = vec![
        window(1, "Microsoft.Windows.Explorer", false),
        window(2, "Microsoft.Windows.Explorer", false),
        window(3, photos, false),
        window(4, "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App", true),
        window(5, "Microsoft.Paint_8wekyb3d8bbwe!App", false),
    ];
    sys.tasks.foreground = 3;
    sys.groups = vec![vec![3, 5]];
    sys.notices_allowed = true;
    (sys.silenced, sys.edition) = (Some(false), "Pro".into());
    let desk = |n: u128, current| crate::platform::desks::Desk {
        id: windows::core::GUID::from_u128(n),
        name: format!("Desktop {n}"),
        current,
    };
    sys.desks = vec![desk(1, true), desk(2, false)];
    let space = |name: &str, apps: &[&str]| crate::config::workspaces::Workspace {
        name: name.into(),
        windows: apps
            .iter()
            .map(|a| crate::config::workspaces::Place { launch: a.to_string(), ..Default::default() })
            .collect(),
    };
    let notepad = "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App";
    let paint = "Microsoft.Paint_8wekyb3d8bbwe!App";
    sys.workspaces = vec![
        space("Writing", &[notepad, "Microsoft.Windows.Explorer"]),
        space("Pictures", &[photos, paint, "Microsoft.Windows.Explorer"]),
    ];
    sys.workspace = Some(0);
    sys.battery = Some(system::Battery { percent: 78, charging: false });
    let display = |monitor, name: &str, level| brightness::Display {
        monitor,
        name: name.into(),
        built_in: false,
        level,
        method: None,
    };
    sys.displays = vec![display(1, "Display 1", Some(0.7))];
}

/// A cover for the example track: one of our own wallpapers.
fn example_cover(gpu: &Gpu) -> crate::renderer::icons::IconPixels {
    scene_pixels(gpu, "Current:Copper:20").or_else(|| scene_pixels(gpu, "Folds:Silver:20")).expect("a generated scene")
}

pub fn run(args: &[String]) -> Result<(), String> {
    let value = |n: &str| args.iter().position(|a| a == n).and_then(|i| args.get(i + 1)).cloned();
    let dir = args.first().ok_or("a folder is missing")?;
    let dir = Path::new(dir);
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let size = value("--size").unwrap_or("1600x1000".into());
    let (w, h) =
        size.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))).ok_or("size is <w>x<h>")?;
    let scale = value("--scale").and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let only = value("--only");

    let gpu = Gpu::new()?;
    let text = TextEngine::new(&gpu).map_err(|e| e.message())?;
    let mut icons = IconStore::new(&gpu);
    icons.insert(media::ART_KEY, &example_cover(&gpu));
    let typeface = text.typeface().to_owned();
    let wall = WallTexture::new(&gpu, w, h);
    let mut cfg = Config::default();
    let theme = Theme::resolve(&cfg, false);
    let gpu_name = gpu.adapter.get_info().name;
    let mut stage = Stage {
        kit: Kit { gpu, text, icons, theme, missing: Vec::new(), start: Instant::now() },
        wall,
        canvas: Vec::new(),
        size: (w, h),
        scale,
    };

    let (date, time) = system::clock();
    let mut sys =
        Sys { date, time, gpu_name, language: "EN".into(), memory: system::memory(), typeface, ..Default::default() };
    sys.index = apps::Index::new(apps::list());
    if args.iter().any(|a| a == "--live-data") {
        sys.tasks.refresh();
        sys.audio = audio::query();
        sys.media = media::query();
        sys.radios = radios::query();
        sys.devices = devices::query();
        sys.displays = brightness::query();
        sys.wifi = wifi::query();
        sys.battery = system::battery();
    } else {
        example(&mut sys);
    }
    // Pictures for the documentation show applications every Windows has, not those of this computer.
    const NEUTRAL: [&str; 8] = [
        "Microsoft.Windows.Explorer",
        "Microsoft.WindowsStore_8wekyb3d8bbwe!App",
        "Microsoft.Windows.Photos_8wekyb3d8bbwe!App",
        "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
        "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App",
        "Microsoft.Paint_8wekyb3d8bbwe!App",
        "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App",
        "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel",
    ];
    cfg.dock.pinned = Some(if args.iter().any(|a| a == "--live-data") {
        super::messages::first_pins(&sys)
    } else {
        NEUTRAL.iter().filter(|id| sys.index.by_id(id).is_some()).map(|id| id.to_string()).collect()
    });

    let shot = |stage: &mut Stage, cfg: &Config, name: &str, parts: Vec<Part>| {
        if only.as_ref().is_some_and(|o| !name.contains(o.as_str())) {
            return Ok(());
        }
        stage.begin(cfg)?;
        for (comp, near, pointer, typed) in parts {
            stage.add(cfg, &sys, comp, near, pointer, typed)?;
        }
        stage.save(dir, name)
    };

    if only.as_deref() == Some("materials") {
        return materials(&mut stage, dir);
    }
    let (lw, lh) = (w as f32 / scale, h as f32 / scale);
    for (theme, appearance, tag) in [
        (ThemeId::Obsidian, Appearance::Dark, "obsidian"),
        (ThemeId::Tide, Appearance::Dark, "tide"),
        (ThemeId::Obsidian, Appearance::Light, "obsidian-light"),
        (ThemeId::Tide, Appearance::Light, "tide-light"),
    ] {
        cfg.apply_theme(theme);
        cfg.appearance = appearance;
        let bars = || vec![(Component::Dock(Default::default()), None, None, "")];
        let with = |c: Component, near, p, t| {
            let mut v = bars();
            v.push((c, near, p, t));
            v
        };
        shot(&mut stage, &cfg, &format!("{tag}-desktop"), bars())?;
        let mut fixed = cfg.clone();
        fixed.menu_bar = true;
        let mut both = bars();
        both.insert(0, (Component::MenuBar(Default::default()), None, None, ""));
        shot(&mut stage, &fixed, &format!("{tag}-menubar"), both)?;
        let hover = vec![(Component::Dock(Default::default()), None, Some((lw * 0.5 - 60.0, lh - 40.0)), "")];
        shot(&mut stage, &cfg, &format!("{tag}-dock-hover"), hover)?;
        shot(
            &mut stage,
            &cfg,
            &format!("{tag}-control"),
            with(Component::ControlCentre(Default::default()), None, None, ""),
        )?;
        for (page, name) in [(Page::Wifi, "wifi"), (Page::Bluetooth, "bluetooth"), (Page::Sound, "sound")] {
            let st = pages::State::at(page);
            shot(&mut stage, &cfg, &format!("{tag}-page-{name}"), with(Component::ControlCentre(st), None, None, ""))?;
        }
        shot(
            &mut stage,
            &cfg,
            &format!("{tag}-launcher"),
            with(Component::Launcher(Default::default()), None, None, ""),
        )?;
        let mut grid = launcher::State::default();
        grid.all = true;
        shot(&mut stage, &cfg, &format!("{tag}-apps"), with(Component::Launcher(grid), None, None, ""))?;
        shot(
            &mut stage,
            &cfg,
            &format!("{tag}-search"),
            with(Component::Launcher(Default::default()), None, None, "s"),
        )?;
        shot(&mut stage, &cfg, &format!("{tag}-device"), with(Component::Device(Default::default()), None, None, ""))?;
        let arrived = device_panel::State { arrived: Some("2".into()) };
        shot(&mut stage, &cfg, &format!("{tag}-arrived"), with(Component::Device(arrived), None, None, ""))?;
        let items = vec![
            MenuItem::new("Holiday pictures", Action::Dismiss).icon(glyph::FOLDER),
            MenuItem::new("New window", Action::Dismiss).hint("Shift+Click"),
            MenuItem::separator(),
            MenuItem::new("Keep in dock", Action::Dismiss).checked(true),
            MenuItem::new("Close window", Action::Dismiss).enabled(false),
        ];
        let at = (Rect::new(lw * 0.5 - 30.0, lh - 70.0, 50.0, 50.0), true);
        shot(
            &mut stage,
            &cfg,
            &format!("{tag}-menu"),
            with(Component::Menu(menu::State::new(items)), Some(at), Some((lw * 0.5, lh - 150.0)), ""),
        )?;
        let pulled = |open| Component::PullDown(pull_down::State::new(open));
        let alone = |c, p| vec![(Component::Dock(Default::default()), None, None, ""), (c, None, p, "")];
        shot(&mut stage, &cfg, &format!("{tag}-bar"), alone(pulled(false), None))?;
        shot(&mut stage, &cfg, &format!("{tag}-pulldown"), alone(pulled(true), None))?;
        shot(&mut stage, &cfg, &format!("{tag}-centre"), alone(Component::Centre(Default::default()), None))?;
        shot(&mut stage, &cfg, &format!("{tag}-groups"), alone(Component::Groups(Default::default()), None))?;
        let mut all = cfg.clone();
        all.widgets.order = Widget::ALL.to_vec();
        shot(&mut stage, &all, &format!("{tag}-board"), alone(Component::Board, None))?;
        let mut toast = notifications::State::default();
        toast.push(&sys.messages[0]);
        toast.push(&centre::Message {
            symbol: glyph::WARNING,
            title: "Battery is low".into(),
            body: "12 % left. Connect the charger soon.".into(),
            buttons: Vec::new(),
            ..sys.messages[0].clone()
        });
        shot(&mut stage, &cfg, &format!("{tag}-toast"), with(Component::Toast(toast), None, None, ""))?;
        for page in 0..settings::PAGE_ABOUT + 1 {
            shot(
                &mut stage,
                &cfg,
                &format!("{tag}-settings{page}"),
                with(Component::Settings(settings::State::at(page)), None, None, ""),
            )?;
        }
    }
    Ok(())
}

/// Every material over black, over a colourful picture and over text, side by side.
fn materials(stage: &mut Stage, dir: &Path) -> Result<(), String> {
    use crate::renderer::materials::Glass;
    let (w, h) = stage.size;
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let u = x as f32 / w as f32 * 3.0;
            let v = y as f32 / h as f32;
            let c = match u as u32 {
                0 => [0.012, 0.012, 0.015],
                1 => {
                    let t = u.fract();
                    let a = ((t * 7.0 + (v * 9.0).sin()).sin() * 0.5 + 0.5).powi(2);
                    let b = ((v * 11.0 + (t * 6.0).cos() * 1.4).sin() * 0.5 + 0.5).powi(2);
                    [0.12 + 0.85 * a, 0.18 + 0.45 * b, 0.32 + 0.6 * (1.0 - a) * b]
                }
                _ => {
                    let line = (y % 22) < 12 && (x / 5 * 7 + y / 22 * 13) % 11 < 7 && x % w > w * 2 / 3 + 12;
                    if line { [0.16, 0.17, 0.2] } else { [0.97, 0.97, 0.98] }
                }
            };
            let i = ((y * w + x) * 4) as usize;
            for k in 0..3 {
                px[i + k] = (c[k] * 255.0) as u8;
            }
            px[i + 3] = 255;
        }
    }
    let logical = (w as f32 / stage.scale, h as f32 / stage.scale);
    for (theme, light, tag) in [
        (ThemeId::Obsidian, false, "obsidian"),
        (ThemeId::Tide, false, "tide"),
        (ThemeId::Obsidian, true, "obsidian-light"),
    ] {
        let cfg = Config {
            theme,
            appearance: if light { Appearance::Light } else { Appearance::Dark },
            ..Default::default()
        };
        stage.kit.theme = Theme::resolve(&cfg, light);
        stage.wall.upload(&stage.kit.gpu, &px);
        stage.canvas = px.clone();
        let mut dl = DrawList::new(stage.scale);
        let mut state = UiState::default();
        let mut missing = Vec::new();
        let kit = &mut stage.kit;
        kit.text.scale = stage.scale;
        let mut ui =
            Ui::new(&mut dl, &mut kit.text, &mut kit.icons, &mut state, &kit.theme, 0.0, Motion::Off, &mut missing);
        let col = logical.0 / 3.0;
        for i in 0..3 {
            let x = col * i as f32 + 24.0;
            let wide = col - 48.0;
            ui.slab(Rect::new(x, 24.0, wide, 78.0), 24.0, Glass::Dock, [0.0; 4], 1.0);
            ui.slab(Rect::new(x, 130.0, wide * 0.62, 200.0), 30.0, Glass::Panel, [0.0; 4], 1.0);
            ui.slab(Rect::new(x + wide * 0.66, 130.0, wide * 0.34, 64.0), 32.0, Glass::Tile, [0.0; 4], 1.0);
            ui.slab(Rect::new(x + wide * 0.66, 206.0, 60.0, 60.0), 30.0, Glass::Tile, [0.0; 4], 1.0);
            ui.slab(Rect::new(x + wide * 0.66 + 70.0, 206.0, 60.0, 60.0), 30.0, Glass::Lens, [0.0; 4], 1.0);
            ui.slab(Rect::new(x + wide * 0.66, 280.0, 64.0, 34.0), 17.0, Glass::Lens, [0.0; 4], 1.0);
            ui.slab(Rect::new(x + wide * 0.66 + 74.0, 280.0, 50.0, 50.0), 25.0, Glass::Lit, [0.0; 4], 1.0);
            ui.slab(Rect::new(x, 352.0, wide * 0.62, 72.0), 22.0, Glass::Thin, [0.0; 4], 1.0);
            let [a, b] = ui.th.liquid;
            ui.dl.liquid(Rect::new(x, 446.0, wide, 130.0), 34.0, a, b, 1.0);
            let (t, t2) = (ui.th.text, ui.th.text2);
            let style = crate::renderer::text::Style::text;
            ui.label("Panel heading", x + 22.0, 152.0, 200.0, style(17.0, 600), t);
            ui.label("Body text that has to stay readable", x + 22.0, 180.0, wide * 0.5, style(13.0, 400), t2);
            ui.label("Notification", x + 22.0, 370.0, 200.0, style(13.5, 600), t);
            ui.label("Secondary glass, thinner", x + 22.0, 390.0, 200.0, style(12.0, 400), t2);
            ui.label("Liquid", x + 28.0, 466.0, 200.0, style(22.0, 600), t);
        }
        ui.finish();
        let mut globals = Globals {
            size: [0.0; 2],
            scale: stage.scale,
            time: 0.0,
            xform: [0.0, 0.0, 1.0, 1.0],
            backdrop: [0.0; 4],
            light: [LIGHT[0], LIGHT[1], 0.0, 0.0],
            misc: [0.0, 1.0, 0.7, stage.kit.theme.text_contrast],
            materials: stage.kit.theme.materials,
        };
        let source = Source::whole(&stage.wall.view, (w as f32, h as f32), (0.0, 0.0), 1);
        let out = paint_picture(&stage.kit, &dl, (w, h), &mut globals, &source)?;
        composite(&mut stage.canvas, stage.size, &out, (w, h), (0, 0));
        stage.save(dir, &format!("{tag}-materials"))?;
    }
    Ok(())
}

/// `--render-icon <file.ico>`: the mark on a plate of dark glass, in every size Windows asks for.
pub fn icon(args: &[String]) -> Result<(), String> {
    use crate::renderer::draw::{fade, rgb, rgba};
    use crate::renderer::materials::Glass;
    use crate::utils::image::shrink;
    const FINE: u32 = 4;
    let file = Path::new(args.first().ok_or("a file name is missing")?);
    let gpu = Gpu::new()?;
    let mut text = TextEngine::new(&gpu).map_err(|e| e.message())?;
    let mut icons = IconStore::new(&gpu);
    let cfg = Config::default();
    let theme = Theme::resolve(&cfg, false);
    let mut pictures = Vec::new();
    for size in [16u32, 20, 24, 32, 40, 48, 64, 128, 256] {
        let edge = size * FINE;
        // Everything is described on a field of 64 x 64, so the scale does the sizing.
        let scale = edge as f32 / 64.0;
        let wall = WallTexture::new(&gpu, edge, edge);
        wall.render_as(&gpu, Scene::Folds, Tone::Cobalt, 0.0, 0.0, [900.0, 900.0]);
        let mut dl = DrawList::new(scale);
        let mut state = UiState::default();
        let mut missing = Vec::new();
        let mut ui = Ui::new(&mut dl, &mut text, &mut icons, &mut state, &theme, 0.0, Motion::Off, &mut missing);
        let small = size <= 32;
        let r = Rect::new(0.0, 0.0, 64.0, 64.0).inset(if small { 1.0 } else { 3.0 });
        ui.dl.gradient(r, 15.0, rgb(0x3D8FE8), rgb(0x0B2A6B));
        if !small {
            ui.dl.glass(r, 15.0, Glass::Tile, [0.1, 0.3, 0.8, 0.25], 0.55);
        }
        ui.dl.border(r, 15.0, 1.2, rgba(0xFFFFFF, 0.75), rgba(0xFFFFFF, 0.10));
        menu_bar::mark(&mut ui, 32.0, 32.0, if small { 42.0 } else { 34.0 }, fade(rgb(0xFFFFFF), 0.98));
        ui.finish();
        let target = gpu.texture(
            edge,
            edge,
            1,
            SURFACE_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        let mut globals = Globals {
            size: [0.0; 2],
            scale,
            time: 0.0,
            xform: [0.0, 0.0, 1.0, 1.0],
            backdrop: [0.0; 4],
            light: [LIGHT[0], LIGHT[1], 0.0, 0.0],
            misc: [0.0, 1.0, 0.0, 1.0],
            materials: theme.materials,
        };
        let source = Source::whole(&wall.view, (edge as f32, edge as f32), (0.0, 0.0), size as u64);
        let mut painter = Painter::new(&gpu);
        let mut enc = gpu.device.create_command_encoder(&Default::default());
        let atlases = Atlases { glyphs: &text.view, icons: &icons.view };
        painter.prepare(&gpu, &mut enc, (edge, edge), &dl, &mut globals, &source, true, &atlases);
        painter.draw(&gpu, &mut enc, &target.create_view(&Default::default()), &dl);
        gpu.queue.submit([enc.finish()]);
        let mut px = shrink(&gpu.read_texture(&target)?, size as usize, FINE as usize);
        // Icon files want straight alpha.
        for p in px.as_chunks_mut::<4>().0.iter_mut().filter(|p| p[3] > 0) {
            for c in 0..3 {
                p[c] = (p[c] as u32 * 255 / p[3] as u32).min(255) as u8;
            }
        }
        pictures.push((size, px));
    }
    let (_, big) = pictures.last().unwrap();
    let mut rgba = big.clone();
    rgba.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
    let png = file.with_extension("png");
    save_png(&png, 256, 256, &rgba).map_err(|e| e.message())?;

    let mut head = vec![0u8, 0, 1, 0, pictures.len() as u8, 0];
    let mut body = Vec::new();
    for (size, px) in &pictures {
        let data = if *size == 256 { std::fs::read(&png).map_err(|e| e.to_string())? } else { icon_bitmap(*size, px) };
        let offset = 6 + 16 * pictures.len() + body.len();
        head.extend([*size as u8, *size as u8, 0, 0, 1, 0, 32, 0]);
        head.extend((data.len() as u32).to_le_bytes());
        head.extend((offset as u32).to_le_bytes());
        body.extend(data);
    }
    head.extend(body);
    std::fs::write(file, head).map_err(|e| e.to_string())
}

/// One picture of an icon file: a bitmap header, rows from the bottom up, and an empty mask.
fn icon_bitmap(size: u32, bgra: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for v in [40, size, size * 2, 1 | 32 << 16, 0, size * size * 4, 0, 0, 0, 0] {
        out.extend(u32::to_le_bytes(v));
    }
    for row in bgra.chunks_exact(size as usize * 4).rev() {
        out.extend(row);
    }
    out.extend(vec![0u8; (size.div_ceil(32) * 4 * size) as usize]);
    out
}
