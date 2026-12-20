//! The music card: liquid glass in the colours of the cover. Used by the pull-down bar, the
//! Notification Centre and the desktop.

use super::{Action, Context};
use crate::platform::media::{ART_KEY, Command, NowPlaying};
use crate::renderer::draw::{Rect, fade, rgba};
use crate::renderer::materials::Glass;
use crate::renderer::text::Style;
use crate::ui::{Ui, glyph, sub};

pub const HEIGHT: f32 = 124.0;

const TITLE: Style = Style::text(15.0, 600);
const SUB: Style = Style::text(12.0, 400);
const TIME: Style = Style::rounded(10.5, 500).tabular();

/// Cover, or a note on a plate when there is none.
pub fn cover(ui: &mut Ui, m: Option<&NowPlaying>, r: Rect, radius: f32) {
    match m.filter(|m| m.has_art).and_then(|_| ui.icons.get(ART_KEY)) {
        Some(i) => {
            ui.dl.shadow(Rect { y: r.y + 2.0, ..r }, radius, 5.0, rgba(0x000000, 0.36));
            ui.dl.icon(i, r, radius, [1.0; 4]);
            ui.dl.border(r, radius, 0.8, rgba(0xFFFFFF, 0.30), rgba(0xFFFFFF, 0.06));
        }
        None => {
            let (track, second) = (ui.th.track, ui.th.text2);
            ui.dl.rect(r, radius, track);
            ui.symbol(glyph::MUSIC, r.cx(), r.cy(), r.w * 0.40, second);
        }
    }
}

/// Glass for music: coloured while there is a cover, plain otherwise.
pub fn body(ui: &mut Ui, m: Option<&NowPlaying>, r: Rect, radius: f32) {
    match m.filter(|m| m.has_art) {
        Some(m) => {
            let s = ui.th.shadow;
            ui.dl.shadow(Rect { y: r.y + 5.0, ..r }, radius, 9.0, rgba(0x000000, s * 0.5));
            let [x, y] = m.tones.map(|t| carrying(t, ui.th.light));
            ui.dl.liquid(r, radius, [x[0], x[1], x[2], 0.86], [y[0], y[1], y[2], 1.0], 1.0);
        }
        None => ui.slab(r, radius, Glass::Thin, [0.0; 4], 1.0),
    }
}

/// A colour of the cover, dark enough for white letters or light enough for black ones.
pub fn carrying(c: [f32; 3], light: bool) -> [f32; 3] {
    // Relative luminance of sRGB colours, as the rules for readable text define it.
    let linear = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    let luminance = |c: &[f32; 3]| 0.2126 * linear(c[0]) + 0.7152 * linear(c[1]) + 0.0722 * linear(c[2]);
    let mut c = c;
    for _ in 0..24 {
        let l = luminance(&c);
        if light && l < 0.42 {
            c = c.map(|v| v + (1.0 - v) * 0.12);
        } else if !light && l > 0.11 {
            c = c.map(|v| v * 0.92);
        } else {
            break;
        }
    }
    c
}

/// Text on the coloured glass. Dark covers want white letters in the light appearance as well.
pub fn ink(ui: &Ui, m: Option<&NowPlaying>) -> (crate::renderer::draw::Color, crate::renderer::draw::Color) {
    match m.filter(|m| m.has_art) {
        Some(_) if !ui.th.light => (rgba(0xFFFFFF, 0.97), rgba(0xFFFFFF, 0.72)),
        _ => (ui.th.text, ui.th.text2),
    }
}

pub fn clock(seconds: f32) -> String {
    let s = seconds.max(0.0) as u32;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// Line with the position, and the times below it. Dragging jumps in the track where that is allowed.
pub fn progress(ui: &mut Ui, m: &NowPlaying, key: u64, r: Rect, out: &mut Vec<Action>) {
    if m.length < 1.0 {
        return;
    }
    let (text, second) = ink(ui, Some(m));
    let at = m.elapsed();
    let line = Rect::new(r.x, r.y, r.w, 12.0);
    let mut shown = at;
    if m.can_seek {
        if let Some(v) = ui.slider(sub(key, 1), line, at / m.length, false) {
            shown = v * m.length;
            // Programs stutter when they are sent through the track, so only the end of a drag counts.
            if ui.st.input.released.is_some() || !ui.st.input.keys.is_empty() || ui.st.input.wheel != 0.0 {
                out.push(Action::Media(Command::Seek(shown)));
            }
        }
    } else {
        let track = ui.th.track;
        let bar = Rect::new(line.x, line.cy() - 2.0, line.w, 4.0);
        ui.dl.rect(bar, 2.0, track);
        ui.dl.rect(Rect { w: (bar.w * at / m.length).max(4.0), ..bar }, 2.0, text);
    }
    let y = line.bottom() + 6.0;
    ui.label_mid(&clock(shown), r.x, y, 60.0, TIME, second);
    ui.label_right(&format!("-{}", clock(m.length - shown)), r.right(), y, 60.0, TIME, second);
    if m.playing {
        ui.again(1.0 - at.fract() + 0.02);
    }
}

/// Previous, play or pause, next.
pub fn controls(
    ui: &mut Ui,
    m: Option<&NowPlaying>,
    key: u64,
    cx: f32,
    cy: f32,
    pitch: f32,
    size: f32,
    out: &mut Vec<Action>,
) {
    let (text, _) = ink(ui, m);
    let off = ui.th.text3;
    let playing = m.is_some_and(|m| m.playing);
    let list = [
        (glyph::PREVIOUS, Command::Previous, size * 0.72, m.is_some_and(|m| m.can_return)),
        (if playing { glyph::PAUSE } else { glyph::PLAY }, Command::Toggle, size, m.is_some()),
        (glyph::NEXT, Command::Next, size * 0.72, m.is_some_and(|m| m.can_skip)),
    ];
    for (i, (g, command, size, on)) in list.into_iter().enumerate() {
        let b = Rect::centred(cx + (i as f32 - 1.0) * pitch, cy, 34.0, 34.0);
        let res = ui.interact(sub(key, 20 + i as u64), b);
        if on {
            let press = ui.smooth(sub(key, 30 + i as u64), res.held);
            if res.glow > 0.01 {
                ui.dl.glass(b.scaled(1.0 - 0.06 * press), 17.0, Glass::Lens, [0.0; 4], res.glow);
            }
            ui.symbol(g, b.cx(), b.cy(), size * (1.0 - 0.08 * press), text);
        } else {
            ui.symbol(g, b.cx(), b.cy(), size, off);
        }
        ui.focus_ring(b, 17.0, res.focused);
        if res.clicked && on {
            out.push(Action::Media(command));
        }
    }
}

/// The whole card. Works from about 280 x 112 upwards.
pub fn card(ui: &mut Ui, cx: &Context, key: u64, r: Rect, radius: f32, out: &mut Vec<Action>) {
    let m = cx.sys.media.as_ref();
    body(ui, m, r, radius);
    let (text, second) = ink(ui, m);
    let side = r.h - 30.0;
    let art = Rect::new(r.x + 15.0, r.y + 15.0, side, side);
    cover(ui, m, art, 12.0);
    let x = art.right() + 15.0;
    let w = r.right() - 16.0 - x;
    let Some(m) = m else {
        ui.label_mid("Nothing is playing", x, r.cy() - 9.0, w, TITLE, text);
        ui.label_mid("Music and videos show up here", x, r.cy() + 10.0, w, SUB, second);
        return;
    };
    let timed = m.length >= 1.0;
    let top = if timed { r.y + 23.0 } else { r.y + r.h * 0.5 - 26.0 };
    ui.label_mid(&m.title, x, top, w, TITLE, text);
    let line = match (m.artist.is_empty(), m.album.is_empty()) {
        (false, false) if m.album != m.title => format!("{} — {}", m.artist, m.album),
        (false, _) => m.artist.clone(),
        _ => m.album.clone(),
    };
    // The album only when both fit.
    let line = if ui.width(&line, SUB) > w && !m.artist.is_empty() { m.artist.clone() } else { line };
    ui.label_mid(&line, x, top + 17.0, w, SUB, second);
    controls(ui, Some(m), key, x + w * 0.5, top + 43.0, 44.0, 21.0, out);
    progress(ui, m, key, Rect::new(x, r.bottom() - 36.0, w, 12.0), out);
}

/// Three bars that dance while music plays and rest otherwise. Drawn from a few poses a second.
pub fn bars(ui: &mut Ui, m: &NowPlaying, key: u64, cx: f32, cy: f32, c: crate::renderer::draw::Color) {
    let t = (m.read.elapsed().as_secs_f32() * 2.5) as u64;
    for i in 0..3u64 {
        let pose = (crate::ui::sub(i + 1, t) % 100) as f32 / 100.0;
        let h = ui.smooth_to(sub(key, 40 + i), if m.playing { 4.0 + 8.0 * pose } else { 3.0 });
        ui.dl.rect(Rect::centred(cx + (i as f32 - 1.0) * 4.5, cy, 2.6, h), 1.3, fade(c, 0.95));
    }
    if m.playing {
        ui.again(0.4);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::themes::contrast;

    #[test]
    fn every_cover_carries_its_text() {
        for c in
            [[1.0, 1.0, 1.0], [0.92, 0.9, 0.1], [0.0, 0.0, 0.0], [0.9, 0.05, 0.05], [0.1, 0.2, 0.9], [0.5, 0.5, 0.5]]
        {
            let dark = carrying(c, false);
            assert!(contrast([1.0; 4], [dark[0], dark[1], dark[2], 1.0]) > 6.0, "{c:?} {dark:?}");
            let light = carrying(c, true);
            assert!(contrast([0.0, 0.0, 0.0, 1.0], [light[0], light[1], light[2], 1.0]) > 8.0, "{c:?} {light:?}");
        }
    }

    #[test]
    fn times_read_like_a_player() {
        assert_eq!((clock(74.9), clock(3723.0)), ("1:14".into(), "1:02:03".into()));
    }
}
