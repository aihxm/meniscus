//! The pages about speed, Windows, startup, and Meniscus itself.

use super::form::scene_picture;
use super::*;

pub(super) fn performance(ui: &mut Ui, cx: &Context, f: &mut Form, out: &mut Vec<Action>) {
    let p = &cx.cfg.performance;
    f.boxed(ui, 96.0);
    let (text, second) = (ui.th.text, ui.th.text2);
    const GLASS: [GlassSource; 3] = [GlassSource::Live, GlassSource::Recordable, GlassSource::Wallpaper];
    let now = GLASS.iter().position(|g| *g == p.glass).unwrap_or(0);
    ui.label_mid("Glass", f.x + 16.0, f.y + 24.0, 100.0, NAME, text);
    let note = match p.glass {
        GlassSource::Live => "Shows what is behind it. Recordings do not contain Meniscus.",
        GlassSource::Recordable => "Shows the windows behind it, and recordings show the glass.",
        GlassSource::Wallpaper => "Shows the wallpaper only. Lightest on the computer.",
    };
    ui.label_right(note, f.x + f.w - 16.0, f.y + 24.0, 400.0, NOTE, second);
    let r = Rect::new(f.x + 16.0, f.y + 48.0, f.w - 32.0, 32.0);
    if let Some(i) = ui.segments(id("glass-mode"), r, &["Live Glass", "Capture-Compatible", "Wallpaper"], now) {
        out.push(edit(move |c| c.performance.glass = GLASS[i]));
    }
    f.y += 96.0;
    f.first = false;
    if p.glass != GlassSource::Wallpaper {
        f.group(ui, 2);
        const LIVE: [u32; 3] = [30, 60, 120];
        let now = LIVE.iter().position(|l| *l == p.live_fps).unwrap_or(1);
        let note = if cx.sys.live_glass {
            "Frames per second, working right now"
        } else {
            "Frames per second, only while something is behind it"
        };
        if let Some(i) = f.segments(ui, "Rate", note, &["30", "60", "120"], now, 168.0) {
            out.push(edit(move |c| c.performance.live_fps = LIVE[i]));
        }
        const DETAIL: [Detail; 3] = [Detail::Auto, Detail::Full, Detail::Half];
        let now = DETAIL.iter().position(|d| *d == p.live_detail).unwrap_or(0);
        if let Some(i) = f.segments(
            ui,
            "Resolution",
            "Half costs a quarter, frosted glass hides the difference",
            &["Auto", "Full", "Half"],
            now,
            168.0,
        ) {
            out.push(edit(move |c| c.performance.live_detail = DETAIL[i]));
        }
    }
    f.group(ui, 3);
    let now = match cx.cfg.motion {
        Motion::Full => 0,
        Motion::Reduced => 1,
        Motion::Off => 2,
    };
    if let Some(i) = f.segments(ui, "Animation", "Reduced keeps fades only", &["Full", "Reduced", "Off"], now, 216.0) {
        out.push(edit(move |c| c.motion = [Motion::Full, Motion::Reduced, Motion::Off][i]));
    }
    const LIMITS: [u32; 4] = [0, 120, 60, 30];
    let now = LIMITS.iter().position(|l| *l == p.max_fps).unwrap_or(0);
    if let Some(i) =
        f.segments(ui, "Frame limit", "Only while something moves", &["Display", "120", "60", "30"], now, 250.0)
    {
        out.push(edit(move |c| c.performance.max_fps = LIMITS[i]));
    }
    const WALL: [u32; 3] = [24, 30, 60];
    let now = WALL.iter().position(|l| *l == p.wallpaper_fps).unwrap_or(1);
    if let Some(i) = f.segments(ui, "Wallpaper rate", "Frames per second", &["24", "30", "60"], now, 168.0) {
        out.push(edit(move |c| c.performance.wallpaper_fps = WALL[i]));
    }
    f.group(ui, 2);
    let mb = |b: u64| b as f64 / 1_048_576.0;
    let (private, total, _) = cx.sys.memory;
    f.value(ui, "Memory", "Private and total working set", &format!("{:.0} MB · {:.0} MB", mb(private), mb(total)));
    f.value(ui, "Graphics", "", &cx.sys.gpu_name);
}

/// How deep Meniscus goes into Windows. Everything on this page can be taken back here.
pub(super) fn integration(ui: &mut Ui, cx: &Context, st: &mut State, f: &mut Form, out: &mut Vec<Action>) {
    f.group(ui, 2);
    if f.switch(
        ui,
        "Hide the Windows taskbar",
        "It returns when Meniscus quits, even after a crash",
        cx.cfg.replace_taskbar,
    ) {
        out.push(edit(|c| c.replace_taskbar = !c.replace_taskbar));
    }
    if f.switch(ui, "Windows key opens the launcher", "Shortcuts like Win+E stay as they are", cx.cfg.windows_key) {
        out.push(edit(|c| c.windows_key = !c.windows_key));
    }
    f.group(ui, 3);
    if f.button(ui, "Hidden tray icons", "The list of Windows, with everything it can do", "Show") {
        out.push(Action::OpenTray);
    }
    let note = if cx.sys.own_tray {
        "Icons go to both, Meniscus and the Windows taskbar"
    } else {
        "Experimental: collects the icons programs register"
    };
    if f.switch(ui, "Tray icons in Meniscus", note, cx.cfg.own_tray) {
        out.push(edit(|c| c.own_tray = !c.own_tray));
    }
    if f.button(ui, "Windows taskbar", "Until another window gets the focus", "Show") {
        out.push(Action::RevealTaskbar);
    }
    f.group(ui, 1);
    if cx.sys.identity {
        if f.button(ui, "Package identity", "Windows lists Meniscus among the apps in its privacy settings", "Remove") {
            out.push(Action::Identity(false));
        }
    } else {
        let note = if cx.sys.developer {
            "Lets Windows manage the access to notifications"
        } else {
            "Needs Developer Mode, works without it too"
        };
        if f.button(ui, "Package identity", note, "Register") {
            out.push(Action::Identity(true));
        }
    }
    f.group(ui, 1);
    match &cx.sys.shell {
        crate::shell_mode::Status::On => {
            if f.button(ui, "Meniscus instead of Explorer", "On from the next sign-in", "Turn off") {
                out.push(Action::ShellMode(false));
            }
        }
        crate::shell_mode::Status::Other(s) => {
            f.value(ui, "Meniscus instead of Explorer", "Another shell is set up for this user", s)
        }
        crate::shell_mode::Status::Off => {
            let note = if cx.sys.installed {
                "Experimental, for this user only"
            } else {
                "Experimental, needs the installed app"
            };
            if f.button(ui, "Meniscus instead of Explorer", note, "Turn on…") && cx.sys.installed {
                st.confirm = Some(Confirm {
                    title: "Replace Explorer at sign-in?",
                    body: "Desktop icons, Alt+Tab pictures, Store apps and Windows settings may not work. Windows asks once after signing in and goes back without an answer.",
                    button: "Turn on",
                    action: Action::ShellMode(true),
                });
            }
        }
    }
    let second = ui.th.text2;
    let edition =
        format!("Windows {}. Shell Launcher of Microsoft needs Enterprise, Education or IoT.", cx.sys.edition);
    ui.label(&edition, f.x + 4.0, f.y + 10.0, f.w - 8.0, NOTE, second);
    f.y += 28.0;
}

pub(super) fn startup(ui: &mut Ui, cx: &Context, st: &mut State, f: &mut Form, out: &mut Vec<Action>) {
    f.group(ui, 1);
    let on = cx.cfg.start_with_windows;
    if f.switch(ui, "Start with Windows", "Starts after sign-in, for this user only", on) {
        out.push(edit(move |c| c.start_with_windows = !on));
    }
    f.group(ui, 3);
    if cx.sys.installed {
        if f.button(ui, "Uninstall", "Removes the app, its shortcut and its startup entry", "Uninstall…") {
            st.confirm = Some(Confirm {
                title: "Uninstall Meniscus?",
                body: "The Windows taskbar comes back, and the app, its shortcut and its settings are removed. Nothing else on your PC changes.",
                button: "Uninstall",
                action: Action::Uninstall,
            });
        }
    } else if f.button(ui, "Install", "Copies the app to your user folder and adds it to Start", "Install") {
        out.push(Action::Install);
    }
    if f.button(ui, "Settings folder", "Configuration, backup and log file", "Open folder") {
        out.push(Action::Open(crate::config::settings::data_dir().to_string_lossy().into_owned()));
    }
    if f.button(ui, "Reset", "Keeps the old settings as a backup file", "Reset…") {
        st.confirm = Some(Confirm {
            title: "Reset all settings?",
            body: "Theme, dock, wallpaper and shortcuts go back to their defaults. The current settings stay in the settings folder as a backup.",
            button: "Reset",
            action: Action::ResetSettings,
        });
    }
    f.group(ui, 1);
    if f.button(ui, "Quit Meniscus", "Brings back the Windows taskbar and desktop", "Quit") {
        out.push(Action::Quit);
    }
}

pub(super) fn about(ui: &mut Ui, cx: &Context, f: &mut Form, out: &mut Vec<Action>) {
    let (text, second) = (ui.th.text, ui.th.text2);
    f.boxed(ui, 116.0);
    let badge = Rect::new(f.x + 20.0, f.y + 20.0, 76.0, 76.0);
    scene_picture(ui, badge, Scene::Folds, Tone::Silver);
    ui.dl.border(badge, 14.0, 0.8, rgba(0xFFFFFF, 0.30), rgba(0xFFFFFF, 0.05));
    crate::components::menu_bar::mark(ui, badge.cx(), badge.cy(), 34.0, rgba(0xFFFFFF, 0.96));
    ui.label_mid("Meniscus", f.x + 116.0, f.y + 40.0, 300.0, Style::text(19.0, 700), text);
    ui.label_mid(
        &format!("Version {}", env!("CARGO_PKG_VERSION")),
        f.x + 116.0,
        f.y + 62.0,
        300.0,
        Style::text(12.0, 400),
        second,
    );
    ui.label_mid(
        "Liquid-glass dock, system bar and panels for Windows 11",
        f.x + 116.0,
        f.y + 82.0,
        380.0,
        Style::text(12.0, 400),
        second,
    );
    f.y += 116.0;
    f.first = false;
    f.group(ui, 6);
    f.value(ui, "Graphics", "Direct3D 12 through wgpu", &cx.sys.gpu_name);
    f.value(ui, "Typeface", "Inter is bundled under the SIL Open Font Licence", &cx.sys.typeface);
    f.value(ui, "Windows files", "Nothing is patched or injected", "Unchanged");
    let used = !cx.cfg.widgets.place.is_empty();
    f.value(
        ui,
        "Network",
        "Only for the weather, once you name a place",
        if used { "open-meteo.com" } else { "Not used" },
    );
    if f.button(ui, "Log file", "Useful when something does not work", "Open log") {
        out.push(Action::Open(crate::config::settings::data_dir().join("meniscus.log").to_string_lossy().into_owned()));
    }
    if f.button(ui, "Help and support", "Questions, ideas and problems, on Discord", "Open Discord") {
        out.push(Action::Open(crate::SUPPORT_DISCORD_URL.into()));
    }
}
