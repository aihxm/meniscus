//! The Notification Centre: messages grouped by program above a column of widgets. Also home of the
//! board that shows the same widgets on the desktop.

use super::{Action, Context, MARGIN, edit, widgets};
use crate::config::settings::{Consent, Widget};
use crate::platform::calendar::{self, Day};
use crate::platform::notices::Notice;
use crate::renderer::animation::{MORPH, OPEN, SMOOTH, SNAP};
use crate::renderer::draw::{Rect, fade, rgba};
use crate::renderer::materials::Glass;
use crate::renderer::text::Style;
use crate::ui::{Ui, glyph, hash_of, id, sub};
use std::collections::HashSet;
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_ESCAPE, VK_NEXT, VK_PRIOR, VK_UP};

pub const WIDTH: f32 = widgets::WIDTH;
const CARD: f32 = 72.0;
const GAP: f32 = 10.0;
const HEAD: f32 = 30.0;
/// Room for the buttons of a message.
const BUTTONS: f32 = 42.0;

const APP: Style = Style::text(12.0, 600);
const TITLE: Style = Style::text(13.0, 600);
const BODY: Style = Style::text(12.0, 400);
const SMALL: Style = Style::text(10.5, 400);

/// A message by Meniscus itself, kept until it is read.
#[derive(Clone, Debug)]
pub struct Message {
    pub id: u64,
    pub symbol: &'static str,
    pub title: String,
    pub body: String,
    pub at: i64,
    pub action: Option<Action>,
    /// Further things that can be done about it, with the words on their buttons.
    pub buttons: Vec<(String, Action)>,
}

/// One message, whoever sent it.
#[derive(Clone, Debug)]
pub struct Entry {
    pub key: u64,
    /// Number in the list of Windows, or of our own.
    pub windows: Option<u32>,
    pub own: Option<u64>,
    pub app: String,
    pub app_id: String,
    pub symbol: Option<&'static str>,
    pub title: String,
    pub body: String,
    pub at: i64,
    action: Option<Action>,
    buttons: Vec<(String, Action)>,
}

impl Entry {
    pub fn age(&self) -> String {
        calendar::age(self.at)
    }
}

/// All messages, newest first.
pub fn entries(cx: &Context) -> Vec<Entry> {
    let own = cx.sys.messages.iter().map(|m| Entry {
        key: sub(id("own-message"), m.id),
        windows: None,
        own: Some(m.id),
        app: "Meniscus".into(),
        app_id: String::new(),
        symbol: Some(m.symbol),
        title: m.title.clone(),
        body: m.body.clone(),
        at: m.at,
        action: m.action.clone(),
        buttons: m.buttons.clone(),
    });
    let mut all: Vec<Entry> = own.chain(cx.sys.notices.iter().map(foreign)).collect();
    all.sort_by_key(|e| std::cmp::Reverse(e.at));
    all
}

/// A notification of another program. Windows keeps its buttons and reply fields to itself: they work
/// only in the list of Windows, which is one click away.
fn foreign(n: &Notice) -> Entry {
    let open = (!n.app_id.is_empty()).then(|| Action::Launch(n.app_id.clone()));
    let mut buttons = Vec::new();
    if let Some(a) = &open {
        buttons.push((format!("Open {}", n.app), a.clone()));
    }
    buttons.push(("Answer in Windows".into(), Action::Open("ms-actioncenter:".into())));
    Entry {
        key: sub(id("windows-message"), n.id as u64),
        windows: Some(n.id),
        own: None,
        app: n.app.clone(),
        app_id: n.app_id.clone(),
        symbol: None,
        title: if n.title.is_empty() { n.app.clone() } else { n.title.clone() },
        body: n.body.clone(),
        at: n.at,
        action: open,
        buttons,
    }
}

/// Carries out what the message is about and takes it off the list.
pub fn open(e: &Entry, out: &mut Vec<Action>) {
    out.push(forget(std::slice::from_ref(e)));
    if let Some(a) = e.action.clone() {
        out.push(Action::Dismiss);
        out.push(a);
    }
}

fn forget(list: &[Entry]) -> Action {
    Action::Forget(list.iter().filter_map(|e| e.windows).collect(), list.iter().filter_map(|e| e.own).collect())
}

pub fn picture(ui: &mut Ui, e: &Entry, r: Rect) {
    match e.symbol {
        Some(g) => {
            ui.plate(r, 1.0);
            let c = if ui.th.light { ui.th.text2 } else { rgba(0xFFFFFF, 0.95) };
            ui.symbol(g, r.cx(), r.cy(), r.w * 0.46, c);
        }
        None if e.app_id.is_empty() => {
            ui.plate(r, 1.0);
            let c = ui.th.text2;
            ui.symbol(glyph::BELL, r.cx(), r.cy(), r.w * 0.46, c);
        }
        None => ui.app_icon(hash_of(&e.app_id.to_lowercase()), &e.app_id, r, true, 1.0),
    }
}

#[derive(Default)]
pub struct State {
    scroll: f32,
    /// Programs whose messages are spread out.
    open: HashSet<String>,
    /// Message whose buttons are shown.
    chosen: Option<u64>,
    earlier: bool,
    editing: bool,
    /// Widget under the pointer while its order changes.
    drag: Option<Widget>,
}

pub fn draw(ui: &mut Ui, cx: &Context, st: &mut State, surface: (f32, f32), out: &mut Vec<Action>) {
    if ui.st.input.key(VK_ESCAPE) {
        if std::mem::take(&mut st.editing) {
            ui.keep_moving();
        } else {
            out.push(Action::Dismiss);
        }
    }
    let view = Rect::new(MARGIN, MARGIN, WIDTH, surface.1 - MARGIN * 2.0);
    let wheel = ui.st.input.wheel * 90.0 + {
        let i = &ui.st.input;
        let page = view.h * 0.8;
        (i.key(VK_UP) as i32 - i.key(VK_DOWN) as i32) as f32 * 60.0
            + (i.key(VK_PRIOR) as i32 - i.key(VK_NEXT) as i32) as f32 * page
    };
    st.scroll -= wheel;
    let scroll = ui.anim(id("centre-scroll"), st.scroll, SMOOTH);
    // The sides stay open for shadows, only top and bottom end the list.
    ui.clip(Rect::new(0.0, MARGIN - 14.0, surface.0, view.h + 28.0));
    let top = view.y - scroll;
    let mut y = top;

    y += header(ui, cx, view.x, y, out);
    y += consent(ui, cx, view.x, y, out);
    y += list(ui, cx, st, view.x, y, out);
    y += earlier(ui, cx, st, view.x, y, out);
    y += board(ui, cx, st, view.x, y, out);
    ui.unclip();

    let content = y - top;
    let most = (content - view.h).max(0.0);
    if st.scroll > most || st.scroll < 0.0 {
        st.scroll = st.scroll.clamp(0.0, most);
        ui.keep_moving();
    }
    let h = content.min(view.h);
    ui.claim(Rect::new(view.x - 4.0, view.y, view.w + 8.0, h));
}

/// Day and time above everything else.
fn header(ui: &mut Ui, cx: &Context, x: f32, y: f32, out: &mut Vec<Action>) -> f32 {
    let r = Rect::new(x, y, WIDTH, 92.0);
    let t = ui.anim_from(id("centre-head"), 0.0, 1.0, OPEN);
    let r = Rect { x: r.x + (1.0 - t) * 30.0, ..r };
    let [a, b] = ui.th.liquid;
    let s = ui.th.shadow;
    ui.dl.shadow(Rect { y: r.y + 5.0, ..r }, 26.0, 9.0, rgba(0x000000, s * 0.5));
    ui.dl.liquid(r, 26.0, a, b, 1.0);
    let (text, second) = (ui.th.text, ui.th.text2);
    let d = Day::today();
    ui.label_mid(&cx.sys.time, r.x + 18.0, r.y + 36.0, 170.0, Style::text(34.0, 300).tabular(), text);
    ui.label_mid(
        &format!("{}, {} {}", d.weekday_name(), d.day, d.month_name()),
        r.x + 19.0,
        r.y + 68.0,
        220.0,
        Style::text(13.0, 500),
        second,
    );
    let c = Rect::centred(r.right() - 34.0, r.cy(), 40.0, 40.0);
    let res = ui.tile(id("centre-calendar"), c, 20.0, false);
    ui.symbol(glyph::CALENDAR, c.cx(), c.cy(), 17.0, text);
    if res.clicked {
        out.push(Action::Dismiss);
        out.push(Action::Open("outlookcal:".into()));
    }
    r.h + 14.0
}

// ---------------------------------------------------------------------------------- messages

/// Asks once whether the messages of other programs may be shown. Nothing is read before the answer.
fn consent(ui: &mut Ui, cx: &Context, x: f32, y: f32, out: &mut Vec<Action>) -> f32 {
    if cx.cfg.attention.notifications != Consent::Ask {
        return 0.0;
    }
    let (text, second) = (ui.th.text, ui.th.text2);
    let r = Rect::new(x, y, WIDTH, 128.0);
    ui.slab(r, 22.0, Glass::Thin, [0.0; 4], 1.0);
    ui.symbol(glyph::BELL, r.x + 30.0, r.y + 28.0, 17.0, text);
    ui.label_mid("Show messages of other apps?", r.x + 54.0, r.y + 28.0, r.w - 70.0, Style::text(13.0, 600), text);
    let body = "Meniscus would read title, text and time from the list of Windows. Nothing is saved or sent.";
    ui.paragraph(body, r.x + 18.0, r.y + 46.0, r.w - 36.0, 2, BODY, second);
    let w = (r.w - 36.0 - 10.0) * 0.5;
    if ui.button(id("consent-no"), Rect::new(r.x + 18.0, r.bottom() - 42.0, w, 30.0), "Not now", false) {
        out.push(edit(|c| c.attention.notifications = Consent::No));
    }
    if ui.button(id("consent-yes"), Rect::new(r.x + 28.0 + w, r.bottom() - 42.0, w, 30.0), "Allow", true) {
        out.push(edit(|c| c.attention.notifications = Consent::Yes));
    }
    r.h + 12.0
}

/// What left the list of Windows since Meniscus started.
fn earlier(ui: &mut Ui, cx: &Context, st: &mut State, x: f32, y: f32, out: &mut Vec<Action>) -> f32 {
    let all = &cx.sys.history;
    if all.is_empty() {
        return 0.0;
    }
    const ROW: f32 = 44.0;
    let (text, second) = (ui.th.text, ui.th.text2);
    let t = ui.smooth(id("centre-earlier"), st.earlier).clamp(0.0, 1.0);
    caption(ui, &format!("Earlier · {}", all.len()), x, y, 26.0, 1.0);
    let name = if st.earlier { "Hide" } else { "Show" };
    let mut right = x + WIDTH;
    for (i, (name, w)) in [(name, 54.0), ("Clear", 54.0)].into_iter().enumerate() {
        if i == 1 && !st.earlier {
            break;
        }
        let b = Rect::new(right - w, y, w, 26.0);
        right -= w + 6.0;
        let res = ui.tile(sub(id("centre-earlier-do"), i as u64), b, 13.0, false);
        ui.label_centre(name, b.cx(), b.cy(), w, Style::text(11.5, 600), text);
        if res.clicked {
            if i == 0 {
                st.earlier = !st.earlier;
                ui.keep_moving();
            } else {
                out.push(Action::ClearHistory);
            }
        }
    }
    let shown = all.len().min(20);
    let full = shown as f32 * ROW + 12.0;
    if t > 0.01 {
        let r = Rect::new(x, y + 34.0, WIDTH, full * t);
        ui.slab(r, 22.0f32.min(r.h * 0.5), Glass::Thin, [0.0; 4], t);
        ui.clip(r);
        let before = ui.dl.set_opacity(t);
        for (i, n) in all.iter().take(shown).enumerate() {
            let e = foreign(n);
            let row = Rect::new(r.x + 6.0, r.y + 6.0 + i as f32 * ROW, r.w - 12.0, ROW);
            let res = ui.row(sub(e.key, 0x77), row, 16.0, false);
            picture(ui, &e, Rect::centred(row.x + 22.0, row.cy(), 26.0, 26.0));
            ui.label_mid(&e.title, row.x + 44.0, row.cy() - 8.0, row.w - 96.0, Style::text(12.0, 600), text);
            ui.label_mid(
                if e.body.is_empty() { &e.app } else { &e.body },
                row.x + 44.0,
                row.cy() + 8.0,
                row.w - 56.0,
                SMALL,
                second,
            );
            ui.label_right(&e.age(), row.right() - 12.0, row.cy() - 8.0, 48.0, SMALL, second);
            if res.clicked
                && let Some(a) = e.action
            {
                out.push(Action::Dismiss);
                out.push(a);
            }
        }
        ui.dl.set_opacity(before);
        ui.unclip();
    }
    34.0 + (full + 8.0) * t + 6.0
}

fn list(ui: &mut Ui, cx: &Context, st: &mut State, x: f32, y0: f32, out: &mut Vec<Action>) -> f32 {
    let all = entries(cx);
    let (text, second) = (ui.th.text, ui.th.text2);
    let mut y = y0;
    if all.is_empty() {
        let r = Rect::new(x, y, WIDTH, 54.0);
        ui.slab(r, 22.0, Glass::Thin, [0.0; 4], 1.0);
        ui.symbol(glyph::BELL, r.x + 30.0, r.cy(), 16.0, second);
        ui.label_mid("No new notifications", r.x + 54.0, r.cy(), 240.0, TITLE, second);
        return r.h + 14.0;
    }
    caption(ui, "Notifications", x, y, 26.0, 1.0);
    let clear = Rect::new(x + WIDTH - 76.0, y, 76.0, 26.0);
    let res = ui.tile(id("centre-clear"), clear, 13.0, false);
    ui.label_centre("Clear all", clear.cx(), clear.cy(), 72.0, Style::text(11.5, 600), text);
    if res.clicked {
        out.push(forget(&all));
    }
    y += HEAD + 4.0;

    // Programs in the order of their newest message.
    let mut groups: Vec<(String, Vec<Entry>)> = Vec::new();
    for e in all {
        match groups.iter_mut().find(|(a, _)| *a == e.app) {
            Some((_, l)) => l.push(e),
            None => groups.push((e.app.clone(), vec![e])),
        }
    }
    for (app, l) in &groups {
        let key = sub(id("centre-group"), hash_of(app));
        let spread = st.open.contains(app) && l.len() > 1;
        let t = ui.anim(sub(key, 1), spread as u32 as f32, MORPH);
        let at = ui.anim(sub(key, 2), y - y0, SNAP) + y0;
        if t > 0.02 {
            let a = t.clamp(0.0, 1.0);
            let before = ui.dl.set_opacity(a);
            caption(ui, app, x, at, 24.0, 1.0);
            for (i, (name, w)) in [("Clear", 54.0), ("Less", 50.0)].into_iter().enumerate() {
                let b = Rect::new(x + WIDTH - 54.0 - i as f32 * 56.0, at, w, 24.0);
                let res = ui.tile(sub(key, 10 + i as u64), b, 12.0, false);
                ui.label_centre(name, b.cx(), b.cy(), w, Style::text(11.5, 600), text);
                if res.clicked && spread {
                    if i == 0 {
                        out.push(forget(l));
                    }
                    st.open.remove(app);
                    ui.keep_moving();
                }
            }
            ui.dl.set_opacity(before);
        }
        let head = HEAD * t.max(0.0);
        // Hidden cards lie under the first one and show their lower edge.
        let shown = if t > 0.02 { l.len().min(20) } else { l.len().min(3) };
        let more: Vec<f32> =
            l.iter().take(shown).map(|e| ui.smooth(sub(e.key, 8), st.chosen == Some(e.key)) * BUTTONS).collect();
        for (i, e) in l.iter().enumerate().take(shown).rev() {
            let n = i as f32;
            let above: f32 = more[..i].iter().sum();
            let stacked =
                Rect::new(x + n * 9.0, at + n * 7.0 + if i > 0 { more[0] } else { 0.0 }, WIDTH - n * 18.0, CARD);
            let laid = Rect::new(x, at + head + n * (CARD + GAP) + above, WIDTH, CARD);
            let r = Rect::new(
                stacked.x + (laid.x - stacked.x) * t,
                stacked.y + (laid.y - stacked.y) * t,
                stacked.w + (laid.w - stacked.w) * t,
                CARD + more[i],
            );
            let visible = if i < 3 { 1.0 } else { t.clamp(0.0, 1.0) };
            card(ui, st, e, app, r, i == 0 || t > 0.5, l.len() > 1 && !spread, l.len(), visible, out);
        }
        let folded = CARD + (l.len().min(3) - 1) as f32 * 7.0 + more[0];
        let full = HEAD + shown as f32 * (CARD + GAP) - GAP + more.iter().sum::<f32>();
        y += folded + (full - folded) * t.max(0.0) + GAP;
    }
    y - y0 + 6.0
}

/// Heading on a pill of its own, readable on every wallpaper.
fn caption(ui: &mut Ui, name: &str, x: f32, y: f32, h: f32, opacity: f32) {
    let w = ui.width(name, APP).min(190.0) + 26.0;
    let r = Rect::new(x, y, w, h);
    ui.slab(r, h * 0.5, Glass::Thin, [0.0; 4], opacity);
    let text = ui.th.text;
    ui.label_centre(name, r.cx(), r.cy(), 190.0, APP, text);
}

fn card(
    ui: &mut Ui,
    st: &mut State,
    e: &Entry,
    app: &str,
    r: Rect,
    front: bool,
    folded: bool,
    count: usize,
    opacity: f32,
    out: &mut Vec<Action>,
) {
    let (text, second) = (ui.th.text, ui.th.text2);
    let show = ui.anim_from(sub(e.key, 1), 0.0, 1.0, OPEN);
    let r = Rect { x: r.x + (1.0 - show) * 40.0, ..r };
    let a = opacity * show.clamp(0.0, 1.0);
    let res = if front { ui.interact(e.key, r) } else { Default::default() };
    ui.slab(r, 22.0, Glass::Thin, fade(ui.th.lit, res.glow * 0.05), a);
    if !front {
        return;
    }
    let before = ui.dl.set_opacity(a);
    let whole = r;
    let r = Rect { h: CARD, ..r };
    picture(ui, e, Rect::centred(r.x + 32.0, r.cy(), 36.0, 36.0));
    let x = r.x + 62.0;
    let w = r.w - 62.0 - 16.0;
    ui.label_mid(&e.title, x, r.y + 19.0, w - 50.0, TITLE, text);
    ui.label_right(&e.age(), r.right() - 16.0, r.y + 19.0, 48.0, SMALL, second);
    if e.body.is_empty() {
        ui.label_mid(app, x, r.y + 38.0, w, BODY, second);
    } else {
        ui.paragraph(&e.body, x, r.y + 29.0, w, 2, BODY, second);
    }
    if folded && count > 1 {
        let s = format!("+{}", count - 1);
        let w = ui.width(&s, Style::rounded(10.5, 600)) + 12.0;
        let b = Rect::new(r.right() - 14.0 - w, r.bottom() - 23.0, w, 16.0);
        let track = ui.th.track;
        ui.dl.rect(b, 8.0, track);
        ui.label_centre(&s, b.cx(), b.cy(), w, Style::rounded(10.5, 600), text);
    }
    let c = Rect::centred(r.x + 6.0, r.y + 6.0, 20.0, 20.0);
    let close = ui.respond(sub(e.key, 2), c, false);
    let glow = res.glow.max(close.glow);
    if glow > 0.02 {
        ui.dl.glass(c, 10.0, Glass::Lens, fade(ui.th.plate[0], 0.5), glow);
        ui.symbol(glyph::CLOSE, c.cx(), c.cy(), 8.0, fade(text, glow));
    }
    // Three dots lead to the buttons.
    let d = Rect::centred(r.right() - 18.0, r.y + 6.0, 24.0, 20.0);
    let dots = if folded { Default::default() } else { ui.respond(sub(e.key, 3), d, false) };
    let shown = glow.max(dots.glow);
    if !folded && shown > 0.02 {
        ui.dl.glass(d, 10.0, Glass::Lens, fade(ui.th.plate[0], 0.5), shown);
        ui.symbol(glyph::MORE, d.cx(), d.cy(), 11.0, fade(text, shown));
    }
    if whole.h > CARD + 4.0 && !e.buttons.is_empty() {
        ui.clip(whole);
        let n = e.buttons.len().min(3);
        let w = (r.w - 32.0 - (n - 1) as f32 * 8.0) / n as f32;
        for (i, (name, action)) in e.buttons.iter().take(n).enumerate() {
            let b = Rect::new(r.x + 16.0 + i as f32 * (w + 8.0), r.y + CARD, w, 30.0);
            let hit = ui.button(sub(e.key, 20 + i as u64), b, "", i == 0);
            let c = if i == 0 { ui.th.on_accent } else { text };
            ui.label_centre(name, b.cx(), b.cy(), w - 14.0, Style::text(12.0, 600), c);
            if hit {
                out.push(Action::Dismiss);
                out.push(action.clone());
            }
        }
        ui.unclip();
    }
    ui.focus_ring(whole, 22.0, res.focused);
    ui.dl.set_opacity(before);
    if dots.clicked || (res.right_clicked && !folded) {
        st.chosen = if st.chosen == Some(e.key) || e.buttons.is_empty() { None } else { Some(e.key) };
        ui.keep_moving();
    } else if close.clicked {
        out.push(forget(std::slice::from_ref(e)));
    } else if res.clicked {
        if folded {
            st.open.insert(app.to_owned());
            ui.keep_moving();
        } else {
            open(e, out);
        }
    }
}

// ----------------------------------------------------------------------------------- widgets

fn board(ui: &mut Ui, cx: &Context, st: &mut State, x: f32, y: f32, out: &mut Vec<Action>) -> f32 {
    let text = ui.th.text;
    let order = &cx.cfg.widgets.order;
    let (places, mut h) = widgets::arrange(order);
    let wobble = ui.smooth(id("centre-editing"), st.editing);
    let pointer = ui.pointer();
    if st.drag.is_some() && (ui.st.input.released.is_some() || !st.editing) {
        st.drag = None;
    }
    // The dragged one is drawn last, above the others.
    let mut sequence: Vec<usize> = (0..order.len()).collect();
    sequence.sort_by_key(|i| st.drag == Some(order[*i]));
    for i in sequence {
        let w = order[i];
        let key = sub(id("centre-widget"), w as u64);
        let p = places[i];
        let mut r =
            Rect::new(x + ui.anim(sub(key, 0x101), p.x, SNAP), y + ui.anim(sub(key, 0x102), p.y, SNAP), p.w, p.h);
        let held = st.drag == Some(w);
        if held {
            r = Rect::centred(pointer.0, pointer.1, p.w, p.h);
        }
        let r = r.scaled(1.0 - 0.03 * wobble + if held { 0.05 } else { 0.0 });
        if st.editing {
            // While the order changes the widgets only listen to being moved.
            let inside = std::mem::take(&mut ui.st.input.inside);
            widgets::draw(ui, cx, w, key, r, true, &mut Vec::new());
            ui.st.input.inside = inside;
            let grip = ui.respond(sub(key, 0x103), r, false);
            let c = Rect::centred(r.x + 5.0, r.y + 5.0, 24.0, 24.0);
            let minus = ui.respond(sub(key, 0x104), c, false);
            ui.dl.shadow(c, 12.0, 2.5, rgba(0x000000, 0.35 * wobble));
            ui.dl.glass(c, 12.0, Glass::Lens, fade(ui.th.lit, 0.75), wobble);
            ui.symbol(glyph::REMOVE, c.cx(), c.cy(), 11.0, fade(rgba(0x111114, 1.0), wobble));
            if minus.clicked {
                out.push(edit(move |c| c.widgets.order.retain(|x| *x != w)));
            } else if grip.held && ui.st.input.released.is_none() && st.drag.is_none() && !minus.hovered {
                // The button still counts as held in the frame that lets go of it.
                st.drag = Some(w);
            }
        } else {
            widgets::draw(ui, cx, w, key, r, false, out);
        }
    }
    if let Some(w) = st.drag {
        ui.keep_moving();
        let local = (pointer.0 - x, pointer.1 - y);
        if let Some(to) = places.iter().position(|p| p.contains(local))
            && order.get(to).is_some_and(|o| *o != w)
        {
            out.push(edit(move |c| {
                let l = &mut c.widgets.order;
                if let Some(from) = l.iter().position(|x| *x == w) {
                    let v = l.remove(from);
                    l.insert(to.min(l.len()), v);
                }
            }));
        }
    }
    if h > 0.0 {
        h += 14.0;
    }

    if st.editing {
        let mut at = (x, y + h);
        for w in Widget::ALL.into_iter().filter(|w| !order.contains(w)) {
            let wide = ui.width(w.name(), APP) + 42.0;
            if at.0 + wide > x + WIDTH {
                at = (x, at.1 + 36.0);
            }
            let b = Rect::new(at.0, at.1, wide, 30.0);
            let res = ui.tile(sub(id("centre-add"), w as u64), b, 15.0, false);
            ui.symbol(glyph::ADD, b.x + 17.0, b.cy(), 11.0, text);
            ui.label_mid(w.name(), b.x + 30.0, b.cy(), wide, APP, text);
            if res.clicked {
                out.push(edit(move |c| c.widgets.order.push(w)));
            }
            at.0 += wide + 8.0;
        }
        if at.0 > x {
            at.1 += 38.0;
        }
        h = at.1 - y;
    }
    let name = if st.editing { "Done" } else { "Edit widgets" };
    let w = ui.width(name, APP) + 30.0;
    let b = Rect::centred(x + WIDTH * 0.5, y + h + 15.0, w, 28.0);
    let res = ui.tile(id("centre-edit"), b, 14.0, false);
    ui.label_centre(name, b.cx(), b.cy(), w, APP, text);
    if res.clicked {
        st.editing = !st.editing;
        ui.keep_moving();
    }
    h + 34.0
}

// ------------------------------------------------------------------------ widgets on the desktop

/// Size of the board, without the margin.
pub fn board_size(cx: &Context) -> (f32, f32) {
    (WIDTH, widgets::arrange(&cx.cfg.widgets.order).1.max(1.0))
}

pub fn draw_board(ui: &mut Ui, cx: &Context, out: &mut Vec<Action>) {
    let order = &cx.cfg.widgets.order;
    let (places, h) = widgets::arrange(order);
    for (w, p) in order.iter().zip(places) {
        let key = sub(id("board-widget"), *w as u64);
        widgets::draw(ui, cx, *w, key, Rect::new(p.x + MARGIN, p.y + MARGIN, p.w, p.h), true, out);
    }
    ui.claim(Rect::new(MARGIN, MARGIN, WIDTH, h));
}
