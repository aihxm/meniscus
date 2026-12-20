//! The settings window. Every change applies immediately and is saved right away.

mod attention;
mod form;
mod gaming;
mod look;
mod shortcuts;
mod system;

use super::{Action, Context, MARGIN, MenuItem, edit};
use crate::config::settings::{
    Appearance, Config, Consent, Detail, Focus, GlassSource, Motion, Scene, ThemeId, Tone, Typeface, Visibility, Widget,
};
use crate::platform::window::key_down;
use crate::renderer::animation::{OPEN, SMOOTH};
use crate::renderer::draw::{Rect, fade, mix, rgba};
use crate::renderer::materials::Glass;
use crate::renderer::text::Style;
use crate::renderer::wallpaper::palette;
use crate::ui::{Ui, glyph, hash_of, id, sub};
use form::Form;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub const WIDTH: f32 = 760.0;
pub const HEIGHT: f32 = 548.0;
const SIDE: f32 = 196.0;
const ROW: f32 = 52.0;

pub const PAGE_DOCK: usize = 2;
pub const PAGE_WIDGETS: usize = 5;
pub const PAGE_SHORTCUTS: usize = 8;
pub const PAGE_STARTUP: usize = 10;
pub const PAGE_ABOUT: usize = 11;

const PAGES: [(&str, &str); 12] = [
    (glyph::PALETTE, "Appearance"),
    (glyph::PICTURE, "Wallpaper"),
    (glyph::DOCK, "Dock"),
    (glyph::DISPLAY, "Desktop and search"),
    (glyph::BELL, "Notifications"),
    (glyph::WIDGETS, "Widgets"),
    (glyph::GAUGE, "Glass and speed"),
    (glyph::GAME, "Gaming"),
    (glyph::KEYBOARD, "Shortcuts"),
    (glyph::GROUPS, "Windows"),
    (glyph::POWER, "Startup and data"),
    (glyph::INFO, "About"),
];

const TITLE: Style = Style::text(19.0, 600);
const NAME: Style = Style::text(13.0, 600);
const NOTE: Style = Style::text(11.5, 400);

struct Confirm {
    title: &'static str,
    body: &'static str,
    button: &'static str,
    action: Action,
}

#[derive(Default)]
pub struct State {
    pub page: usize,
    /// Index of the shortcut that waits for a key.
    recording: Option<usize>,
    confirm: Option<Confirm>,
    /// Place for the weather while it is being typed.
    place: Option<String>,
    drag: Option<(f32, f32)>,
    /// Entry of the games whose rules are shown, 0 for all others.
    game: usize,
    scroll: f32,
    /// Height of the page on the last pass.
    tall: f32,
}

impl State {
    pub fn at(page: usize) -> Self {
        Self { page, ..Default::default() }
    }

    /// Global shortcuts pause while a new one is recorded, otherwise they would fire instead.
    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }
}

pub fn draw(ui: &mut Ui, cx: &Context, st: &mut State, out: &mut Vec<Action>) {
    st.page = st.page.min(PAGES.len() - 1);
    let panel = Rect::new(MARGIN, MARGIN, WIDTH, HEIGHT);
    ui.slab(panel, 26.0, Glass::Panel, [0.0; 4], 1.0);
    ui.claim(panel);
    let modal = st.confirm.is_some();

    // The bare background moves the window.
    let back = ui.respond(id("settings-back"), panel, false);
    if back.held && !modal {
        let p = ui.pointer();
        let from = *st.drag.get_or_insert(p);
        if p != from {
            out.push(Action::MoveWindow(p.0 - from.0, p.1 - from.1));
        }
    } else {
        st.drag = None;
    }

    // While the question is open, everything behind it keeps its look but ignores the pointer.
    let pointer = ui.st.input.inside;
    let keys = if modal { std::mem::take(&mut ui.st.input.keys) } else { Vec::new() };
    if modal {
        ui.st.input.inside = false;
    }
    sidebar(ui, st, panel);
    content(ui, cx, st, panel, out);
    if modal {
        ui.st.input.inside = pointer;
        ui.st.input.keys = keys;
        ui.trap_focus();
    } else if ui.st.input.key(VK_ESCAPE) && st.recording.is_none() && st.place.is_none() {
        out.push(Action::Toggle(super::Kind::Settings));
    }
    confirm(ui, st, panel, out);
}

fn sidebar(ui: &mut Ui, st: &mut State, panel: Rect) {
    let (text, second) = (ui.th.text, ui.th.text2);
    let side = Rect::new(panel.x + 10.0, panel.y + 10.0, SIDE - 10.0, panel.h - 20.0);
    let c = if ui.th.light { rgba(0xFFFFFF, 0.36) } else { rgba(0x000000, 0.20) };
    ui.dl.rect(side, 18.0, c);
    ui.dl.border(side, 18.0, 0.8, rgba(0xFFFFFF, 0.10), rgba(0xFFFFFF, 0.02));
    super::menu_bar::mark(ui, side.x + 26.0, side.y + 28.0, 18.0, text);
    ui.label_mid("Meniscus", side.x + 44.0, side.y + 28.0, 120.0, Style::text(15.0, 700), text);

    let y = side.y + 58.0;
    let sel = ui.anim(id("settings-page"), st.page as f32, SMOOTH);
    let slab = Rect::new(side.x + 8.0, y + sel * 38.0, side.w - 16.0, 34.0);
    let accent = ui.th.accent;
    ui.dl.rect(slab, 12.0, accent);
    ui.dl.border(slab, 12.0, 0.8, rgba(0xFFFFFF, 0.32), rgba(0xFFFFFF, 0.04));
    for (i, (g, name)) in PAGES.iter().enumerate() {
        let r = Rect::new(side.x + 8.0, y + i as f32 * 38.0, side.w - 16.0, 34.0);
        let res = ui.interact(sub(id("settings-nav"), i as u64), r);
        let on = (1.0 - (sel - i as f32).abs()).clamp(0.0, 1.0);
        ui.dl.rect(r, 12.0, fade(ui.th.hover, res.glow * (1.0 - on)));
        let c = mix(text, ui.th.on_accent, on);
        ui.symbol(g, r.x + 19.0, r.cy(), 15.0, mix(second, ui.th.on_accent, on));
        ui.label_mid(name, r.x + 38.0, r.cy(), r.w - 44.0, Style::text(13.0, 600), c);
        ui.focus_ring(r, 12.0, res.focused);
        if res.clicked && st.page != i {
            st.page = i;
            st.scroll = 0.0;
            st.recording = None;
            st.place = None;
            ui.keep_moving();
        }
    }
}

fn content(ui: &mut Ui, cx: &Context, st: &mut State, panel: Rect, out: &mut Vec<Action>) {
    let text = ui.th.text;
    let x = panel.x + SIDE + 18.0;
    let w = panel.w - SIDE - 36.0;
    ui.label_mid(PAGES[st.page].1, x + 2.0, panel.y + 36.0, w - 60.0, TITLE, text);
    let close = Rect::centred(panel.right() - 32.0, panel.y + 34.0, 28.0, 28.0);
    let res = ui.interact(id("settings-close"), close);
    ui.dl.rect(close, 14.0, mix(ui.th.hover, ui.th.press, res.glow));
    ui.symbol(glyph::CLOSE, close.cx(), close.cy(), 10.0, text);
    ui.focus_ring(close, 14.0, res.focused);
    if res.clicked {
        out.push(Action::Toggle(super::Kind::Settings));
    }
    // Pages that are longer than the window scroll below the heading.
    let view = Rect::new(x - 8.0, panel.y + 58.0, w + 16.0, panel.h - 58.0 - 12.0);
    let limit = (st.tall - view.h).max(0.0);
    if limit > 0.0 && ui.over(view) {
        // Taken away from the sliders, which would change their values on the way.
        st.scroll -= std::mem::take(&mut ui.st.input.wheel) * 80.0;
    }
    if st.scroll > limit || st.scroll < 0.0 {
        st.scroll = st.scroll.clamp(0.0, limit);
        ui.keep_moving();
    }
    let scroll = ui.anim(sub(id("settings-scroll"), st.page as u64), st.scroll, SMOOTH);
    ui.clip(view);
    let start = view.y + 6.0 - scroll;
    let mut f = Form { x, y: start, w, first: true, row: ROW };
    match st.page {
        0 => look::appearance(ui, cx, &mut f, out),
        1 => look::wallpaper(ui, cx, &mut f, out),
        2 => look::dock(ui, cx, &mut f, out),
        3 => look::desktop(ui, cx, &mut f, out),
        4 => attention::messages(ui, cx, &mut f, out),
        5 => attention::widgets(ui, cx, st, &mut f, out),
        6 => system::performance(ui, cx, &mut f, out),
        7 => gaming::draw(ui, cx, st, &mut f, out),
        8 => shortcuts::shortcuts(ui, cx, st, &mut f, out),
        9 => system::integration(ui, cx, st, &mut f, out),
        10 => system::startup(ui, cx, st, &mut f, out),
        _ => system::about(ui, cx, &mut f, out),
    }
    ui.unclip();
    let tall = f.y - start + 14.0;
    if (tall - st.tall).abs() > 0.5 {
        st.tall = tall;
        ui.keep_moving();
    }
    if limit > 0.0 {
        let len = (view.h * view.h / st.tall).max(30.0);
        let at = view.y + (view.h - len) * (scroll / limit).clamp(0.0, 1.0);
        ui.dl.rect(Rect::new(panel.right() - 8.0, at, 2.5, len), 1.2, fade(text, 0.22));
    }
}

fn confirm(ui: &mut Ui, st: &mut State, panel: Rect, out: &mut Vec<Action>) {
    let t = ui.anim(id("confirm"), st.confirm.is_some() as u32 as f32, OPEN);
    let Some(c) = &st.confirm else { return };
    let a = t.clamp(0.0, 1.0);
    ui.dl.rect(panel, 26.0, rgba(0x000000, 0.42 * a));
    let r = Rect::centred(panel.cx(), panel.cy(), 360.0, 186.0).scaled(0.94 + 0.06 * t);
    ui.slab(r, 24.0, Glass::Panel, fade(ui.th.plate[0], 0.35), a);
    let before = ui.dl.set_opacity(a);
    let (text, second) = (ui.th.text, ui.th.text2);
    ui.label_centre(c.title, r.cx(), r.y + 34.0, 320.0, Style::text(15.0, 600), text);
    let l = ui.text.layout(c.body, Style::text(12.0, 400), 312.0, 4, true);
    ui.dl.text(ui.text, &l, r.cx() - 156.0, r.y + 56.0, second);
    let w = (r.w - 48.0 - 10.0) * 0.5;
    let cancel = ui.button(id("confirm-no"), Rect::new(r.x + 24.0, r.bottom() - 54.0, w, 34.0), "Cancel", false);
    let go = ui.button(id("confirm-yes"), Rect::new(r.x + 34.0 + w, r.bottom() - 54.0, w, 34.0), c.button, true);
    ui.dl.set_opacity(before);
    if go {
        out.push(c.action.clone());
    }
    if go || cancel || ui.st.input.key(VK_ESCAPE) {
        st.confirm = None;
        ui.keep_moving();
    }
}
