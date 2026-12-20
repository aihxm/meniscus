//! Pop-up menus for the dock and the menu bar.

use super::{Action, MARGIN, MenuItem};
use crate::renderer::draw::{Rect, fade};
use crate::renderer::materials::Glass;
use crate::renderer::text::{Style, TextEngine};
use crate::ui::{Ui, id, sub};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_ESCAPE, VK_RETURN, VK_SPACE};

const ROW: f32 = 28.0;
const GAP: f32 = 9.0;
const PAD: f32 = 6.0;
const TEXT: Style = Style::text(13.0, 400);
const HINT: Style = Style::text(12.0, 400);

#[derive(Default)]
pub struct State {
    pub items: Vec<MenuItem>,
    selected: Option<usize>,
}

impl State {
    pub fn new(items: Vec<MenuItem>) -> Self {
        Self { items, selected: None }
    }

    fn gutter(&self) -> f32 {
        if self.items.iter().any(|i| i.checked || i.icon.is_some()) { 26.0 } else { 10.0 }
    }

    /// Size of the slab, without the margin.
    pub fn size(&self, text: &mut TextEngine) -> (f32, f32) {
        let mut w: f32 = 150.0;
        let mut h = PAD * 2.0;
        for i in &self.items {
            h += if i.is_separator() { GAP } else { ROW };
            let label = text.line(&i.label, TEXT, 320.0).width.min(320.0);
            let hint = if i.hint.is_empty() { 0.0 } else { text.line(&i.hint, HINT, 200.0).width + 28.0 };
            w = w.max(label + hint + self.gutter() + 14.0 + PAD * 2.0);
        }
        (w.ceil(), h)
    }

    fn step(&mut self, by: i32) {
        let n = self.items.len() as i32;
        let mut i = self.selected.map_or(if by > 0 { -1 } else { n }, |i| i as i32);
        for _ in 0..n {
            i = (i + by).rem_euclid(n);
            if self.items[i as usize].enabled {
                self.selected = Some(i as usize);
                return;
            }
        }
    }
}

pub fn draw(ui: &mut Ui, st: &mut State, surface: (f32, f32), out: &mut Vec<Action>) {
    let r = Rect::new(MARGIN, MARGIN, surface.0 - MARGIN * 2.0, surface.1 - MARGIN * 2.0);
    ui.slab(r, 14.0, Glass::Thin, [0.0; 4], 1.0);
    ui.claim(r);

    match ui.arrow().1 {
        0 => {}
        d => st.step(d),
    }
    if ui.st.input.key(VK_ESCAPE) {
        // Only the menu. The panel it belongs to stays.
        out.push(Action::Toggle(super::Kind::Menu));
    }
    let confirm = ui.st.input.key(VK_RETURN) || ui.st.input.key(VK_SPACE);

    let gutter = st.gutter();
    let mut y = r.y + PAD;
    for (i, item) in st.items.iter().enumerate() {
        if item.is_separator() {
            ui.rule(r.x + PAD + 8.0, y + GAP * 0.5, r.w - PAD * 2.0 - 16.0);
            y += GAP;
            continue;
        }
        let row = Rect::new(r.x + PAD, y, r.w - PAD * 2.0, ROW);
        y += ROW;
        let res = ui.respond(sub(id("menu"), i as u64), row, false);
        if res.hovered && item.enabled {
            st.selected = Some(i);
        } else if st.selected == Some(i) && ui.st.input.inside && !res.hovered && ui.over(r) {
            st.selected = None;
        }
        let on = st.selected == Some(i) && item.enabled;
        if on {
            let c = ui.th.accent;
            ui.dl.rect(row, 9.0, c);
            ui.dl.border(row, 9.0, 0.8, [1.0, 1.0, 1.0, 0.28], [1.0, 1.0, 1.0, 0.04]);
        }
        let c = if on {
            ui.th.on_accent
        } else if item.enabled {
            ui.th.text
        } else {
            ui.th.text3
        };
        if item.checked {
            ui.tick(row.x + 13.0, row.cy(), c);
        } else if let Some(g) = item.icon {
            ui.symbol(g, row.x + 13.0, row.cy(), 13.0, c);
        }
        let hint = ui.width(&item.hint, HINT);
        ui.label_mid(&item.label, row.x + gutter, row.cy(), row.w - gutter - 10.0 - hint, TEXT, c);
        if !item.hint.is_empty() {
            ui.label_right(&item.hint, row.right() - 10.0, row.cy(), 200.0, HINT, fade(c, if on { 0.85 } else { 0.5 }));
        }
        if item.enabled
            && (res.clicked || (on && confirm))
            && let Some(a) = &item.action
        {
            out.push(Action::Dismiss);
            out.push(a.clone());
        }
    }
}
