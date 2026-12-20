//! Detail pages of the Control Centre: Wi-Fi, Bluetooth, sound and the tray. One panel with a heading
//! at the top, a way to the settings of Windows at the bottom, and a list that scrolls in between.

use super::{Action, Context, MARGIN, WifiAsk, control_centre::WIDTH, device_panel, volume_symbol};
use crate::platform::audio::{Endpoint, Flow};
use crate::platform::devices::{Device, Sort};
use crate::platform::tray::Press;
use crate::platform::wifi::{Access, Network, Secret};
use crate::platform::window::{clipboard_text, key_down};
use crate::renderer::animation::{MORPH, SMOOTH};
use crate::renderer::draw::{Rect, fade, mix};
use crate::renderer::materials::Glass;
use crate::renderer::text::Style;
use crate::ui::{Id, Ui, glyph, hash_of, id, sub};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Page {
    #[default]
    Main,
    Wifi,
    Bluetooth,
    Sound,
    Tray,
}

#[derive(Default)]
pub struct State {
    pub page: Page,
    scroll: f32,
    /// Height of the list on the last pass.
    tall: f32,
    /// Wi-Fi network that is spread out.
    chosen: Option<Vec<u8>>,
    password: Secret,
    typing: bool,
    /// What is wrong with the password, before Windows is asked.
    refused: Option<&'static str>,
}

impl State {
    pub fn at(page: Page) -> Self {
        Self { page, ..Default::default() }
    }

    pub fn go(&mut self, page: Page) {
        *self = Self::at(page);
    }

    /// Windows turned the password down, so the field opens once more.
    pub fn ask_again(&mut self, ssid: &[u8]) {
        if self.page == Page::Wifi {
            self.password.clear();
            (self.chosen, self.typing) = (Some(ssid.to_vec()), true);
        }
    }
}

const HEAD: f32 = 56.0;
const FOOT: f32 = 54.0;
const ROW: f32 = 46.0;
const PAD: f32 = 8.0;

const TITLE: Style = Style::text(13.0, 600);
const SUB: Style = Style::text(11.5, 400);
const CAPTION: Style = Style::text(11.5, 600);

pub fn draw(ui: &mut Ui, cx: &Context, st: &mut State, surface: (f32, f32), out: &mut Vec<Action>) {
    if ui.st.input.key(VK_ESCAPE) {
        if std::mem::take(&mut st.typing) {
            st.password.clear();
        } else {
            st.go(Page::Main);
        }
        ui.keep_moving();
        if st.page == Page::Main {
            return;
        }
    }
    let most = surface.1 - MARGIN * 2.0 - HEAD - FOOT;
    let guess = if st.tall > 0.0 { st.tall } else { 300.0 };
    let h = ui.anim_from(id("page-height"), HEAD + FOOT + 180.0, HEAD + FOOT + guess.min(most), MORPH);
    let r = Rect::new(MARGIN, MARGIN, WIDTH, h);
    ui.slab(r, 28.0, Glass::Panel, [0.0; 4], 1.0);
    ui.claim(r);

    let view = Rect::new(r.x, r.y + HEAD, r.w, (h - HEAD - FOOT).max(1.0));
    st.scroll -= ui.st.input.wheel * 80.0 + {
        let i = &ui.st.input;
        (i.key(VK_PRIOR) as i32 - i.key(VK_NEXT) as i32) as f32 * view.h * 0.8
    };
    let scroll = ui.anim(id("page-scroll"), st.scroll, SMOOTH);
    ui.clip(view);
    let top = view.y - scroll;
    let end = match st.page {
        Page::Wifi => wifi(ui, cx, st, r.x, top, out),
        Page::Bluetooth => bluetooth(ui, cx, r.x, top, out),
        Page::Sound => sound(ui, cx, r.x, top, out),
        Page::Tray => tray(ui, cx, r.x, top, out),
        Page::Main => top,
    };
    ui.unclip();
    let tall = end - top + 4.0;
    if (tall - st.tall).abs() > 0.5 {
        st.tall = tall;
        ui.keep_moving();
    }
    let limit = (tall - most.min(tall)).max(0.0);
    if st.scroll > limit || st.scroll < 0.0 {
        st.scroll = st.scroll.clamp(0.0, limit);
        ui.keep_moving();
    }
    if limit > 0.0 {
        // A thin bar tells that there is more.
        let len = (view.h * view.h / tall).max(24.0);
        let y = view.y + (view.h - len) * (scroll / limit).clamp(0.0, 1.0);
        let c = fade(ui.th.text, 0.22);
        ui.dl.rect(Rect::new(r.right() - 5.0, y, 2.5, len), 1.2, c);
    }
    head(ui, cx, st, r, out);
    foot(ui, cx, st.page, r, out);
}

fn head(ui: &mut Ui, cx: &Context, st: &mut State, r: Rect, out: &mut Vec<Action>) {
    let (text, second) = (ui.th.text, ui.th.text2);
    let cy = r.y + HEAD * 0.5;
    let b = Rect::centred(r.x + 28.0, cy, 30.0, 30.0);
    let res = ui.interact(id("page-back"), b);
    ui.dl.rect(b, 15.0, mix(ui.th.track, ui.th.press, res.glow));
    ui.symbol(glyph::LEFT, b.cx() - 1.0, cy, 11.0, text);
    ui.focus_ring(b, 15.0, res.focused);
    if res.clicked {
        st.go(Page::Main);
        ui.keep_moving();
        return;
    }
    let (name, note, radio) = match st.page {
        Page::Wifi => ("Wi-Fi", cx.sys.wifi.adapter.as_str(), cx.sys.radios.wifi.map(|on| (true, on))),
        Page::Bluetooth => ("Bluetooth", "", cx.sys.radios.bluetooth.map(|on| (false, on))),
        Page::Sound => ("Sound", "", None),
        Page::Tray => ("Tray", "", None),
        Page::Main => return,
    };
    let x = r.x + 54.0;
    let max = r.w - 54.0 - if radio.is_some() { 74.0 } else { 20.0 };
    if note.is_empty() {
        ui.label_mid(name, x, cy, max, Style::text(15.0, 600), text);
    } else {
        ui.label_mid(name, x, cy - 8.0, max, Style::text(15.0, 600), text);
        ui.label_mid(note, x, cy + 10.0, max, Style::text(10.5, 400), second);
    }
    if let Some((wifi, on)) = radio
        && ui.switch(id("page-radio"), r.right() - 18.0, cy, on)
    {
        out.push(Action::Radio { wifi, on: !on });
    }
    ui.rule(r.x + 16.0, r.y + HEAD, r.w - 32.0);
}

fn foot(ui: &mut Ui, cx: &Context, page: Page, r: Rect, out: &mut Vec<Action>) {
    let (name, link) = match page {
        Page::Wifi => ("Network settings", "ms-settings:network-wifi"),
        Page::Bluetooth => ("Add or remove devices", "ms-settings:bluetooth"),
        Page::Sound => ("Sound settings", "ms-settings:sound"),
        Page::Tray if cx.sys.standalone => ("Meniscus settings", ""),
        Page::Tray => ("Show the Windows taskbar", ""),
        Page::Main => return,
    };
    ui.rule(r.x + 16.0, r.bottom() - FOOT, r.w - 32.0);
    let y = r.bottom() - FOOT + 11.0;
    let again = page == Page::Wifi && cx.sys.wifi.access == Access::Ready;
    let w = r.w - 32.0 - if again { 42.0 } else { 0.0 };
    if ui.button(id("page-settings"), Rect::new(r.x + 16.0, y, w, 32.0), name, false) {
        out.push(Action::Dismiss);
        out.push(match page {
            Page::Tray if cx.sys.standalone => Action::Settings(0),
            Page::Tray => Action::RevealTaskbar,
            _ => Action::Open(link.into()),
        });
    }
    if again {
        let b = Rect::new(r.right() - 16.0 - 32.0, y, 32.0, 32.0);
        let res = ui.interact(id("wifi-again"), b);
        ui.dl.rect(b, 16.0, mix(ui.th.track, ui.th.press, res.glow));
        let c = if cx.sys.wifi.scanning { ui.th.text3 } else { ui.th.text };
        ui.symbol(glyph::REFRESH, b.cx(), b.cy(), 13.0, c);
        ui.focus_ring(b, 16.0, res.focused);
        if res.clicked && !cx.sys.wifi.scanning {
            out.push(Action::Wifi(WifiAsk::Scan));
        }
    }
}

/// A sentence in the middle of an otherwise empty page, with a button when something can be done.
fn empty(
    ui: &mut Ui,
    x: f32,
    y: f32,
    symbol: &str,
    title: &str,
    body: &str,
    go: Option<(&str, &str)>,
    out: &mut Vec<Action>,
) -> f32 {
    let (text, second) = (ui.th.text, ui.th.text2);
    let cx = x + WIDTH * 0.5;
    ui.symbol(symbol, cx, y + 42.0, 28.0, second);
    ui.label_centre(title, cx, y + 80.0, WIDTH - 40.0, Style::text(15.0, 600), text);
    let l = ui.text.layout(body, SUB, WIDTH - 56.0, 4, true);
    ui.dl.text(ui.text, &l, x + 28.0, y + 94.0, second);
    let mut end = y + 94.0 + l.height + 14.0;
    if let Some((name, link)) = go {
        let w = ui.width(name, TITLE) + 34.0;
        if ui.button(id("page-empty"), Rect::centred(cx, end + 18.0, w, 32.0), name, true) {
            out.push(Action::Dismiss);
            out.push(Action::Open(link.into()));
        }
        end += 48.0;
    }
    end
}

fn caption(ui: &mut Ui, name: &str, x: f32, y: f32) -> f32 {
    let second = ui.th.text2;
    ui.label_mid(name, x + 18.0, y + 15.0, WIDTH - 36.0, CAPTION, second);
    28.0
}

// ------------------------------------------------------------------------------------ Wi-Fi

fn wifi(ui: &mut Ui, cx: &Context, st: &mut State, x: f32, mut y: f32, out: &mut Vec<Action>) -> f32 {
    let w = &cx.sys.wifi;
    match &w.access {
        Access::Missing => {
            let wired = cx.sys.radios.link == crate::platform::radios::Link::Wired;
            let body =
                if wired { "This PC is connected by cable." } else { "Windows has no Wi-Fi adapter to work with." };
            return empty(
                ui,
                x,
                y,
                glyph::WIFI[3],
                "No Wi-Fi on this PC",
                body,
                Some(("Network settings", "ms-settings:network")),
                out,
            );
        }
        Access::RadioOff => {
            return empty(
                ui,
                x,
                y,
                glyph::OFFLINE,
                "Wi-Fi is off",
                "Switch it on to see the networks around you.",
                None,
                out,
            );
        }
        Access::Denied => {
            let body = "Windows treats the list of networks as a location. Allow desktop apps to use the location, then come back.";
            return empty(
                ui,
                x,
                y,
                glyph::LOCK,
                "Windows hides the networks",
                body,
                Some(("Location settings", "ms-settings:privacy-location")),
                out,
            );
        }
        Access::Failed(e) => return empty(ui, x, y, glyph::WARNING, "The list could not be read", e, None, out),
        Access::Ready if w.networks.is_empty() => {
            let body =
                if w.scanning { "Looking around…" } else { "Nothing in reach. Try again closer to the router." };
            return empty(ui, x, y, glyph::WIFI[3], "No networks found", body, None, out);
        }
        Access::Ready => {}
    }
    typed(ui, st, w.networks.iter().find(|n| Some(&n.ssid) == st.chosen.as_ref()), out);
    y += 4.0;
    let mut part = None;
    for n in &w.networks {
        let now = if n.connected {
            "Connected"
        } else if n.profile.is_empty() {
            "Other networks"
        } else {
            "Known networks"
        };
        if part != Some(now) {
            part = Some(now);
            y += caption(ui, now, x, y);
        }
        y = network(ui, cx, st, n, x, y, out);
    }
    y + 4.0
}

/// Keys for the password. Taken before the rows are drawn, which would react to Enter themselves.
fn typed(ui: &mut Ui, st: &mut State, n: Option<&Network>, out: &mut Vec<Action>) {
    let Some(n) = n.filter(|_| st.typing) else { return };
    let mut text = std::mem::take(&mut ui.st.input.text);
    for c in text.chars().filter(|c| !c.is_control()) {
        st.password.push(c);
        st.refused = None;
    }
    // The buffer may be used again for something that is shown.
    unsafe { text.as_bytes_mut().fill(0) };
    for k in std::mem::take(&mut ui.st.input.keys) {
        match VIRTUAL_KEY(k) {
            VK_BACK => {
                if key_down(VK_CONTROL) {
                    st.password.clear();
                } else {
                    st.password.pop();
                }
                st.refused = None;
            }
            VK_V if key_down(VK_CONTROL) => {
                for c in clipboard_text().unwrap_or_default().trim().chars().filter(|c| !c.is_control()) {
                    st.password.push(c);
                }
                st.refused = None;
            }
            VK_RETURN => join(st, n, out),
            VK_TAB => ui.st.input.keys.push(k),
            _ => {}
        }
    }
}

fn join(st: &mut State, n: &Network, out: &mut Vec<Action>) {
    if n.profile.is_empty() || st.typing {
        st.refused = n.security.refuses(st.password.text());
        if st.refused.is_some() {
            st.typing = n.security.wants_password();
            return;
        }
    }
    st.typing = false;
    out.push(Action::Wifi(WifiAsk::Connect(Box::new(n.clone()), st.password.take())));
}

fn network(ui: &mut Ui, cx: &Context, st: &mut State, n: &Network, x: f32, y: f32, out: &mut Vec<Action>) -> f32 {
    let (text, second) = (ui.th.text, ui.th.text2);
    let w = &cx.sys.wifi;
    let key = sub(sub(id("wifi"), hash_of(&n.name)), n.security as u64);
    let joining = w.joining.as_deref() == Some(n.name.as_str());
    let failed = w.failed.as_ref().filter(|f| f.0 == n.name).map(|f| f.1.as_str());
    let open = st.chosen.as_ref() == Some(&n.ssid);
    let row = Rect::new(x + PAD, y, WIDTH - PAD * 2.0, ROW);

    // Everything that belongs to the spread-out network lies on one plate.
    let asks = open && st.typing;
    let extra = match (open, &st.refused, failed) {
        (false, ..) => 0.0,
        (true, None, None) => 42.0,
        (true, ..) => 62.0,
    } + if asks { 40.0 } else { 0.0 };
    let t = ui.anim(sub(key, 1), extra, SMOOTH);
    if t > 1.0 {
        ui.dl.rect(Rect { h: ROW + t, ..row }, 18.0, fade(ui.th.press, 0.6));
    }
    let res = ui.row(key, row, 18.0, false);
    ui.badge(sub(key, 2), row.x + 23.0, row.cy(), 28.0, glyph::WIFI[n.bars() as usize - 1], n.connected);
    let about = match (joining, n.connected, &n.refused) {
        (true, ..) => "Connecting…".to_owned(),
        (_, true, _) => match w.speed {
            Some((down, up)) => format!("{} · {down}/{up} Mbit/s", n.security.name()),
            None => n.security.name().to_owned(),
        },
        (_, _, Some(why)) => why.clone(),
        _ => n.security.name().to_owned(),
    };
    ui.label_mid(&n.name, row.x + 46.0, row.cy() - 7.5, row.w - 80.0, TITLE, text);
    ui.label_mid(&about, row.x + 46.0, row.cy() + 8.5, row.w - 80.0, SUB, second);
    if joining {
        // Three dots take turns until Windows answers.
        let at = (cx_time(ui) * 3.0) as usize % 3;
        for i in 0..3 {
            let c = fade(ui.th.text, if i == at { 0.95 } else { 0.35 });
            ui.dl.rect(Rect::centred(row.right() - 30.0 + i as f32 * 8.0, row.cy(), 4.5, 4.5), 2.2, c);
        }
        ui.again(0.33);
    } else if n.security.encrypted() {
        ui.symbol(glyph::LOCK, row.right() - 18.0, row.cy(), 11.0, second);
    }
    if res.clicked {
        let spread = !open;
        st.password.clear();
        st.refused = None;
        st.chosen = spread.then(|| n.ssid.clone());
        st.typing =
            spread && !n.connected && n.profile.is_empty() && n.security.wants_password() && n.security.supported();
        ui.keep_moving();
    }
    if t < 4.0 || !open {
        return y + ROW + t;
    }

    ui.clip(Rect { h: ROW + t, ..row });
    let mut at = row.bottom();
    let inner = Rect::new(row.x + 12.0, at, row.w - 24.0, 32.0);
    if asks {
        field(ui, st, Rect { y: at + 1.0, ..inner });
        at += 40.0;
    }
    let half = (inner.w - 8.0) * 0.5;
    let left = Rect::new(inner.x, at + 1.0, half, 30.0);
    let right = Rect { x: inner.x + half + 8.0, ..left };
    let known = !n.profile.is_empty();
    if !n.security.supported() && !known {
        if ui.button(sub(key, 3), Rect { w: inner.w, ..left }, "Connect in Windows", true) {
            out.push(Action::Dismiss);
            out.push(Action::Open("ms-availablenetworks:".into()));
        }
    } else {
        let wide = if known { left } else { Rect { w: inner.w, ..left } };
        if n.connected {
            if ui.button(sub(key, 4), wide, "Disconnect", false) {
                st.chosen = None;
                out.push(Action::Wifi(WifiAsk::Disconnect));
            }
        } else if ui.button(sub(key, 5), wide, "Connect", true) && !joining {
            join(st, n, out);
        }
        if known && ui.button(sub(key, 6), right, "Forget", false) {
            st.chosen = None;
            out.push(Action::Wifi(WifiAsk::Forget(n.profile.clone())));
        }
    }
    if let Some(why) = st.refused.or(failed) {
        let c = ui.th.warning;
        ui.label_mid(why, inner.x + 2.0, at + 44.0, inner.w, SUB, c);
    }
    ui.unclip();
    y + ROW + t
}

/// Seconds that only need to move on, for small repeating animations.
fn cx_time(_: &Ui) -> f32 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_secs_f32() % 3600.0
}

/// The password as dots. Its text never reaches the text engine, which remembers what it has drawn.
fn field(ui: &mut Ui, st: &mut State, r: Rect) {
    let (text, faint, accent) = (ui.th.text, ui.th.text3, ui.th.accent);
    ui.dl.rect(r, 10.0, ui.th.track);
    ui.dl.border(r, 10.0, 1.4, accent, accent);
    let n = st.password.count();
    let cy = r.cy();
    if n == 0 {
        ui.label_mid("Password", r.x + 12.0, cy, r.w - 24.0, Style::text(12.0, 400), faint);
    }
    let step = 8.5;
    let fit = ((r.w - 30.0) / step) as usize;
    for i in 0..n.min(fit) {
        ui.dl.rect(Rect::centred(r.x + 15.0 + i as f32 * step, cy, 5.5, 5.5), 2.75, text);
    }
    let caret = r.x + 11.5 + n.min(fit) as f32 * step;
    ui.dl.rect(Rect::new(caret, cy - 8.0, 1.6, 16.0), 0.8, accent);
    if n > fit {
        ui.label_right(&format!("+{}", n - fit), r.right() - 8.0, cy, 30.0, Style::text(10.5, 600), faint);
    }
}

// -------------------------------------------------------------------------------- Bluetooth

pub fn symbol_of(d: &Device) -> &'static str {
    match d.sort {
        Sort::Headphones => glyph::HEADPHONES,
        Sort::Speaker => glyph::SPEAKER,
        Sort::Mouse => glyph::MOUSE,
        Sort::Keyboard => glyph::KEYBOARD,
        Sort::Controller => glyph::GAME,
        Sort::Pen => glyph::PEN,
        Sort::Phone => glyph::PHONE,
        Sort::Computer => glyph::DISPLAY,
        Sort::Watch => glyph::WATCH,
        Sort::Other => glyph::BLUETOOTH,
    }
}

fn bluetooth(ui: &mut Ui, cx: &Context, x: f32, mut y: f32, out: &mut Vec<Action>) -> f32 {
    let (text, second) = (ui.th.text, ui.th.text2);
    match cx.sys.radios.bluetooth {
        None => {
            return empty(
                ui,
                x,
                y,
                glyph::BLUETOOTH,
                "No Bluetooth on this PC",
                "Windows has no Bluetooth adapter to work with.",
                None,
                out,
            );
        }
        Some(false) => {
            return empty(
                ui,
                x,
                y,
                glyph::BLUETOOTH,
                "Bluetooth is off",
                "Switch it on to use your devices.",
                None,
                out,
            );
        }
        Some(true) if cx.sys.devices.is_empty() => {
            return empty(
                ui,
                x,
                y,
                glyph::BLUETOOTH,
                "No paired devices",
                "Windows pairs new devices in its settings.",
                None,
                out,
            );
        }
        _ => {}
    }
    y += 4.0;
    for connected in [true, false] {
        let list: Vec<&Device> = cx.sys.devices.iter().filter(|d| d.connected == connected).collect();
        if list.is_empty() {
            continue;
        }
        y += caption(ui, if connected { "Connected" } else { "Paired" }, x, y);
        for d in list {
            let key = sub(id("bluetooth"), hash_of(&d.id));
            let row = Rect::new(x + PAD, y, WIDTH - PAD * 2.0, ROW);
            let dim = if connected { 1.0 } else { 0.62 };
            ui.badge(key, row.x + 23.0, row.cy(), 28.0, symbol_of(d), connected);
            let parts = d.parts.map(|p| {
                let one = |n: &str, v: Option<u8>| v.map(|v| format!("{n} {v} %"));
                [one("Left", p.left), one("Right", p.right), one("Case", p.case)]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" · ")
            });
            let about = match (&parts, connected, d.battery) {
                (Some(p), ..) if !p.is_empty() => p.clone(),
                (_, true, None) => format!("{} · does not report its battery", d.sort.name()),
                _ => d.sort.name().to_owned(),
            };
            let ring = connected && d.battery.is_some();
            let max = row.w - 46.0 - if ring { 74.0 } else { 14.0 };
            ui.label_mid(&d.name, row.x + 46.0, row.cy() - 7.5, max, TITLE, fade(text, dim));
            ui.label_mid(&about, row.x + 46.0, row.cy() + 8.5, max, SUB, fade(second, dim));
            if let (true, Some(b)) = (connected, d.battery) {
                let c = if b <= 15 { ui.th.warning } else { ui.th.positive };
                let track = ui.th.track;
                ui.dl.ring(Rect::centred(row.right() - 22.0, row.cy(), 24.0, 24.0), 3.0, b as f32 / 100.0, c, track);
                ui.label_right(
                    &format!("{b} %"),
                    row.right() - 40.0,
                    row.cy(),
                    40.0,
                    Style::text(11.5, 600).tabular(),
                    text,
                );
            }
            y += ROW;
        }
    }
    y + 4.0
}

// ------------------------------------------------------------------------------------ sound

fn sound(ui: &mut Ui, cx: &Context, x: f32, mut y: f32, out: &mut Vec<Action>) -> f32 {
    let a = &cx.sys.audio;
    y += 4.0;
    for flow in [Flow::Output, Flow::Input] {
        let (name, list, level, muted, symbol, key) = match flow {
            Flow::Output => ("Output", &a.outputs, a.volume, a.muted, volume_symbol(a), id("page-output")),
            Flow::Input => (
                "Input",
                &a.inputs,
                a.gain,
                a.mic_muted,
                if a.mic_muted { glyph::MIC_OFF } else { glyph::MIC },
                id("page-input"),
            ),
        };
        y += caption(ui, name, x, y);
        if list.iter().any(|e| e.current) {
            level_row(ui, key, flow, symbol, if muted { 0.0 } else { level }, x, y, out);
            y += 38.0;
        }
        if list.is_empty() {
            let second = ui.th.text2;
            let none = if flow == Flow::Output { "No device to play on" } else { "No microphone" };
            ui.label_mid(none, x + 18.0, y + 14.0, WIDTH - 36.0, SUB, second);
            y += 32.0;
        }
        for e in list {
            endpoint(ui, cx, sub(key, hash_of(&e.id)), flow, e, x, y, out);
            y += ROW;
        }
        y += 4.0;
    }
    y
}

fn level_row(ui: &mut Ui, key: Id, flow: Flow, symbol: &str, level: f32, x: f32, y: f32, out: &mut Vec<Action>) {
    let (text, second) = (ui.th.text, ui.th.text2);
    let b = Rect::centred(x + PAD + 23.0, y + 17.0, 28.0, 28.0);
    let res = ui.interact(sub(key, 1), b);
    ui.dl.rect(b, 14.0, fade(ui.th.press, res.glow));
    ui.symbol(symbol, b.cx(), b.cy(), 15.0, text);
    ui.focus_ring(b, 14.0, res.focused);
    if res.clicked {
        out.push(Action::Mute(flow));
    }
    if let Some(v) =
        ui.slider(sub(key, 2), Rect::new(x + PAD + 46.0, y + 7.0, WIDTH - PAD - 46.0 - 74.0, 20.0), level, true)
    {
        out.push(Action::Volume(flow, v));
    }
    ui.label_right(
        &format!("{:.0} %", level * 100.0),
        x + WIDTH - 18.0,
        y + 17.0,
        44.0,
        Style::text(11.5, 500).tabular(),
        second,
    );
}

fn endpoint(ui: &mut Ui, cx: &Context, key: Id, flow: Flow, e: &Endpoint, x: f32, y: f32, out: &mut Vec<Action>) {
    let (text, second) = (ui.th.text, ui.th.text2);
    let row = Rect::new(x + PAD, y, WIDTH - PAD * 2.0, ROW);
    let res = ui.row(key, row, 18.0, false);
    let g = match (e.headphones, flow) {
        (true, _) => glyph::HEADPHONES,
        (_, Flow::Output) => glyph::SPEAKER,
        _ => glyph::MIC,
    };
    ui.badge(sub(key, 3), row.x + 23.0, row.cy(), 28.0, g, e.current);
    let dim = if e.ready { 1.0 } else { 0.55 };
    let battery = device_panel::battery_of(cx, e);
    let about = match (e.ready, battery) {
        (false, _) => format!("{} · not connected", e.device),
        (_, Some(b)) => format!("{} · {b} %", e.device),
        _ => e.device.clone(),
    };
    ui.label_mid(&e.name, row.x + 46.0, row.cy() - 7.5, row.w - 80.0, TITLE, fade(text, dim));
    ui.label_mid(&about, row.x + 46.0, row.cy() + 8.5, row.w - 80.0, SUB, fade(second, dim));
    if e.current {
        ui.tick(row.right() - 18.0, row.cy(), text);
    } else if res.clicked && e.ready {
        out.push(Action::Endpoint(flow, e.id.clone()));
    } else if res.clicked {
        // Windows connects Bluetooth devices only from its own page.
        out.push(Action::Dismiss);
        out.push(Action::Open("ms-settings:bluetooth".into()));
    }
}

// ------------------------------------------------------------------------------------- tray

fn tray(ui: &mut Ui, cx: &Context, x: f32, y: f32, out: &mut Vec<Action>) -> f32 {
    let items = &cx.sys.tray;
    if items.is_empty() {
        return empty(
            ui,
            x,
            y,
            glyph::REVEAL,
            "No icons yet",
            "Programs show up here as soon as they put an icon into the tray.",
            None,
            out,
        );
    }
    const COLS: usize = 6;
    let step = (WIDTH - 24.0) / COLS as f32;
    let mut tip = None;
    for (i, item) in items.iter().enumerate() {
        let r =
            Rect::new(x + 12.0 + (i % COLS) as f32 * step, y + 10.0 + (i / COLS) as f32 * step, step, step).inset(2.0);
        let res = ui.row(sub(id("tray"), item.key), r, 13.0, false);
        match ui.icons.get(item.key) {
            Some(icon) => ui.dl.icon(icon, Rect::centred(r.cx(), r.cy(), 22.0, 22.0), 0.0, [1.0; 4]),
            None => {
                let c = ui.th.text2;
                ui.symbol(glyph::WIDGETS, r.cx(), r.cy(), 16.0, c);
            }
        }
        if res.hovered || res.focused {
            tip = Some(item.tip.as_str());
        }
        let press = if res.clicked {
            Some(Press::Left)
        } else if res.right_clicked {
            Some(Press::Right)
        } else if res.middle_clicked {
            Some(Press::Middle)
        } else {
            None
        };
        if let Some(p) = press {
            out.push(Action::Tray(item.key, p));
        }
    }
    let end = y + 10.0 + items.len().div_ceil(COLS) as f32 * step;
    let c = if tip.is_some() { ui.th.text } else { ui.th.text3 };
    let line = tip.filter(|t| !t.is_empty()).unwrap_or("Left or right click, as in the taskbar");
    ui.rule(x + 16.0, end + 4.0, WIDTH - 32.0);
    let l = ui.text.layout(line, SUB, WIDTH - 40.0, 2, true);
    ui.dl.text(ui.text, &l, x + 20.0, end + 26.0 - l.height * 0.5, c);
    end + 46.0
}
