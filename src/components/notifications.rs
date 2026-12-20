//! Banners from Meniscus itself: devices, battery, errors. Windows shows the banners of other programs,
//! the Notification Centre collects both.

use super::centre::Message;
use super::{Action, MARGIN};
use crate::renderer::animation::{CLOSE, OPEN};
use crate::renderer::draw::{Rect, fade, rgba};
use crate::renderer::materials::Glass;
use crate::renderer::text::Style;
use crate::ui::{Ui, glyph, id, sub};
use std::time::{Duration, Instant};

pub const WIDTH: f32 = 344.0;
const HEIGHT: f32 = 70.0;
const GAP: f32 = 10.0;
pub const MAX: usize = 3;
const LIFETIME: Duration = Duration::from_millis(5200);

pub struct Toast {
    id: u64,
    /// Its number in the Notification Centre.
    message: u64,
    symbol: &'static str,
    title: String,
    body: String,
    action: Option<Action>,
    button: Option<(String, Action)>,
    until: Instant,
    closing: bool,
}

#[derive(Default)]
pub struct State {
    pub list: Vec<Toast>,
    next: u64,
    /// The pointer rests on the stack, nothing disappears meanwhile.
    hold: bool,
}

pub fn size() -> (f32, f32) {
    (WIDTH + MARGIN * 2.0, (HEIGHT + GAP) * MAX as f32 + MARGIN * 2.0)
}

impl State {
    pub fn push(&mut self, m: &Message) {
        let (message, symbol, title, body, action) =
            (m.id, m.symbol, m.title.clone(), m.body.clone(), m.action.clone());
        let button = m.buttons.first().cloned();
        // The same message again only extends the one on screen.
        if let Some(t) = self.list.iter_mut().find(|t| !t.closing && t.title == title) {
            t.body = body;
            t.message = message;
            (t.action, t.button) = (action, button);
            t.until = Instant::now() + LIFETIME;
            return;
        }
        self.next += 1;
        self.list.insert(
            0,
            Toast {
                id: self.next,
                message,
                symbol,
                title,
                body,
                action,
                button,
                until: Instant::now() + LIFETIME,
                closing: false,
            },
        );
        for t in self.list.iter_mut().skip(MAX) {
            t.closing = true;
        }
    }

    /// Time until the next notification has to leave, or `None` when nothing is waiting.
    pub fn expire(&mut self) -> Option<Duration> {
        let now = Instant::now();
        let mut next: Option<Duration> = None;
        for t in self.list.iter_mut().filter(|t| !t.closing) {
            if self.hold {
                t.until = t.until.max(now + Duration::from_millis(1500));
            }
            if t.until <= now {
                t.closing = true;
            } else {
                let left = t.until - now;
                next = Some(next.map_or(left, |n| n.min(left)));
            }
        }
        next
    }
}

pub fn draw(ui: &mut Ui, st: &mut State, out: &mut Vec<Action>) {
    let mut slot = 0;
    let mut gone = Vec::new();
    let mut hold = false;
    let (text, second) = (ui.th.text, ui.th.text2);
    for t in &mut st.list {
        let key = sub(id("toast"), t.id);
        let show = ui.anim_from(sub(key, 1), 0.0, (!t.closing) as u32 as f32, if t.closing { CLOSE } else { OPEN });
        let y = ui.anim(sub(key, 2), slot as f32 * (HEIGHT + GAP), OPEN);
        if !t.closing {
            slot += 1;
        }
        if t.closing && show < 0.01 {
            gone.push(t.id);
            continue;
        }
        let r = Rect::new(MARGIN + (1.0 - show) * 46.0, MARGIN + y, WIDTH, HEIGHT);
        let a = show.clamp(0.0, 1.0);
        ui.slab(r, 22.0, Glass::Thin, [0.0; 4], a);
        let before = ui.dl.set_opacity(a);
        let res = ui.respond(key, r, false);
        hold |= res.hovered;
        let badge = Rect::centred(r.x + 36.0, r.cy(), 40.0, 40.0);
        ui.plate(badge, 1.0);
        ui.symbol(t.symbol, badge.cx(), badge.cy(), 18.0, if ui.th.light { second } else { rgba(0xFFFFFF, 0.95) });
        let max = r.w - 68.0 - 18.0 - 18.0 * res.glow;
        let mut room = max;
        if let Some((name, action)) = t.button.clone() {
            let w = (ui.width(&name, Style::text(12.0, 600)) + 26.0).min(120.0);
            let b = Rect::new(r.right() - 14.0 - w, r.cy() - 1.0, w, 24.0);
            room -= w + 4.0;
            if ui.button(sub(key, 4), b, "", true) {
                (t.action, t.closing) = (None, true);
                out.push(Action::Forget(Vec::new(), vec![t.message]));
                out.push(action);
                ui.keep_moving();
            }
            let c = ui.th.on_accent;
            ui.label_centre(&name, b.cx(), b.cy(), w - 12.0, Style::text(12.0, 600), c);
        }
        ui.label_mid(&t.title, r.x + 68.0, r.cy() - 10.0, max, Style::text(13.0, 600), text);
        ui.label_mid(&t.body, r.x + 68.0, r.cy() + 10.0, room, Style::text(12.0, 400), second);
        let x = Rect::centred(r.right() - 20.0, r.y + 18.0, 20.0, 20.0);
        let close = ui.respond(sub(key, 3), x, false);
        ui.symbol(glyph::CLOSE, x.cx(), x.cy(), 9.0, fade(second, res.glow.max(close.glow)));
        ui.dl.set_opacity(before);
        if close.clicked || res.clicked {
            t.closing = true;
            ui.keep_moving();
            // Read is read, it need not wait in the centre any more.
            out.push(Action::Forget(Vec::new(), vec![t.message]));
        }
        if res.clicked && !close.clicked {
            out.extend(t.action.take());
        }
        ui.claim(r);
    }
    st.hold = hold;
    st.list.retain(|t| !gone.contains(&t.id));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_messages_merge_and_old_ones_leave() {
        let mut s = State::default();
        let message = |title: &str, body: &str| Message {
            id: 0,
            symbol: glyph::INFO,
            title: title.into(),
            body: body.into(),
            at: 0,
            action: None,
            buttons: Vec::new(),
        };
        s.push(&message("A", "1"));
        s.push(&message("A", "2"));
        assert_eq!(s.list.len(), 1);
        assert_eq!(s.list[0].body, "2");
        for t in ["B", "C", "D"] {
            s.push(&message(t, ""));
        }
        assert_eq!(s.list.iter().filter(|t| !t.closing).count(), MAX);
        assert!(s.expire().is_some_and(|d| d <= LIFETIME));
    }
}
