//! Widgets for the Notification Centre and the desktop. They are plain drawing functions: a widget
//! that is not on screen costs nothing, because nobody calls it.

use super::{Action, Context, now_playing};
use crate::config::settings::Widget;
use crate::platform::calendar::{Day, wall_clock};
use crate::platform::weather::{Sky, sky};
use crate::renderer::animation::{Motion, SMOOTH};
use crate::renderer::draw::{Color, Rect, fade, mix, rgb, rgba};
use crate::renderer::materials::Glass;
use crate::renderer::text::Style;
use crate::ui::{Ui, glyph, sub};
use std::f32::consts::PI;

/// Edge of a small widget, and the space between two.
pub const SMALL: f32 = 164.0;
pub const GAP: f32 = 12.0;
pub const WIDTH: f32 = SMALL * 2.0 + GAP;
const RADIUS: f32 = 26.0;

const CAPTION: Style = Style::text(11.5, 600);
const NOTE: Style = Style::text(11.5, 400);
const NAME: Style = Style::text(12.0, 600);

pub fn height(w: Widget) -> f32 {
    match w {
        Widget::Music => now_playing::HEIGHT,
        _ => SMALL,
    }
}

/// Places for a list of widgets in two columns, relative to the top left corner, and the total height.
/// A small widget takes the first free half row, a wide one starts a new row.
pub fn arrange(list: &[Widget]) -> (Vec<Rect>, f32) {
    let mut out = Vec::with_capacity(list.len());
    let mut y = 0.0;
    let mut free: Option<f32> = None;
    for w in list {
        let h = height(*w);
        if w.wide() {
            out.push(Rect::new(0.0, y, WIDTH, h));
            y += h + GAP;
        } else if let Some(top) = free.take() {
            out.push(Rect::new(SMALL + GAP, top, SMALL, h));
        } else {
            out.push(Rect::new(0.0, y, SMALL, h));
            free = Some(y);
            y += h + GAP;
        }
    }
    (out, (y - GAP).max(0.0))
}

/// `calm` leaves out everything that would draw every second, for the desktop.
pub fn draw(ui: &mut Ui, cx: &Context, w: Widget, key: u64, r: Rect, calm: bool, out: &mut Vec<Action>) {
    match w {
        Widget::Clock => clock(ui, cx, key, r, calm),
        Widget::Calendar => calendar(ui, cx, key, r, out),
        Widget::Music => now_playing::card(ui, cx, key, r, RADIUS, out),
        Widget::Weather => weather(ui, cx, key, r, out),
        Widget::Battery => battery(ui, cx, key, r),
        Widget::System => system(ui, cx, key, r),
    }
}

fn pole(c: (f32, f32), turn: f32, d: f32) -> (f32, f32) {
    let a = turn * 2.0 * PI;
    (c.0 + a.sin() * d, c.1 - a.cos() * d)
}

fn clock(ui: &mut Ui, cx: &Context, key: u64, r: Rect, calm: bool) {
    ui.slab(r, RADIUS, Glass::Thin, [0.0; 4], 1.0);
    let face = Rect::centred(r.cx(), r.cy(), r.w - 24.0, r.h - 24.0);
    let radius = face.w * 0.5;
    ui.dl.shadow(Rect { y: face.y + 2.0, ..face }, radius, 4.0, rgba(0x000000, 0.22));
    ui.dl.glass(face, radius, Glass::Lens, fade(ui.th.lit, if ui.th.light { 0.5 } else { 0.06 }), 1.0);
    let c = (face.cx(), face.cy());
    let text = ui.th.text;
    for i in 0..60 {
        let t = i as f32 / 60.0;
        let hour = i % 5 == 0;
        if hour || face.w > 120.0 {
            let (w, l) = if hour { (2.0, 7.0) } else { (1.0, 3.5) };
            ui.dl.line(
                pole(c, t, radius - 7.0),
                pole(c, t, radius - 7.0 - l),
                w,
                fade(text, if hour { 0.85 } else { 0.28 }),
            );
        }
    }
    let (h, m, s) = wall_clock();
    let minute = (m as f32 + s.floor() / 60.0) / 60.0;
    let hour = ((h % 12) as f32 + minute) / 12.0;
    let hand = |ui: &mut Ui, t: f32, len: f32, w: f32, c2: Color| {
        ui.dl.line(c, pole(c, t, 11.0), w * 0.45, c2);
        ui.dl.line(pole(c, t, 11.0), pole(c, t, len), w, c2);
    };
    hand(ui, hour, radius * 0.52, 5.0, text);
    hand(ui, minute, radius * 0.80, 5.0, text);
    if !calm {
        // Counts up without ever turning back at twelve.
        let turns = (h * 60 + m) as f32 + s.floor() / 60.0;
        let t = ui.anim(sub(key, 1), turns, Motion(0.16, 0.62));
        let orange = rgb(0xFF9F0A);
        ui.dl.line(pole(c, t + 0.5, 12.0), pole(c, t, radius * 0.88), 1.6, orange);
        ui.dl.rect(Rect::centred(c.0, c.1, 6.0, 6.0), 3.0, orange);
        ui.again(1.0 - s.fract() + 0.01);
    } else {
        ui.dl.rect(Rect::centred(c.0, c.1, 5.0, 5.0), 2.5, text);
    }
    let _ = cx;
}

fn calendar(ui: &mut Ui, cx: &Context, key: u64, r: Rect, out: &mut Vec<Action>) {
    let res = ui.interact(key, r);
    ui.slab(r, RADIUS, Glass::Thin, fade(ui.th.lit, res.glow * 0.04), 1.0);
    let (text, second) = (ui.th.text, ui.th.text2);
    let today = Day::today();
    let red = rgb(0xFF453A);
    let x = r.x + 17.0;
    ui.label_mid(&today.weekday_name().to_uppercase(), x, r.y + 24.0, r.w - 34.0, CAPTION, red);
    ui.label_mid(&today.day.to_string(), x - 2.0, r.y + 54.0, 90.0, Style::text(38.0, 400), text);
    let list: Vec<_> = cx.sys.appointments.iter().filter(|a| a.day == today).collect();
    if list.is_empty() {
        ui.label_mid("No appointments", x, r.bottom() - 34.0, r.w - 34.0, NOTE, second);
        ui.label_mid("today", x, r.bottom() - 19.0, r.w - 34.0, NOTE, second);
    }
    for (i, a) in list.iter().take(2).enumerate() {
        let y = r.y + 92.0 + i as f32 * 33.0;
        let accent = ui.th.accent;
        ui.dl.rect(Rect::new(x, y, 3.0, 27.0), 1.5, accent);
        ui.label_mid(&a.title, x + 10.0, y + 7.0, r.w - 44.0, Style::text(11.5, 600), text);
        let when = if a.time.is_empty() { "All day" } else { &a.time };
        ui.label_mid(when, x + 10.0, y + 21.0, r.w - 44.0, Style::text(10.5, 400), second);
    }
    ui.focus_ring(r, RADIUS, res.focused);
    if res.clicked {
        out.push(Action::Open("outlookcal:".into()));
    }
}

/// Sun, moon, clouds and what falls out of them, from simple shapes.
pub fn sky_picture(ui: &mut Ui, kind: Sky, day: bool, cx: f32, cy: f32, s: f32) {
    let u = s / 20.0;
    let at = |x: f32, y: f32, w: f32, h: f32| Rect::centred(cx + x * u, cy + y * u, w * u, h * u);
    let sun = |ui: &mut Ui, x: f32, y: f32, d: f32| {
        let r = at(x, y, d, d);
        if day {
            ui.dl.soft(r.scaled(1.2), r.w * 0.6, d * u * 0.22, rgba(0xFFC940, 0.35));
            ui.dl.gradient(r, r.w * 0.5, rgb(0xFFE27A), rgb(0xFFB020));
        } else {
            ui.dl.gradient(r, r.w * 0.5, rgb(0xF4F6FF), rgb(0xB9C4E6));
            ui.dl.rect(at(x - d * 0.12, y - d * 0.1, d * 0.2, d * 0.2), d * u * 0.1, rgba(0x8E9BC4, 0.5));
        }
    };
    let cloud = |ui: &mut Ui, y: f32, dark: f32| {
        let (top, low) = (mix(rgb(0xFFFFFF), rgb(0x9AA3B2), dark), mix(rgb(0xD3DAE6), rgb(0x6B7484), dark));
        ui.dl.gradient(at(-3.0, y - 1.5, 7.5, 7.5), 3.75 * u, top, low);
        ui.dl.gradient(at(1.8, y - 3.2, 9.5, 9.5), 4.75 * u, top, low);
        ui.dl.gradient(at(0.0, y + 1.2, 16.0, 6.0), 3.0 * u, mix(top, low, 0.35), low);
    };
    match kind {
        Sky::Clear => sun(ui, 0.0, 0.0, 12.5),
        Sky::Partly => {
            sun(ui, 4.0, -3.5, 9.5);
            cloud(ui, 2.5, 0.0);
        }
        Sky::Cloudy => cloud(ui, 0.0, 0.25),
        Sky::Fog => {
            for (i, w) in [12.0, 16.0, 10.0].into_iter().enumerate() {
                ui.dl.rect(at((i as f32 - 1.0) * 1.2, i as f32 * 4.0 - 4.0, w, 2.0), u, rgba(0xD3DAE6, 0.9));
            }
        }
        Sky::Rain | Sky::Storm | Sky::Snow => {
            cloud(ui, -2.5, if kind == Sky::Storm { 0.7 } else { 0.4 });
            for i in 0..3 {
                let x = i as f32 * 4.6 - 4.6;
                match kind {
                    Sky::Snow => ui.dl.rect(at(x, 5.5 + (i % 2) as f32 * 2.0, 2.2, 2.2), 1.1 * u, rgb(0xFFFFFF)),
                    _ => {
                        let a = (cx + (x + 0.8) * u, cy + (4.2 + (i % 2) as f32) * u);
                        ui.dl.line(a, (a.0 - 1.2 * u, a.1 + 3.6 * u), 1.4 * u, rgb(0x5AB8FF));
                    }
                }
            }
            if kind == Sky::Storm {
                let p = |x: f32, y: f32| (cx + x * u, cy + y * u);
                for (a, b) in [(p(1.5, 1.0), p(-0.8, 5.0)), (p(-0.8, 5.0), p(1.6, 5.0)), (p(1.6, 5.0), p(-0.6, 9.0))] {
                    ui.dl.line(a, b, 1.5 * u, rgb(0xFFD60A));
                }
            }
        }
    }
}

fn weather(ui: &mut Ui, cx: &Context, key: u64, r: Rect, out: &mut Vec<Action>) {
    let res = ui.interact(key, r);
    let Some(w) = &cx.sys.weather else {
        ui.slab(r, RADIUS, Glass::Thin, fade(ui.th.lit, res.glow * 0.04), 1.0);
        let (text, second) = (ui.th.text, ui.th.text2);
        sky_picture(ui, Sky::Partly, true, r.x + 46.0, r.cy(), 44.0);
        let named = !cx.cfg.widgets.place.is_empty();
        let (a, b) = if named {
            ("The weather is not available", "Meniscus tries again later")
        } else {
            ("Weather needs a place", "Choose one in the widget settings")
        };
        ui.label_mid(a, r.x + 88.0, r.cy() - 9.0, r.w - 104.0, NAME, text);
        ui.label_mid(b, r.x + 88.0, r.cy() + 9.0, r.w - 104.0, NOTE, second);
        ui.focus_ring(r, RADIUS, res.focused);
        if res.clicked {
            out.push(Action::Settings(super::settings::PAGE_WIDGETS));
        }
        return;
    };
    let (kind, words) = sky(w.code);
    let (a, b) = match (kind, w.day) {
        (_, false) => (0x101B3C, 0x2C3B74),
        (Sky::Clear | Sky::Partly, _) => (0x14519C, 0x2B7AB8),
        (Sky::Snow | Sky::Fog, _) => (0x4B6480, 0x62798F),
        _ => (0x2F4157, 0x566B83),
    };
    let s = ui.th.shadow;
    ui.dl.shadow(Rect { y: r.y + 5.0, ..r }, RADIUS, 9.0, rgba(0x000000, s * 0.5));
    ui.dl.liquid(r, RADIUS, rgba(a, 0.88), rgba(b, 1.0), 1.0);
    // Sky colours carry white letters in both appearances.
    let (text, second) = (rgba(0xFFFFFF, 0.98), rgba(0xFFFFFF, 0.78));
    let x = r.x + 18.0;
    ui.label_mid(&w.place, x, r.y + 24.0, 150.0, NAME, text);
    ui.label_mid(&format!("{:.0}°", w.temperature), x - 2.0, r.y + 54.0, 120.0, Style::text(38.0, 300), text);
    sky_picture(ui, kind, w.day, r.right() - 34.0, r.y + 27.0, 26.0);
    ui.label_right(words, r.right() - 18.0, r.y + 50.0, 150.0, NAME, text);
    let line = format!("H {:.0}°  L {:.0}°  ·  Rain {} %", w.high, w.low, w.rain);
    ui.label_right(&line, r.right() - 18.0, r.y + 66.0, 190.0, NOTE, second);
    let step = (r.w - 36.0) / w.hours.len().max(1) as f32;
    ui.dl.rect(Rect::new(x, r.y + 84.0, r.w - 36.0, 1.0 / ui.dl.scale), 0.0, rgba(0xFFFFFF, 0.25));
    for (i, (h, t, code)) in w.hours.iter().enumerate() {
        let c = x + step * (i as f32 + 0.5);
        ui.label_centre(&format!("{h:02}"), c, r.y + 98.0, step, Style::rounded(10.5, 500).tabular(), second);
        sky_picture(ui, sky(*code).0, (7..20).contains(h), c, r.y + 119.0, 18.0);
        ui.label_centre(&format!("{t:.0}°"), c, r.y + 142.0, step, Style::rounded(12.0, 600), text);
    }
    if res.clicked {
        out.push(Action::Open("msnweather:".into()));
    }
}

/// Ring with a symbol inside and a value below.
fn gauge(ui: &mut Ui, key: u64, c: (f32, f32), d: f32, value: Option<f32>, symbol: &str, colour: Color) {
    let (text, track) = (ui.th.text, ui.th.track);
    let v = ui.anim_from(key, 0.0, value.unwrap_or(0.0), SMOOTH);
    ui.dl.ring(Rect::centred(c.0, c.1, d, d), d * 0.115, v.clamp(0.0, 1.0), colour, track);
    ui.symbol(symbol, c.0, c.1, d * 0.36, if value.is_some() { text } else { ui.th.text3 });
}

fn battery(ui: &mut Ui, cx: &Context, key: u64, r: Rect) {
    ui.slab(r, RADIUS, Glass::Thin, [0.0; 4], 1.0);
    let cells = super::control_centre::batteries(cx);
    let (text, second) = (ui.th.text, ui.th.text2);
    if cells.is_empty() {
        ui.symbol(glyph::PLUG, r.x + 30.0, r.y + 32.0, 24.0, second);
        ui.label_mid("No batteries", r.x + 17.0, r.bottom() - 48.0, r.w - 30.0, NAME, text);
        ui.label_mid("This PC runs on mains", r.x + 17.0, r.bottom() - 32.0, r.w - 30.0, NOTE, second);
        ui.label_mid("power", r.x + 17.0, r.bottom() - 18.0, r.w - 30.0, NOTE, second);
        return;
    }
    let one = cells.len() == 1;
    for i in 0..4 {
        let c = if one {
            (r.cx(), r.cy() - 10.0)
        } else {
            (r.x + r.w * (0.28 + 0.44 * (i % 2) as f32), r.y + r.h * (0.25 + 0.46 * (i / 2) as f32))
        };
        let Some((name, percent, charging, g)) = cells.get(i) else {
            if one {
                return;
            }
            gauge(ui, sub(key, i as u64), c, 46.0, None, "", second);
            continue;
        };
        let colour = if *percent <= 15 && !charging { ui.th.warning } else { ui.th.positive };
        gauge(ui, sub(key, i as u64), c, if one { 84.0 } else { 46.0 }, Some(*percent as f32 / 100.0), g, colour);
        let y = c.1 + if one { 56.0 } else { 34.0 };
        ui.label_centre(
            &format!("{percent} %"),
            c.0,
            y,
            70.0,
            Style::rounded(if one { 15.0 } else { 11.5 }, 600),
            text,
        );
        if one {
            ui.label_centre(name, c.0, y + 17.0, r.w - 24.0, NOTE, second);
        }
    }
}

fn system(ui: &mut Ui, cx: &Context, key: u64, r: Rect) {
    ui.slab(r, RADIUS, Glass::Thin, [0.0; 4], 1.0);
    ui.st.wants_load = true;
    ui.again(2.0);
    let l = cx.sys.load;
    let (text, second, track) = (ui.th.text, ui.th.text2, ui.th.track);
    let disk = if l.disk_total > 0.0 { 1.0 - l.disk_free / l.disk_total } else { 0.0 };
    let rows = [
        (glyph::PROCESSOR, "Processor", l.cpu, format!("{:.0} %", l.cpu * 100.0), rgb(0x0A84FF)),
        (glyph::RAM, "Memory", l.memory, format!("{:.1} GB", l.memory_used), rgb(0x30D158)),
        (glyph::DRIVE, "Drive", disk, format!("{:.0} GB free", l.disk_free), rgb(0xFF9F0A)),
    ];
    let x = r.x + 17.0;
    let w = r.w - 34.0;
    for (i, (g, name, v, shown, colour)) in rows.into_iter().enumerate() {
        let y = r.y + 26.0 + i as f32 * 46.0;
        ui.symbol(g, x + 7.0, y, 13.0, second);
        ui.label_mid(name, x + 20.0, y, 70.0, Style::text(11.5, 600), text);
        ui.label_right(&shown, x + w, y, 80.0, Style::rounded(11.5, 500).tabular(), second);
        let bar = Rect::new(x, y + 14.0, w, 5.0);
        ui.dl.rect(bar, 2.5, track);
        let v = ui.anim(sub(key, i as u64), v, SMOOTH).clamp(0.0, 1.0);
        ui.dl.gradient(Rect { w: (bar.w * v).max(5.0), ..bar }, 2.5, mix(colour, rgb(0xFFFFFF), 0.25), colour);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widgets_fill_two_columns_without_overlapping() {
        use Widget::*;
        for list in
            [vec![], vec![Clock], vec![Clock, Music, Calendar], vec![Clock, Calendar, Music, System, Weather, Battery]]
        {
            let (places, h) = arrange(&list);
            assert_eq!(places.len(), list.len());
            for (i, a) in places.iter().enumerate() {
                assert!(a.right() <= WIDTH + 0.01 && a.bottom() <= h + 0.01);
                for b in &places[i + 1..] {
                    let apart = a.right() <= b.x || b.right() <= a.x || a.bottom() <= b.y || b.bottom() <= a.y;
                    assert!(apart, "{a:?} {b:?}");
                }
            }
        }
        // A small one after a wide one moves up into the free half.
        let (p, _) = arrange(&[Clock, Music, Calendar]);
        assert_eq!((p[2].x, p[2].y), (SMALL + GAP, 0.0));
    }
}
