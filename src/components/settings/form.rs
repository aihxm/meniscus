//! Rows, groups and cards the pages are made of.

use super::*;

/// Lays out labelled rows below each other in a rounded group.
pub(super) struct Form {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) w: f32,
    pub(super) first: bool,
    /// Height of a row.
    pub(super) row: f32,
}

impl Form {
    pub(super) fn group(&mut self, ui: &mut Ui, rows: usize) {
        self.boxed(ui, rows as f32 * self.row);
    }

    pub(super) fn boxed(&mut self, ui: &mut Ui, h: f32) {
        if !self.first {
            self.y += 14.0;
        }
        let r = Rect::new(self.x, self.y, self.w, h);
        let c = if ui.th.light { rgba(0xFFFFFF, 0.42) } else { rgba(0xFFFFFF, 0.055) };
        ui.dl.rect(r, 16.0, c);
        ui.dl.border(r, 16.0, 0.8, rgba(0xFFFFFF, if ui.th.light { 0.55 } else { 0.10 }), rgba(0xFFFFFF, 0.02));
        self.first = true;
    }

    /// Draws the label and returns the row.
    pub(super) fn row(&mut self, ui: &mut Ui, name: &str, note: &str) -> Rect {
        let r = Rect::new(self.x, self.y, self.w, self.row);
        if !self.first {
            ui.rule(r.x + 16.0, r.y, r.w - 32.0);
        }
        self.first = false;
        self.y += self.row;
        let (text, second) = (ui.th.text, ui.th.text2);
        if note.is_empty() {
            ui.label_mid(name, r.x + 16.0, r.cy(), 300.0, NAME, text);
        } else {
            ui.label_mid(name, r.x + 16.0, r.cy() - 8.5, 300.0, NAME, text);
            ui.label_mid(note, r.x + 16.0, r.cy() + 9.5, 330.0, NOTE, second);
        }
        r
    }

    pub(super) fn switch(&mut self, ui: &mut Ui, name: &str, note: &str, on: bool) -> bool {
        let r = self.row(ui, name, note);
        ui.switch(id(name), r.right() - 16.0, r.cy(), on)
    }

    pub(super) fn slider(&mut self, ui: &mut Ui, name: &str, note: &str, value: f32, shown: &str) -> Option<f32> {
        let r = self.row(ui, name, note);
        let second = ui.th.text2;
        ui.label_right(shown, r.right() - 16.0, r.cy(), 60.0, Style::text(12.0, 500).tabular(), second);
        ui.slider(id(name), Rect::new(r.right() - 250.0, r.cy() - 10.0, 176.0, 20.0), value, true)
    }

    pub(super) fn segments(
        &mut self,
        ui: &mut Ui,
        name: &str,
        note: &str,
        options: &[&str],
        current: usize,
        w: f32,
    ) -> Option<usize> {
        let r = self.row(ui, name, note);
        ui.segments(id(name), Rect::new(r.right() - 16.0 - w, r.cy() - 14.0, w, 28.0), options, current)
    }

    pub(super) fn button(&mut self, ui: &mut Ui, name: &str, note: &str, button: &str) -> bool {
        let r = self.row(ui, name, note);
        let w = ui.width(button, Style::text(13.0, 600)) + 32.0;
        ui.button(id(name), Rect::new(r.right() - 16.0 - w, r.cy() - 14.0, w, 28.0), button, false)
    }

    pub(super) fn value(&mut self, ui: &mut Ui, name: &str, note: &str, value: &str) {
        let r = self.row(ui, name, note);
        let second = ui.th.text2;
        ui.label_right(value, r.right() - 16.0, r.cy(), 270.0, Style::text(12.0, 500), second);
    }
}

pub(super) fn percent(v: f32) -> String {
    format!("{:.0} %", v * 100.0)
}

/// Rounded picture with a name below. Returns true when clicked.
pub(super) fn card(ui: &mut Ui, key: u64, r: Rect, name: &str, on: bool, paint: impl FnOnce(&mut Ui, Rect)) -> bool {
    let res = ui.interact(key, Rect { h: r.h + 26.0, ..r });
    let t = ui.smooth(sub(key, 1), on);
    let pic = r.scaled(1.0 + 0.012 * res.glow);
    ui.dl.shadow(Rect { y: pic.y + 2.0, ..pic }, 14.0, 4.0, rgba(0x000000, 0.28));
    paint(ui, pic);
    ui.dl.border(pic, 14.0, 0.8, rgba(0xFFFFFF, 0.30), rgba(0xFFFFFF, 0.06));
    let accent = ui.th.accent;
    if t > 0.01 {
        ui.dl.border(pic.inset(-3.5), 17.5, 2.0, fade(accent, t), fade(accent, t));
    }
    ui.focus_ring(pic.inset(-3.5), 17.5, res.focused && !on);
    let c = mix(ui.th.text2, ui.th.text, t.max(res.glow));
    ui.label_centre(name, r.cx(), r.bottom() + 15.0, r.w, Style::text(12.0, 600), c);
    res.clicked && !on
}

/// Small picture of a wallpaper, rendered by the same shader as the real one.
pub(super) fn scene_picture(ui: &mut Ui, r: Rect, scene: Scene, tone: Tone) {
    // Pictures are stored square, so their real shape is part of the key.
    let path = format!("scene:{scene:?}:{tone:?}:{:.0}", r.w / r.h * 20.0);
    let key = hash_of(&path);
    match ui.icons.get(key) {
        Some(i) => ui.dl.icon(i, r, 14.0, [1.0; 4]),
        None => {
            ui.missing.push((key, path));
            let p = palette(tone);
            ui.dl.gradient(r, 14.0, p[1], p[0]);
        }
    }
}
