//! The menu bar: application menus on the left, status on the right.

use super::pages::Page;
use super::{Action, Context, Kind, MenuItem, network_symbol, volume_symbol};
use crate::platform::audio::Flow;
use crate::platform::media::Command;
use crate::platform::radios::Link;
use crate::renderer::draw::{Rect, fade, rgba};
use crate::renderer::materials::Glass;
use crate::renderer::text::Style;
use crate::ui::{Ui, glyph, id, sub};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub const HEIGHT: f32 = 30.0;

const NAME: Style = Style::text(13.0, 700);
const ITEM: Style = Style::text(13.0, 500);

const SC_SIZE: u32 = 0xF000;
const SC_MOVE: u32 = 0xF010;
const SC_MINIMIZE: u32 = 0xF020;
const SC_MAXIMIZE: u32 = 0xF030;
const SC_RESTORE: u32 = 0xF120;

#[derive(Default)]
pub struct State {
    /// Title of the menu that is open right now. Moving along the bar switches menus.
    pub open: Option<u64>,
    /// The title used last. It becomes `open` again when its menu really appears.
    pub last: Option<u64>,
}

pub fn draw(ui: &mut Ui, cx: &Context, st: &mut State, width: f32, covered: bool, out: &mut Vec<Action>) {
    let bar = Rect::new(0.0, 0.0, width, HEIGHT);
    // Over the bare wallpaper the bar has no body, only a soft shade that keeps the text readable.
    let solid = ui.smooth(id("bar-solid"), covered);
    ui.dl.gradient(
        Rect::new(0.0, 0.0, width, HEIGHT + 14.0),
        0.0,
        rgba(0x000000, 0.42 * (1.0 - solid)),
        rgba(0x000000, 0.0),
    );
    if solid > 0.004 {
        ui.dl.glass(bar, 0.0, Glass::Bar, [0.0; 4], solid);
        let line = fade(ui.th.line, solid);
        ui.dl.rect(Rect::new(0.0, HEIGHT - 1.0 / ui.dl.scale, width, 1.0 / ui.dl.scale), 0.0, line);
    }
    let text = crate::renderer::draw::mix(ui.th.bar_text, ui.th.text, solid);
    ui.claim(bar);

    // ---------------------------------------------------------------------------------- left
    let mut x = 10.0;
    let r = Rect::new(x, 3.0, 34.0, HEIGHT - 6.0);
    if title(ui, st, id("bar-mark"), r) {
        out.push(Action::Menu(r, false, system_menu(cx)));
    }
    mark(ui, r.cx(), r.cy(), 15.0, text);
    x = r.right() + 2.0;

    let front = cx.sys.foreground();
    let (name, explorer) = match front {
        Some(w) => {
            let a = cx.sys.app_of(w);
            (a.name, a.id.eq_ignore_ascii_case("Microsoft.Windows.Explorer"))
        }
        None => ("Desktop".to_owned(), false),
    };
    let hwnd = front.map(|w| w.hwnd);
    let mut menus: Vec<(String, Style, Vec<MenuItem>)> = vec![(name.clone(), NAME, app_menu(cx, &name, hwnd))];
    if let Some(h) = hwnd {
        if explorer {
            menus.push(("File".into(), ITEM, file_menu(h)));
        }
        menus.push(("Edit".into(), ITEM, edit_menu()));
        if explorer {
            menus.push(("View".into(), ITEM, view_menu()));
        }
    }
    menus.push(("Go".into(), ITEM, go_menu()));
    if let Some(h) = hwnd {
        menus.push(("Window".into(), ITEM, window_menu(cx, h)));
    }
    for (i, (label, style, items)) in menus.into_iter().enumerate() {
        let w = ui.width(&label, style).min(260.0) + 20.0;
        if x + w > width * 0.5 {
            break;
        }
        let r = Rect::new(x, 3.0, w, HEIGHT - 6.0);
        if title(ui, st, sub(id("bar-menu"), i as u64), r) {
            out.push(Action::Menu(r, false, items));
        }
        ui.label_centre(&label, r.cx(), r.cy(), 260.0, style, text);
        x += w;
    }

    // --------------------------------------------------------------------------------- right
    let mut x = width - 10.0;
    let clock = if cx.sys.date.is_empty() { cx.sys.time.clone() } else { format!("{}   {}", cx.sys.date, cx.sys.time) };
    let w = ui.width(&clock, ITEM) + 18.0;
    let r = Rect::new(x - w, 3.0, w, HEIGHT - 6.0);
    if cell(ui, id("bar-clock"), r).clicked {
        out.push(Action::Toggle(Kind::Centre));
    }
    ui.label_centre(&clock, r.cx(), r.cy(), 400.0, ITEM, text);
    x = r.x - 2.0;

    let mut slot = |ui: &mut Ui, key: &str, w: f32| {
        let r = Rect::new(x - w, 3.0, w, HEIGHT - 6.0);
        x -= w + 1.0;
        (cell(ui, id(key), r), r)
    };

    let (res, r) = slot(ui, "bar-centre", 34.0);
    centre_symbol(ui, r.cx(), r.cy(), text);
    if res.clicked {
        out.push(Action::Toggle(Kind::ControlCentre));
    }
    let (res, r) = slot(ui, "bar-search", 30.0);
    ui.symbol(glyph::SEARCH, r.cx(), r.cy(), 14.0, text);
    if res.clicked {
        out.push(Action::Toggle(Kind::Launcher));
    }
    if !cx.sys.language.is_empty() {
        let (res, r) = slot(ui, "bar-language", 32.0);
        ui.label_centre(&cx.sys.language, r.cx(), r.cy(), 40.0, Style::text(12.0, 700), text);
        if res.clicked {
            out.push(Action::Chord(vec![VK_LWIN, VK_SPACE]));
        }
    }
    if let Some(b) = cx.sys.battery {
        let (res, r) = slot(ui, "bar-battery", 34.0);
        let c = if b.percent <= 15 && !b.charging { ui.th.warning } else { text };
        ui.symbol(&glyph::battery(b.percent, b.charging), r.cx(), r.cy(), 17.0, c);
        if res.clicked {
            out.push(Action::Open("ms-settings:batterysaver".into()));
        }
    }
    let (res, r) = slot(ui, "bar-sound", 32.0);
    let headphones = cx.sys.audio.current().is_some_and(|o| o.headphones);
    let symbol = if headphones && !cx.sys.audio.muted { glyph::HEADPHONES } else { volume_symbol(&cx.sys.audio) };
    ui.symbol(symbol, r.cx(), r.cy(), 15.0, text);
    if res.clicked {
        out.push(Action::Device(r));
    }
    if res.middle_clicked {
        out.push(Action::Mute(Flow::Output));
    }
    if res.hovered && ui.st.input.wheel != 0.0 {
        out.push(Action::Volume(Flow::Output, (cx.sys.audio.volume + ui.st.input.wheel * 0.02).clamp(0.0, 1.0)));
    }
    let (res, r) = slot(ui, "bar-network", 30.0);
    let (symbol, on) = network_symbol(&cx.sys.radios);
    ui.symbol(symbol, r.cx(), r.cy(), 15.0, fade(text, if on { 1.0 } else { 0.5 }));
    if res.clicked {
        let page =
            if cx.sys.radios.link == Link::Wired { "ms-settings:network-ethernet" } else { "ms-availablenetworks:" };
        out.push(Action::Open(page.into()));
    }
    if let Some(on) = cx.sys.radios.bluetooth {
        let (res, r) = slot(ui, "bar-bluetooth", 28.0);
        ui.symbol(glyph::BLUETOOTH, r.cx(), r.cy(), 14.0, fade(text, if on { 1.0 } else { 0.4 }));
        if res.clicked {
            out.push(Action::Page(Page::Bluetooth));
        }
    }
    if let Some(m) = &cx.sys.media {
        let (res, r) = slot(ui, "bar-media", 30.0);
        ui.symbol(if m.playing { glyph::PAUSE } else { glyph::PLAY }, r.cx(), r.cy(), 13.0, text);
        if res.clicked {
            out.push(Action::Media(Command::Toggle));
        }
    }
    let (res, r) = slot(ui, "bar-tray", 28.0);
    ui.symbol(glyph::REVEAL, r.cx(), r.cy(), 12.0, text);
    if res.clicked {
        out.push(Action::OpenTray);
    }
    if res.right_clicked {
        out.push(Action::RevealTaskbar);
    }
}

/// A menu title. Returns true when its menu should open: on click, or on hover while another is open.
fn title(ui: &mut Ui, st: &mut State, key: u64, r: Rect) -> bool {
    let res = ui.respond(key, r, false);
    let open = st.open == Some(key);
    let a = res.glow.max(open as u32 as f32);
    ui.dl.rect(r, r.h * 0.5, rgba(0xFFFFFF, 0.20 * a));
    let go = if st.open.is_some() { res.hovered && !open } else { res.clicked };
    if go {
        st.open = Some(key);
        st.last = Some(key);
    }
    go
}

fn cell(ui: &mut Ui, key: u64, r: Rect) -> crate::ui::Response {
    let res = ui.respond(key, r, false);
    ui.dl.rect(r, r.h * 0.5, rgba(0xFFFFFF, 0.18 * res.glow));
    res
}

/// The product mark: a drop whose surface curves at the rim, drawn from two rings.
pub fn mark(ui: &mut Ui, x: f32, y: f32, size: f32, c: crate::renderer::draw::Color) {
    let r = Rect::centred(x, y, size, size);
    ui.dl.ring(r, size * 0.13, 1.0, c, c);
    let inner = Rect::centred(x, y + size * 0.10, size * 0.46, size * 0.46);
    ui.dl.rect(inner, inner.w * 0.5, c);
}

fn centre_symbol(ui: &mut Ui, x: f32, y: f32, c: crate::renderer::draw::Color) {
    for (dy, on) in [(-3.9, false), (3.9, true)] {
        let r = Rect::centred(x, y + dy, 15.0, 6.6);
        ui.dl.border(r, 3.3, 1.2, c, c);
        let k = if on { r.right() - 3.3 } else { r.x + 3.3 };
        ui.dl.rect(Rect::centred(k, r.cy(), 4.0, 4.0), 2.0, c);
    }
}

pub fn task_manager() -> String {
    crate::platform::system::windows_dir().join("System32\\Taskmgr.exe").to_string_lossy().into_owned()
}

pub fn system_menu(cx: &Context) -> Vec<MenuItem> {
    let mut items = vec![
        MenuItem::new("About Meniscus", Action::Settings(super::settings::PAGE_ABOUT)),
        MenuItem::new("Help and support…", Action::Open(crate::SUPPORT_DISCORD_URL.into())),
        MenuItem::separator(),
        MenuItem::new("Meniscus settings…", Action::Settings(0)).hint(&cx.cfg.shortcuts.settings),
        MenuItem::new("Windows settings…", Action::Open("ms-settings:".into())),
        MenuItem::new("Task Manager…", Action::Open(task_manager())),
        MenuItem::separator(),
        MenuItem::new("Show tray icons", Action::OpenTray),
    ];
    if !cx.sys.standalone {
        items.push(MenuItem::new("Show Windows taskbar", Action::RevealTaskbar));
    }
    items.extend([
        MenuItem::separator(),
        MenuItem::new("Sleep", Action::Sleep),
        MenuItem::new("Lock screen", Action::Lock),
        MenuItem::new("Sign out", Action::SignOut),
        MenuItem::new("Restart", Action::Restart),
        MenuItem::new("Shut down", Action::ShutDown),
        MenuItem::separator(),
        // As the shell of the account, its end brings Explorer back.
        MenuItem::new(if cx.sys.standalone { "Return to Windows desktop" } else { "Quit Meniscus" }, Action::Quit)
            .hint(&cx.cfg.shortcuts.quit),
    ]);
    items
}

fn app_menu(cx: &Context, name: &str, hwnd: Option<isize>) -> Vec<MenuItem> {
    let Some(h) = hwnd else {
        return vec![
            MenuItem::new("Personalise…", Action::Settings(0)),
            MenuItem::new("Display settings…", Action::Open("ms-settings:display".into())),
        ];
    };
    let app = cx.sys.foreground().map(|w| cx.sys.app_of(w).id).unwrap_or_default();
    vec![
        MenuItem::new(format!("New {name} window"), Action::Launch(app)),
        MenuItem::separator(),
        MenuItem::new(format!("Hide {name}"), Action::Minimise(h)),
        MenuItem::new("Close window", Action::Close(h)).hint("Alt+F4"),
    ]
}

fn chord(label: &str, hint: &str, keys: &[VIRTUAL_KEY]) -> MenuItem {
    MenuItem::new(label, Action::Chord(keys.to_vec())).hint(hint)
}

fn file_menu(h: isize) -> Vec<MenuItem> {
    vec![
        chord("New window", "Ctrl+N", &[VK_CONTROL, VK_N]),
        chord("New tab", "Ctrl+T", &[VK_CONTROL, VK_T]),
        chord("New folder", "Ctrl+Shift+N", &[VK_CONTROL, VK_SHIFT, VK_N]),
        MenuItem::separator(),
        chord("Properties", "Alt+Enter", &[VK_MENU, VK_RETURN]),
        MenuItem::separator(),
        MenuItem::new("Close window", Action::Close(h)),
    ]
}

fn edit_menu() -> Vec<MenuItem> {
    vec![
        chord("Undo", "Ctrl+Z", &[VK_CONTROL, VK_Z]),
        chord("Redo", "Ctrl+Y", &[VK_CONTROL, VK_Y]),
        MenuItem::separator(),
        chord("Cut", "Ctrl+X", &[VK_CONTROL, VK_X]),
        chord("Copy", "Ctrl+C", &[VK_CONTROL, VK_C]),
        chord("Paste", "Ctrl+V", &[VK_CONTROL, VK_V]),
        chord("Clipboard history", "Win+V", &[VK_LWIN, VK_V]),
        MenuItem::separator(),
        chord("Select all", "Ctrl+A", &[VK_CONTROL, VK_A]),
        chord("Emoji and symbols", "Win+.", &[VK_LWIN, VK_OEM_PERIOD]),
    ]
}

fn view_menu() -> Vec<MenuItem> {
    vec![
        chord("Large icons", "Ctrl+Shift+2", &[VK_CONTROL, VK_SHIFT, VK_2]),
        chord("List", "Ctrl+Shift+5", &[VK_CONTROL, VK_SHIFT, VK_5]),
        chord("Details", "Ctrl+Shift+6", &[VK_CONTROL, VK_SHIFT, VK_6]),
        chord("Tiles", "Ctrl+Shift+7", &[VK_CONTROL, VK_SHIFT, VK_7]),
        MenuItem::separator(),
        chord("Refresh", "F5", &[VK_F5]),
    ]
}

fn go_menu() -> Vec<MenuItem> {
    let go = |l: &str, t: &str| MenuItem::new(l, Action::Open(t.into()));
    vec![
        go("Home", "shell:::{f874310e-b6b7-47dc-bc84-b9e6b38f5903}"),
        go("Documents", "shell:Personal"),
        go("Downloads", "shell:Downloads"),
        go("Pictures", "shell:My Pictures"),
        go("This PC", "shell:MyComputerFolder"),
        MenuItem::separator(),
        MenuItem::new("Applications", Action::Toggle(Kind::Launcher)),
    ]
}

fn window_menu(cx: &Context, h: isize) -> Vec<MenuItem> {
    let mut m = vec![
        MenuItem::new("Minimise", Action::System(h, SC_MINIMIZE)),
        MenuItem::new("Maximise", Action::System(h, SC_MAXIMIZE)),
        MenuItem::new("Restore", Action::System(h, SC_RESTORE)),
        MenuItem::new("Move with the arrow keys", Action::System(h, SC_MOVE)),
        MenuItem::new("Resize with the arrow keys", Action::System(h, SC_SIZE)),
        MenuItem::separator(),
        chord("Snap left", "Win+Left", &[VK_LWIN, VK_LEFT]),
        chord("Snap right", "Win+Right", &[VK_LWIN, VK_RIGHT]),
        MenuItem::separator(),
    ];
    for w in cx.sys.tasks.windows.iter().rev().take(10) {
        m.push(MenuItem::new(w.title.clone(), Action::Activate(w.hwnd)).checked(w.hwnd == h));
    }
    m
}
