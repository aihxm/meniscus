//! Audio device panel. Opens from the sound symbol. A compact card of the same kind appears by itself
//! when headphones or speakers connect.

use super::{Action, Context, MARGIN, volume_symbol};
use crate::platform::audio::{Endpoint, Flow};
use crate::renderer::animation::{OPEN, SMOOTH};
use crate::renderer::draw::{Rect, fade, rgba};
use crate::renderer::materials::Glass;
use crate::renderer::text::Style;
use crate::ui::{Ui, glyph, hash_of, id, sub};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;

pub const WIDTH: f32 = 280.0;
const ROW: f32 = 42.0;
const CARD: (f32, f32) = (356.0, 82.0);

#[derive(Default)]
pub struct State {
    /// Endpoint that has just been connected. The panel then announces it instead of listing all.
    pub arrived: Option<String>,
}

/// Battery of the Bluetooth device behind an output, when it reports one.
pub fn battery_of(cx: &Context, o: &Endpoint) -> Option<u8> {
    let name = o.device.to_lowercase();
    if !o.ready {
        return None;
    }
    cx.sys.devices.iter().find(|d| d.audio && d.connected && name.contains(&d.name.to_lowercase()))?.battery
}

/// Endpoint the panel talks about, and whether it has just arrived.
fn subject<'a>(cx: &'a Context, st: &State) -> (Option<&'a Endpoint>, bool) {
    let audio = &cx.sys.audio;
    match st.arrived.as_ref().and_then(|i| audio.outputs.iter().find(|o| o.id == *i)) {
        Some(o) => (Some(o), true),
        None => (audio.current(), false),
    }
}

/// Height of the part with the picture, and of the rest.
fn sections(cx: &Context, st: &State) -> (f32, f32) {
    let (shown, _) = subject(cx, st);
    let head = if shown.is_some_and(|o| battery_of(cx, o).is_some()) { 246.0 } else { 178.0 };
    let body = match shown {
        Some(_) => 92.0 + cx.sys.audio.outputs.iter().filter(|o| o.ready).count().min(6) as f32 * ROW + 60.0,
        None => 0.0,
    };
    (head, body)
}

pub fn height(cx: &Context, st: &State) -> f32 {
    if subject(cx, st).1 {
        return CARD.1;
    }
    let (head, body) = sections(cx, st);
    head + body
}

pub fn width(cx: &Context, st: &State) -> f32 {
    if subject(cx, st).1 { CARD.0 } else { WIDTH }
}

/// Picture Windows has for the output, or a symbol.
fn portrait(ui: &mut Ui, o: &Endpoint, art: Rect, opacity: f32) {
    let text = ui.th.text;
    match &o.picture {
        Some(p) => {
            let path = format!("res:{p}");
            let k = hash_of(&path);
            if let Some(i) = ui.icons.get(k) {
                ui.dl.icon(i, art, 0.0, [1.0, 1.0, 1.0, opacity]);
            } else {
                ui.missing.push((k, path));
            }
        }
        None => ui.symbol(
            if o.headphones { glyph::HEADPHONES } else { glyph::SPEAKER },
            art.cx(),
            art.cy(),
            art.w * 0.62,
            text,
        ),
    }
}

/// The card for a device that has just connected: picture, name, battery ring, and a way to use it.
fn card(ui: &mut Ui, o: &Endpoint, battery: Option<u8>, out: &mut Vec<Action>) {
    let key = sub(id("device-card"), hash_of(&o.id));
    let t = ui.anim_from(sub(key, 1), 0.0, 1.0, OPEN);
    let r = Rect::new(MARGIN, MARGIN - (1.0 - t) * 26.0, CARD.0, CARD.1);
    ui.claim(r);
    let back = ui.interact(key, r);
    let [a, b] = ui.th.liquid;
    let s = ui.th.shadow;
    ui.dl.shadow(Rect { y: r.y + 7.0, ..r }, r.h * 0.5, 13.0, rgba(0x000000, s * 0.9));
    ui.dl.liquid(r, r.h * 0.5, a, b, 1.0);
    let (text, second) = (ui.th.text, ui.th.text2);
    let side = 54.0 * (0.8 + 0.2 * t);
    let art = Rect::centred(r.x + 48.0, r.cy(), side, side);
    ui.dl.soft(Rect::centred(art.cx(), art.bottom() - 1.0, 40.0, 5.0), 2.5, 5.0, rgba(0x000000, 0.30));
    portrait(ui, o, art, t.clamp(0.0, 1.0));

    let mut right = r.right() - 22.0;
    if let Some(b) = battery {
        let fill = ui.anim_from(sub(key, 2), 0.0, b as f32 / 100.0, SMOOTH);
        let c = if b <= 15 { ui.th.warning } else { ui.th.positive };
        let track = ui.th.track;
        let ring = Rect::centred(right - 22.0, r.cy(), 44.0, 44.0);
        ui.dl.ring(ring, 4.0, fill, c, track);
        ui.label_centre(&b.to_string(), ring.cx(), ring.cy(), 40.0, Style::rounded(15.0, 600).tabular(), text);
        right = ring.x - 12.0;
    }
    if !o.current {
        let w = ui.width("Use", Style::text(13.0, 600)) + 30.0;
        if ui.button(sub(key, 3), Rect::new(right - w, r.cy() - 15.0, w, 30.0), "Use", true) {
            out.push(Action::Endpoint(Flow::Output, o.id.clone()));
        }
        right -= w + 10.0;
    }
    let x = r.x + 86.0;
    let state = if o.current { "Connected, in use" } else { "Connected" };
    ui.label_mid(&o.name, x, r.cy() - 17.0, right - x, Style::text(15.0, 600), text);
    ui.label_mid(&o.device, x, r.cy() + 1.0, right - x, Style::text(12.0, 400), second);
    ui.label_mid(state, x, r.cy() + 17.0, right - x, Style::text(12.0, 400), second);
    ui.focus_ring(r, r.h * 0.5, back.focused);
    if back.clicked {
        out.push(Action::Dismiss);
        out.push(Action::Open("ms-settings:sound".into()));
    }
}

pub fn draw(ui: &mut Ui, cx: &Context, st: &mut State, out: &mut Vec<Action>) {
    if ui.st.input.key(VK_ESCAPE) {
        out.push(Action::Dismiss);
    }
    let audio = &cx.sys.audio;
    let (shown, arrived) = subject(cx, st);
    let battery = shown.and_then(|o| battery_of(cx, o));
    if let (Some(o), true) = (shown, arrived) {
        card(ui, o, battery, out);
        return;
    }
    let (head, body) = sections(cx, st);
    let h = ui.anim(id("device-height"), head + body, OPEN);
    let r = Rect::new(MARGIN, MARGIN, WIDTH, h);
    ui.slab(r, 26.0, Glass::Panel, [0.0; 4], 1.0);
    ui.claim(r);
    ui.clip(r);
    let (text, second) = (ui.th.text, ui.th.text2);

    let Some(o) = shown else {
        ui.symbol(glyph::MUTE, r.cx(), r.y + 66.0, 44.0, second);
        ui.label_centre("No audio output", r.cx(), r.y + 124.0, 240.0, Style::text(15.0, 600), text);
        ui.label_centre("Connect a device to hear sound", r.cx(), r.y + 146.0, 240.0, Style::text(12.0, 400), second);
        ui.unclip();
        return;
    };

    // ------------------------------------------------------------------------------- picture
    let key = sub(id("device"), hash_of(&o.id));
    let t = ui.anim_from(sub(key, 1), 0.0, 1.0, OPEN);
    let side = 96.0 * (0.86 + 0.14 * t);
    let art = Rect::centred(r.cx(), r.y + 66.0, side, side);
    ui.dl.soft(Rect::centred(art.cx(), art.bottom() - 2.0, 78.0, 9.0), 4.5, 7.0, rgba(0x000000, 0.34));
    portrait(ui, o, art, t.clamp(0.0, 1.0));
    ui.label_centre(&o.name, r.cx(), r.y + 132.0, WIDTH - 40.0, Style::text(15.0, 600), text);
    let state = if o.current { "In use" } else { "Connected" };
    let line = format!("{} · {state}", o.device);
    ui.label_centre(&line, r.cx(), r.y + 153.0, WIDTH - 36.0, Style::text(12.0, 400), second);

    if let Some(b) = battery {
        let fill = ui.anim_from(sub(key, 2), 0.0, b as f32 / 100.0, SMOOTH);
        let c = if b <= 15 { ui.th.warning } else { ui.th.positive };
        let track = ui.th.track;
        ui.dl.ring(Rect::centred(r.cx(), r.y + 187.0, 26.0, 26.0), 3.2, fill, c, track);
        ui.label_centre(&format!("{b} %"), r.cx(), r.y + 211.0, 80.0, Style::text(13.0, 600), text);
        ui.label_centre("Battery", r.cx(), r.y + 227.0, 80.0, Style::text(11.5, 400), second);
    }

    let mut y = r.y + head;
    // -------------------------------------------------------------------------------- volume
    ui.rule(r.x + 18.0, y, WIDTH - 36.0);
    let mute = Rect::centred(r.x + 32.0, y + 28.0, 30.0, 30.0);
    let res = ui.interact(id("device-mute"), mute);
    ui.dl.rect(mute, 15.0, fade(ui.th.press, res.glow));
    ui.symbol(volume_symbol(audio), mute.cx(), mute.cy(), 16.0, text);
    if res.clicked {
        out.push(Action::Mute(Flow::Output));
    }
    let level = if audio.muted { 0.0 } else { audio.volume };
    if let Some(v) =
        ui.slider(id("device-volume"), Rect::new(r.x + 56.0, y + 18.0, WIDTH - 56.0 - 62.0, 20.0), level, true)
    {
        out.push(Action::Volume(Flow::Output, v));
    }
    ui.label_right(
        &format!("{:.0} %", level * 100.0),
        r.right() - 18.0,
        y + 28.0,
        50.0,
        Style::text(12.0, 500).tabular(),
        second,
    );
    y += 56.0;
    ui.rule(r.x + 18.0, y, WIDTH - 36.0);

    // ------------------------------------------------------------------------------- outputs
    ui.label("Output", r.x + 20.0, y + 10.0, 200.0, Style::text(12.0, 600), second);
    y += 33.0;
    for o in audio.outputs.iter().filter(|o| o.ready).take(6) {
        let row = Rect::new(r.x + 10.0, y, WIDTH - 20.0, ROW);
        let k = sub(id("device-output"), hash_of(&o.id));
        let res = ui.row(k, row, 16.0, false);
        let g = if o.headphones { glyph::HEADPHONES } else { glyph::SPEAKER };
        ui.badge(sub(k, 3), row.x + 24.0, row.cy(), 30.0, g, o.current);
        ui.label_mid(&o.name, row.x + 48.0, row.cy() - 7.5, row.w - 62.0, Style::text(13.0, 600), text);
        ui.label_mid(&o.device, row.x + 48.0, row.cy() + 8.5, row.w - 62.0, Style::text(11.5, 400), second);
        if res.clicked && !o.current {
            out.push(Action::Endpoint(Flow::Output, o.id.clone()));
        }
        y += ROW;
    }
    if ui.button(id("device-settings"), Rect::new(r.x + 18.0, y + 10.0, WIDTH - 36.0, 34.0), "Sound settings", false) {
        out.push(Action::Dismiss);
        out.push(Action::Open("ms-settings:sound".into()));
    }
    ui.unclip();
}
