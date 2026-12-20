//! Control Centre: separate glass tiles floating over the desktop, no outer container.

use super::pages::{self, Page, State};
use super::{Action, Context, Kind, MARGIN, edit, network_symbol, now_playing, volume_symbol};
use crate::config::settings::Appearance;
use crate::platform::audio::Flow;
use crate::platform::radios::Link;
use crate::renderer::draw::{Rect, fade, mix};
use crate::renderer::materials::Glass;
use crate::renderer::text::Style;
use crate::ui::{Ui, glyph, id, sub};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;

pub const WIDTH: f32 = 300.0;
const UNIT: f32 = 64.0;
const GAP: f32 = 14.0;
const HALF: f32 = (WIDTH - GAP) * 0.5;
const ROW: f32 = 40.0;
const FOCUS: f32 = 92.0;

const TITLE: Style = Style::text(13.0, 600);
const SUB: Style = Style::text(11.5, 400);

/// Screens with a slider of their own. More would push the rest off a small display.
const SCREENS: usize = 4;

/// Height of the first page. The others scroll within it.
pub fn height(cx: &Context) -> f32 {
    let screens = cx.sys.displays.len().clamp(1, SCREENS) as f32;
    let devices = batteries(cx).len() as f32 * ROW;
    let devices = if devices > 0.0 { devices + 12.0 + GAP } else { 0.0 };
    ((UNIT + GAP) * (5.0 + screens) + FOCUS + GAP + devices + 30.0).max(620.0)
}

/// Name, percent, charging and symbol of everything that reports a battery.
pub fn batteries(cx: &Context) -> Vec<(String, u8, bool, &'static str)> {
    let mut v = Vec::new();
    if let Some(b) = cx.sys.battery {
        v.push(("This PC".to_owned(), b.percent, b.charging, glyph::DISPLAY));
    }
    for d in cx.sys.devices.iter().filter(|d| d.connected).take(4) {
        if let Some(b) = d.battery {
            v.push((d.name.clone(), b, false, pages::symbol_of(d)));
        }
    }
    v
}

pub fn draw(ui: &mut Ui, cx: &Context, st: &mut State, surface: (f32, f32), out: &mut Vec<Action>) {
    if st.page != Page::Main {
        pages::draw(ui, cx, st, surface, out);
        return;
    }
    if ui.st.input.key(VK_ESCAPE) {
        out.push(Action::Dismiss);
    }
    let (x, mut y) = (MARGIN, MARGIN);
    let light = ui.th.light;

    // Network and Bluetooth share the left column with the media tile next to them.
    network(ui, cx, Rect::new(x, y, HALF, UNIT), out);
    bluetooth(ui, cx, Rect::new(x, y + UNIT + GAP, HALF, UNIT), out);
    media(ui, cx, Rect::new(x + HALF + GAP, y, HALF, UNIT * 2.0 + GAP), out);
    y += (UNIT + GAP) * 2.0;

    let step = (WIDTH - UNIT) / 3.0;
    let round = |i: usize, y: f32| Rect::new(x + step * i as f32, y, UNIT, UNIT);
    if circle(ui, "cc-appearance", round(0, y), glyph::APPEARANCE, "Light glass", light) {
        out.push(edit(move |c| c.appearance = if light { Appearance::Dark } else { Appearance::Light }));
    }
    if circle(ui, "cc-motion", round(1, y), glyph::WAVES, "Wallpaper motion", cx.cfg.wallpaper.animated) {
        out.push(edit(|c| c.wallpaper.animated = !c.wallpaper.animated));
    }
    let mut leave = |clicked: bool, a: Action| {
        if clicked {
            out.push(Action::Dismiss);
            out.push(a);
        }
    };
    let hit = circle(ui, "cc-project", round(2, y), glyph::PROJECT, "Project", false);
    leave(hit, Action::Open("DisplaySwitch.exe".into()));
    let hit = circle(ui, "cc-shot", round(3, y), glyph::SCREENSHOT, "Screenshot", false);
    leave(hit, Action::Open("ms-screenclip:".into()));
    y += UNIT + GAP;

    let hit = circle(ui, "cc-settings", round(0, y), glyph::SETTINGS, "Windows settings", false);
    leave(hit, Action::Open("ms-settings:".into()));
    let hit = circle(ui, "cc-lock", round(1, y), glyph::LOCK, "Lock", false);
    leave(hit, Action::Lock);
    if circle(ui, "cc-groups", round(2, y), glyph::GROUPS, "Window groups", false) {
        out.push(Action::Toggle(Kind::Groups));
    }
    if circle(ui, "cc-centre", round(3, y), glyph::BELL, "Messages", false) {
        out.push(Action::Toggle(Kind::Centre));
    }
    y += UNIT + GAP;

    super::pull_down::focus(ui, cx, Rect::new(x, y, WIDTH, FOCUS), out);
    y += FOCUS + GAP;

    for i in 0..cx.sys.displays.len().clamp(1, SCREENS) {
        display(ui, cx, i, Rect::new(x, y, WIDTH, UNIT), out);
        y += UNIT + GAP;
    }
    sound(ui, cx, Rect::new(x, y, WIDTH, UNIT), out);
    y += UNIT + GAP;
    y += battery_tile(ui, cx, x, y);

    let style = Style::text(12.0, 600);
    let w = ui.width("Meniscus settings", style) + 28.0;
    let r = Rect::centred(x + WIDTH * 0.5, y + 13.0, w, 26.0);
    let res = ui.tile(id("cc-footer"), r, 13.0, false);
    let text = ui.th.text;
    ui.label_centre("Meniscus settings", r.cx(), r.cy(), w, style, text);
    if res.clicked {
        out.push(Action::Dismiss);
        out.push(Action::Settings(0));
    }
    ui.claim(Rect::new(x, MARGIN, WIDTH, r.bottom() - MARGIN));
}

/// Brightness of one screen. Screens that cannot be set lead to the settings of Windows.
pub fn display(ui: &mut Ui, cx: &Context, index: usize, r: Rect, out: &mut Vec<Action>) {
    let (text, second) = (ui.th.text, ui.th.text2);
    let all = &cx.sys.displays;
    let d = all.get(index);
    // One screen needs no name. Several are told apart by theirs.
    let name = d.filter(|_| all.len() > 1).map_or("Display", |d| d.name.as_str());
    let key = sub(id("cc-display"), index as u64);
    if let Some((d, level)) = d.and_then(|d| Some((d, d.level?))) {
        ui.slab(r, 24.0, Glass::Tile, [0.0; 4], 1.0);
        ui.label(name, r.x + 18.0, r.y + 9.0, r.w - 36.0, TITLE, text);
        let cy = r.y + 43.0;
        ui.symbol(glyph::DIM, r.x + 25.0, cy, 14.0, text);
        ui.symbol(glyph::BRIGHTNESS, r.right() - 25.0, cy, 16.0, text);
        if let Some(v) = ui.slider(sub(key, 1), Rect::new(r.x + 42.0, cy - 10.0, r.w - 84.0, 20.0), level, false) {
            out.push(Action::Brightness(d.monitor, v));
        }
        return;
    }
    let res = ui.tile(key, r, 24.0, false);
    ui.label(name, r.x + 18.0, r.y + 13.0, 220.0, TITLE, text);
    ui.label("This screen has no brightness control", r.x + 18.0, r.y + 33.0, 230.0, SUB, second);
    ui.symbol(glyph::RIGHT, r.right() - 22.0, r.cy(), 11.0, second);
    if res.clicked {
        out.push(Action::Dismiss);
        out.push(Action::Open("ms-settings:display".into()));
    }
}

fn sound(ui: &mut Ui, cx: &Context, r: Rect, out: &mut Vec<Action>) {
    let (text, second) = (ui.th.text, ui.th.text2);
    let audio = &cx.sys.audio;
    ui.slab(r, 24.0, Glass::Tile, [0.0; 4], 1.0);
    let name = audio.current().map_or("No audio output", |o| o.name.as_str());
    let w = ui.label("Sound", r.x + 18.0, r.y + 9.0, 80.0, TITLE, text);
    ui.label(name, r.x + 18.0 + w + 8.0, r.y + 10.5, r.w - 44.0 - w, SUB, second);
    let cy = r.y + 43.0;
    let mute = Rect::centred(r.x + 25.0, cy, 28.0, 28.0);
    let res = ui.interact(id("cc-mute"), mute);
    ui.dl.rect(mute, 14.0, fade(ui.th.press, res.glow));
    ui.symbol(volume_symbol(audio), mute.cx(), cy, 15.0, text);
    if res.clicked {
        out.push(Action::Mute(Flow::Output));
    }
    let shown = if audio.muted { 0.0 } else { audio.volume };
    if let Some(v) = ui.slider(id("cc-volume"), Rect::new(r.x + 46.0, cy - 10.0, r.w - 98.0, 20.0), shown, false) {
        out.push(Action::Volume(Flow::Output, v));
    }
    let b = Rect::centred(r.right() - 26.0, cy, 28.0, 28.0);
    let res = ui.interact(id("cc-outputs"), b);
    ui.dl.rect(b, 14.0, ui.th.track);
    ui.dl.rect(b, 14.0, fade(ui.th.hover, res.glow));
    let symbol = if audio.current().is_some_and(|o| o.headphones) { glyph::HEADPHONES } else { glyph::SPEAKER };
    ui.symbol(symbol, b.cx(), cy, 13.0, text);
    ui.focus_ring(b, 14.0, res.focused);
    if res.clicked {
        out.push(Action::Page(Page::Sound));
    }
}

fn battery_tile(ui: &mut Ui, cx: &Context, x: f32, y: f32) -> f32 {
    let cells = batteries(cx);
    if cells.is_empty() {
        return 0.0;
    }
    let (text, second, track) = (ui.th.text, ui.th.text2, ui.th.track);
    let r = Rect::new(x, y, WIDTH, cells.len() as f32 * ROW + 12.0);
    ui.slab(r, 24.0, Glass::Tile, [0.0; 4], 1.0);
    for (i, (name, percent, charging, g)) in cells.iter().enumerate() {
        let cy = r.y + 6.0 + (i as f32 + 0.5) * ROW;
        let c = if *percent <= 15 && !charging { ui.th.warning } else { ui.th.positive };
        ui.dl.ring(Rect::centred(r.x + 29.0, cy, 28.0, 28.0), 3.0, *percent as f32 / 100.0, c, track);
        ui.symbol(g, r.x + 29.0, cy, 11.0, text);
        ui.label_mid(name, r.x + 54.0, cy, 130.0, TITLE, text);
        let state = if *charging { format!("{percent} %, charging") } else { format!("{percent} %") };
        ui.label_right(&state, r.right() - 18.0, cy, 110.0, SUB, second);
    }
    r.h + GAP
}

fn circle(ui: &mut Ui, key: &str, r: Rect, symbol: &str, tip: &str, on: bool) -> bool {
    let k = id(key);
    let res = ui.tile(k, r, r.w * 0.5, on);
    let t = ui.smooth(sub(k, 5), on);
    let c = mix(ui.th.text, ui.th.on_lit, t);
    // The symbol lifts to make room for its name while the pointer rests on the tile.
    let show = res.glow.max(res.focused as u32 as f32);
    ui.symbol(symbol, r.cx(), r.cy() - 7.0 * show, 20.0 - 4.0 * show, c);
    if show > 0.02 {
        let l = ui.text.layout(tip, Style::text(8.5, 600), r.w - 14.0, 2, true);
        ui.dl.text(ui.text, &l, r.x + 7.0, r.cy() + 13.0 - l.height * 0.5 + 4.0 * (1.0 - show), fade(c, show));
    }
    res.clicked
}

fn contents(ui: &mut Ui, key: u64, r: Rect, symbol: &str, title: &str, state: &str, on: bool) {
    let (text, second) = (ui.th.text, ui.th.text2);
    ui.badge(key, r.x + 32.0, r.cy(), 38.0, symbol, on);
    let max = r.w - 58.0 - 14.0;
    ui.label_mid(title, r.x + 58.0, r.cy() - 8.0, max, TITLE, text);
    ui.label_mid(state, r.x + 58.0, r.cy() + 9.0, max, SUB, second);
}

/// Our own page for Wi-Fi. A computer that only has a cable gets the page of Windows.
pub fn network_page(cx: &Context) -> Action {
    let n = &cx.sys.radios;
    if n.link == Link::Wired && n.wifi.is_none() {
        Action::Open("ms-settings:network-ethernet".into())
    } else {
        Action::Page(Page::Wifi)
    }
}

/// The badge switches the radio, the rest of the tile opens its page.
fn radio_tile(
    ui: &mut Ui,
    key: &str,
    r: Rect,
    symbol: &str,
    title: &str,
    state: &str,
    on: bool,
    can_switch: bool,
) -> (bool, bool) {
    let k = id(key);
    let res = ui.tile(k, r, r.h * 0.5, false);
    let mut switched = false;
    if can_switch {
        let b = ui.interact(sub(k, 8), Rect::centred(r.x + 32.0, r.cy(), 42.0, 42.0));
        switched = b.clicked;
        ui.focus_ring(Rect::centred(r.x + 32.0, r.cy(), 38.0, 38.0), 19.0, b.focused);
    }
    contents(ui, sub(k, 7), r, symbol, title, state, on);
    (switched, res.clicked)
}

pub fn network(ui: &mut Ui, cx: &Context, r: Rect, out: &mut Vec<Action>) {
    let n = &cx.sys.radios;
    let (symbol, _) = network_symbol(n);
    let title = if n.link == Link::Wired { "Ethernet" } else { "Wi-Fi" };
    let state = match (n.link, n.wifi) {
        (Link::None, Some(false)) => "Off",
        (Link::None, _) => "Not connected",
        _ if !n.online => "No internet",
        // Windows often calls a wired network just "Ethernet", or the name of the router.
        _ if n.network.is_empty() || n.network == title => "Connected",
        _ => n.network.as_str(),
    };
    let (switched, opened) =
        radio_tile(ui, "cc-network", r, symbol, title, state, n.link != Link::None, n.wifi.is_some());
    if switched {
        out.push(Action::Radio { wifi: true, on: n.wifi != Some(true) });
    } else if opened {
        let page = network_page(cx);
        if matches!(page, Action::Open(_)) {
            out.push(Action::Dismiss);
        }
        out.push(page);
    }
}

pub fn bluetooth(ui: &mut Ui, cx: &Context, r: Rect, out: &mut Vec<Action>) {
    let on = cx.sys.radios.bluetooth;
    let connected: Vec<&str> = cx.sys.devices.iter().filter(|d| d.connected).map(|d| d.name.as_str()).collect();
    let many = format!("{} devices", connected.len());
    let state = match (on, connected.as_slice()) {
        (None, _) => "Not available",
        (Some(false), _) => "Off",
        (_, []) => "On",
        (_, [one]) => one,
        _ => &many,
    };
    let (switched, opened) =
        radio_tile(ui, "cc-bluetooth", r, glyph::BLUETOOTH, "Bluetooth", state, on == Some(true), on.is_some());
    if switched {
        out.push(Action::Radio { wifi: false, on: on != Some(true) });
    } else if opened {
        out.push(Action::Page(Page::Bluetooth));
    }
}

fn media(ui: &mut Ui, cx: &Context, r: Rect, out: &mut Vec<Action>) {
    let playing = cx.sys.media.as_ref();
    now_playing::body(ui, playing, r, 26.0);
    let (text, second) = now_playing::ink(ui, playing);
    now_playing::cover(ui, playing, Rect::new(r.x + 15.0, r.y + 15.0, 42.0, 42.0), 10.0);
    let (title, artist) = playing.map_or(("Not playing", ""), |m| (m.title.as_str(), m.artist.as_str()));
    ui.label(title, r.x + 15.0, r.y + 65.0, r.w - 28.0, TITLE, text);
    ui.label(artist, r.x + 15.0, r.y + 83.0, r.w - 28.0, SUB, second);
    now_playing::controls(ui, playing, id("cc-media"), r.cx(), r.bottom() - 23.0, 41.0, 20.0, out);
}
