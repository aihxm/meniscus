//! The system bar that comes down from the upper screen edge. A thin capsule while the pointer only
//! visits, a panel with calendar, quick settings, music and messages once it is clicked or called
//! with its shortcut.

use super::centre::{self, Entry};
use super::pages::Page;
use super::{
    Action, Context, Kind, MARGIN, control_centre, edit, menu_bar, network_symbol, now_playing, volume_symbol,
};
use crate::config::settings::{Appearance, Focus};
use crate::platform::audio::Flow;
use crate::platform::calendar::Day;
use crate::renderer::animation::{MORPH, OPEN, SMOOTH};
use crate::renderer::draw::{Rect, fade, lerp, mix, rgba};
use crate::renderer::materials::Glass;
use crate::renderer::text::Style;
use crate::ui::{Ui, glyph, hash_of, id, sub};
use windows::Win32::UI::Input::KeyboardAndMouse::{VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RIGHT};

const BAR: f32 = 40.0;
/// Distance to the upper screen edge.
pub const GAP: f32 = 8.0;
const THIN: f32 = 600.0;
const WIDE: f32 = 852.0;
const BODY: f32 = 396.0;
const PAD: f32 = 18.0;
const GUTTER: f32 = 14.0;

const NAME: Style = Style::text(13.0, 600);
const TEXT: Style = Style::text(13.0, 500);
const NOTE: Style = Style::text(11.5, 400);

pub struct State {
    pub expanded: bool,
    /// Month on show, and the day whose appointments are listed.
    month: Day,
    day: Day,
}

impl State {
    pub fn new(expanded: bool) -> Self {
        let today = Day::today();
        Self { expanded, month: today, day: today }
    }
}

/// Widths of the panel and of its three columns on a monitor of this width.
fn columns(screen: f32) -> (f32, [f32; 3]) {
    let w = WIDE.min(screen - 32.0);
    let inner = w - PAD * 2.0;
    if inner < 700.0 {
        // Small screens go without the right column.
        let a = (inner - GUTTER) * 0.46;
        return (w, [a, inner - GUTTER - a, 0.0]);
    }
    let a = 238.0;
    let b = 284.0;
    (w, [a, b, inner - a - b - GUTTER * 2.0])
}

/// Size of the surface: always that of the open panel, so nothing has to be created while it unfolds.
pub fn size(screen: f32) -> (f32, f32) {
    (columns(screen).0 + MARGIN * 2.0, BAR + BODY + MARGIN * 2.0)
}

pub fn draw(ui: &mut Ui, cx: &Context, st: &mut State, surface: (f32, f32), out: &mut Vec<Action>) {
    let keys = &ui.st.input;
    if keys.key(VK_ESCAPE) {
        out.push(Action::Dismiss);
    } else if keys.key(VK_DOWN) && !st.expanded {
        st.expanded = true;
    }
    let wide = surface.0 - MARGIN * 2.0;
    let (_, cols) = columns(wide + 32.0);
    let t = ui.anim(id("pull-open"), st.expanded as u32 as f32, MORPH);
    let drop = ui.anim_from(id("pull-drop"), 0.0, 1.0, OPEN);
    let w = lerp(THIN.min(wide), wide, t);
    let h = lerp(BAR, BAR + BODY, t);
    let y = MARGIN - (1.0 - drop) * (BAR + GAP + 8.0);
    let r = Rect::new((surface.0 - w) * 0.5, y, w, h);
    let radius = lerp(BAR * 0.5, 30.0, t.clamp(0.0, 1.0)).min(h * 0.5);
    ui.slab(r, radius, Glass::Panel, [0.0; 4], 1.0);
    // The gap above belongs to the bar, otherwise it would close on the way to it.
    ui.claim(Rect::new(r.x, r.y - GAP, r.w, r.h + GAP));

    // Anything that is not a button of its own opens the panel.
    let back = ui.respond(id("pull-back"), Rect { h: BAR, ..r }, true);
    if back.clicked {
        st.expanded = !st.expanded;
        ui.keep_moving();
        if st.expanded {
            out.push(Action::TakeFocus);
        }
    }
    ui.focus_ring(Rect { h: BAR, ..r }, BAR * 0.5, back.focused);
    top(ui, cx, st, Rect { h: BAR, ..r }, out);

    let show = ((t - 0.25) / 0.75).clamp(0.0, 1.0);
    if show < 0.01 {
        return;
    }
    ui.clip(Rect::new(r.x, r.y + BAR, r.w, (r.h - BAR).max(0.0)));
    let before = ui.dl.set_opacity(show);
    ui.rule(r.x + PAD, r.y + BAR, r.w - PAD * 2.0);
    let body = Rect::new(r.x + PAD, r.y + BAR + 14.0 - (1.0 - show) * 14.0, r.w - PAD * 2.0, BODY - 28.0);
    let tall = body.h - 48.0;
    month(ui, cx, st, Rect::new(body.x, body.y, cols[0], tall), out);
    let x = body.x + cols[0] + GUTTER;
    quick(ui, cx, Rect::new(x, body.y, cols[1], tall), out);
    if cols[2] > 0.0 {
        messages(ui, cx, Rect::new(x + cols[1] + GUTTER, body.y, cols[2], tall), out);
    }
    bottom(ui, cx, Rect::new(body.x, body.bottom() - 36.0, body.w, 36.0), out);
    ui.dl.set_opacity(before);
    ui.unclip();
}

fn top(ui: &mut Ui, cx: &Context, st: &State, r: Rect, out: &mut Vec<Action>) {
    let (text, second) = (ui.th.text, ui.th.text2);
    let mark = Rect::new(r.x + 8.0, r.y + 6.0, 36.0, r.h - 12.0);
    if cell(ui, "pull-mark", mark).clicked {
        out.push(Action::Menu(mark, false, menu_bar::system_menu(cx)));
    }
    menu_bar::mark(ui, mark.cx(), mark.cy(), 15.0, text);
    let name = cx.sys.foreground().map_or("Desktop".to_owned(), |w| cx.sys.app_of(w).name);
    ui.label_mid(&name, mark.right() + 8.0, r.cy(), r.w * 0.24, NAME, text);

    let clock = format!("{}   {}", cx.sys.date, cx.sys.time);
    ui.label_centre(&clock, r.cx(), r.cy(), 240.0, Style::text(13.0, 600).tabular(), text);

    let mut x = r.right() - 10.0;
    let mut slot = |w: f32| {
        x -= w;
        Rect::new(x, r.y + 6.0, w, r.h - 12.0)
    };
    let b = slot(30.0);
    let turn = ui.anim(id("pull-arrow"), st.expanded as u32 as f32, SMOOTH);
    ui.symbol(if turn > 0.5 { glyph::REVEAL } else { glyph::DOWN }, b.cx(), b.cy(), 10.0, second);
    let b = slot(34.0);
    let n = cx.sys.messages.len() + cx.sys.notices.len();
    if cell(ui, "pull-bell", b).clicked {
        out.push(Action::Toggle(Kind::Centre));
    }
    ui.symbol(glyph::BELL, b.cx(), b.cy(), 14.5, text);
    if n > 0 {
        let accent = ui.th.accent;
        ui.dl.rect(Rect::centred(b.cx() + 6.0, b.cy() - 6.0, 7.0, 7.0), 3.5, accent);
    }
    if let Some(v) = cx.sys.battery {
        let b = slot(30.0);
        let c = if v.percent <= 15 && !v.charging { ui.th.warning } else { text };
        ui.symbol(&glyph::battery(v.percent, v.charging), b.cx(), b.cy(), 17.0, c);
    }
    let b = slot(30.0);
    if cell(ui, "pull-sound", b).clicked {
        out.push(Action::Device(b));
    }
    let headphones = cx.sys.audio.current().is_some_and(|o| o.headphones) && !cx.sys.audio.muted;
    ui.symbol(if headphones { glyph::HEADPHONES } else { volume_symbol(&cx.sys.audio) }, b.cx(), b.cy(), 15.0, text);
    if let Some(on) = cx.sys.radios.bluetooth {
        let b = slot(26.0);
        if cell(ui, "pull-bluetooth", b).clicked {
            out.push(Action::Page(Page::Bluetooth));
        }
        ui.symbol(glyph::BLUETOOTH, b.cx(), b.cy(), 14.0, fade(text, if on { 1.0 } else { 0.4 }));
    }
    let b = slot(28.0);
    if cell(ui, "pull-network", b).clicked {
        out.push(control_centre::network_page(cx));
    }
    let (g, on) = network_symbol(&cx.sys.radios);
    ui.symbol(g, b.cx(), b.cy(), 15.0, fade(text, if on { 1.0 } else { 0.5 }));
    let b = slot(26.0);
    if cell(ui, "pull-tray", b).clicked {
        out.push(Action::OpenTray);
    }
    ui.symbol(glyph::MORE, b.cx(), b.cy(), 14.0, text);
    if cx.sys.focus != Focus::Off {
        let b = slot(28.0);
        ui.symbol(symbol_of(cx.sys.focus), b.cx(), b.cy(), 14.0, ui.th.accent);
    }
    if let Some(m) = cx.sys.media.as_ref().filter(|m| m.playing && cx.sys.focus.music()) {
        let b = slot(24.0);
        now_playing::bars(ui, m, id("pull-bars"), b.cx(), b.cy(), text);
    }
}

fn cell(ui: &mut Ui, key: &str, r: Rect) -> crate::ui::Response {
    let res = ui.respond(id(key), r, true);
    ui.dl.rect(r, r.h * 0.5, fade(ui.th.press, res.glow));
    ui.focus_ring(r, r.h * 0.5, res.focused);
    res
}

pub fn symbol_of(f: Focus) -> &'static str {
    match f {
        Focus::Off => glyph::BELL,
        Focus::DoNotDisturb => glyph::MOON,
        Focus::Work => glyph::WORK,
        Focus::Personal => glyph::PERSON,
        Focus::Gaming => glyph::GAME,
    }
}

// ----------------------------------------------------------------------------------- calendar

fn month(ui: &mut Ui, cx: &Context, st: &mut State, r: Rect, out: &mut Vec<Action>) {
    let (text, second, faint) = (ui.th.text, ui.th.text2, ui.th.text3);
    ui.slab(r, 22.0, Glass::Tile, [0.0; 4], 1.0);
    let today = Day::today();
    ui.label_mid(&format!("{} {}", st.month.month_name(), st.month.year), r.x + 16.0, r.y + 22.0, 150.0, NAME, text);
    for (key, g, dx, by) in [("month-back", glyph::LEFT, 52.0, -1), ("month-next", glyph::RIGHT, 24.0, 1)] {
        let b = Rect::centred(r.right() - dx, r.y + 22.0, 26.0, 26.0);
        if cell(ui, key, b).clicked {
            st.month = Day { day: 1, ..st.month }.add_months(by);
            out.push(Action::Month(st.month));
            ui.keep_moving();
        }
        ui.symbol(g, b.cx(), b.cy(), 10.0, text);
    }
    let step = (r.w - 24.0) / 7.0;
    let x = r.x + 12.0;
    for (i, letter) in ["M", "T", "W", "T", "F", "S", "S"].into_iter().enumerate() {
        ui.label_centre(letter, x + step * (i as f32 + 0.5), r.y + 48.0, step, Style::text(10.5, 600), faint);
    }
    let first = Day { day: 1, ..st.month };
    let lead = (first.weekday() + 6) % 7;
    let mut list = Vec::new();
    for d in 1..=first.days_in_month() {
        let cell_no = lead + d - 1;
        let day = Day { day: d, ..first };
        let c = (x + step * ((cell_no % 7) as f32 + 0.5), r.y + 72.0 + (cell_no / 7) as f32 * 27.0);
        let b = Rect::centred(c.0, c.1, 25.0, 25.0);
        let res =
            ui.respond(sub(id("month-day"), (day.year as u64) << 16 | (day.month as u64) << 8 | d as u64), b, false);
        let now = day == today;
        let chosen = day == st.day;
        if now {
            let accent = ui.th.accent;
            ui.dl.glass(b, 12.5, Glass::Lens, fade(accent, 0.9), 1.0);
        } else if chosen || res.glow > 0.01 {
            let c = fade(ui.th.press, if chosen { 1.4 } else { res.glow });
            ui.dl.rect(b, 12.5, c);
        }
        let weekend = cell_no % 7 >= 5;
        let ink = if now {
            ui.th.on_accent
        } else if weekend {
            second
        } else {
            text
        };
        ui.label_centre(
            &d.to_string(),
            c.0,
            c.1,
            step,
            Style::rounded(12.0, if now { 700 } else { 500 }).tabular(),
            ink,
        );
        if cx.sys.appointments.iter().any(|a| a.day == day) {
            let dot = if now { ui.th.on_accent } else { ui.th.accent };
            ui.dl.rect(Rect::centred(c.0, c.1 + 10.0, 3.4, 3.4), 1.7, dot);
        }
        if res.clicked {
            st.day = day;
            ui.keep_moving();
        }
    }
    list.extend(cx.sys.appointments.iter().filter(|a| a.day == st.day));
    let y = r.y + 72.0 + 6.0 * 27.0;
    ui.rule(r.x + 16.0, y - 12.0, r.w - 32.0);
    let label = if st.day == today {
        "Today".to_owned()
    } else {
        format!("{} {} {}", &st.day.weekday_name()[..3], st.day.day, &st.day.month_name()[..3])
    };
    ui.label_mid(&label, r.x + 16.0, y + 4.0, 120.0, Style::text(12.0, 600), text);
    ui.label_right(&format!("Week {}", st.day.week()), r.right() - 16.0, y + 4.0, 80.0, NOTE, second);
    if list.is_empty() {
        ui.label_mid("No appointments", r.x + 16.0, y + 24.0, r.w - 32.0, NOTE, second);
    }
    for (i, a) in list.iter().take(3).enumerate() {
        let cy = y + 24.0 + i as f32 * 19.0;
        let accent = ui.th.accent;
        ui.dl.rect(Rect::new(r.x + 16.0, cy - 6.5, 2.6, 13.0), 1.3, accent);
        let when = if a.time.is_empty() { "all day" } else { &a.time };
        let w = ui.label_mid(when, r.x + 24.0, cy, 50.0, Style::rounded(11.5, 500).tabular(), second);
        ui.label_mid(&a.title, r.x + 32.0 + w, cy, r.w - 50.0 - w, Style::text(11.5, 600), text);
    }
}

// ------------------------------------------------------------------------------ quick settings

fn quick(ui: &mut Ui, cx: &Context, r: Rect, out: &mut Vec<Action>) {
    let half = (r.w - 10.0) * 0.5;
    let h = 58.0;
    control_centre::network(ui, cx, Rect::new(r.x, r.y, half, h), out);
    control_centre::bluetooth(ui, cx, Rect::new(r.x + half + 10.0, r.y, half, h), out);
    let y = r.y + h + 10.0;
    focus(ui, cx, Rect::new(r.x, y, r.w, 92.0), out);
    let y = y + 102.0;
    control_centre::display(ui, cx, 0, Rect::new(r.x, y, r.w, h), out);
    let y = y + h + 10.0;
    sound(ui, cx, Rect::new(r.x, y, r.w, r.bottom() - y), out);
}

/// Four modes side by side. A click on the active one switches it off.
pub fn focus(ui: &mut Ui, cx: &Context, r: Rect, out: &mut Vec<Action>) {
    let (text, second) = (ui.th.text, ui.th.text2);
    ui.slab(r, 22.0, Glass::Tile, [0.0; 4], 1.0);
    let set = cx.cfg.attention.focus;
    ui.label_mid("Focus", r.x + 16.0, r.y + 17.0, 60.0, NAME, text);
    let state = if cx.sys.focus != set {
        format!("{}, while the game runs", cx.sys.focus.name())
    } else {
        cx.sys.focus.name().to_owned()
    };
    ui.label_right(&state, r.right() - 16.0, r.y + 17.0, r.w - 90.0, NOTE, second);
    let step = (r.w - 16.0) / Focus::MODES.len() as f32;
    for (i, m) in Focus::MODES.into_iter().enumerate() {
        let c = (r.x + 8.0 + step * (i as f32 + 0.5), r.y + 49.0);
        let k = sub(id("focus-mode"), i as u64);
        let b = Rect::centred(c.0, c.1, 36.0, 36.0);
        let res = ui.tile(k, b, 18.0, cx.sys.focus == m);
        let on = ui.smooth(sub(k, 5), cx.sys.focus == m);
        ui.symbol(symbol_of(m), c.0, c.1, 15.0, mix(text, ui.th.on_lit, on));
        let name = if m == Focus::DoNotDisturb { "Silent" } else { m.name() };
        ui.label_centre(name, c.0, r.y + 78.0, step, Style::text(10.5, 500), mix(second, text, on));
        if res.clicked {
            out.push(edit(move |c| c.attention.focus = if c.attention.focus == m { Focus::Off } else { m }));
        }
    }
}

fn sound(ui: &mut Ui, cx: &Context, r: Rect, out: &mut Vec<Action>) {
    let (text, second) = (ui.th.text, ui.th.text2);
    let a = &cx.sys.audio;
    ui.slab(r, 22.0, Glass::Tile, [0.0; 4], 1.0);
    let cy = r.y + 26.0;
    let mute = Rect::centred(r.x + 26.0, cy, 28.0, 28.0);
    if cell(ui, "pull-mute", mute).clicked {
        out.push(Action::Mute(Flow::Output));
    }
    ui.symbol(volume_symbol(a), mute.cx(), cy, 15.0, text);
    let level = if a.muted { 0.0 } else { a.volume };
    if let Some(v) = ui.slider(id("pull-volume"), Rect::new(r.x + 50.0, cy - 10.0, r.w - 112.0, 20.0), level, false) {
        out.push(Action::Volume(Flow::Output, v));
    }
    let percent = format!("{:.0} %", level * 100.0);
    ui.label_right(&percent, r.right() - 16.0, cy, 46.0, Style::rounded(11.5, 500).tabular(), second);
    // As many outputs as fit, the one in use first.
    let room = ((r.h - 50.0) / 30.0).floor().max(0.0) as usize;
    let mut list: Vec<_> = a.outputs.iter().collect();
    list.sort_by_key(|o| !o.current);
    for (i, o) in list.into_iter().take(room).enumerate() {
        let row = Rect::new(r.x + 8.0, r.y + 46.0 + i as f32 * 30.0, r.w - 16.0, 29.0);
        let res = ui.row(sub(id("pull-output"), hash_of(&o.id)), row, 14.5, o.current);
        ui.symbol(if o.headphones { glyph::HEADPHONES } else { glyph::SPEAKER }, row.x + 18.0, row.cy(), 13.0, text);
        let w = ui.label_mid(&o.name, row.x + 36.0, row.cy(), row.w * 0.46, Style::text(12.0, 600), text);
        ui.label_mid(&o.device, row.x + 44.0 + w, row.cy(), row.w - 74.0 - w, NOTE, second);
        if o.current {
            ui.tick(row.right() - 16.0, row.cy(), text);
        } else if res.clicked {
            out.push(Action::Endpoint(Flow::Output, o.id.clone()));
        }
    }
}

// --------------------------------------------------------------------------- music and messages

fn messages(ui: &mut Ui, cx: &Context, r: Rect, out: &mut Vec<Action>) {
    let (text, second) = (ui.th.text, ui.th.text2);
    let card = Rect { h: 118.0, ..r };
    now_playing::card(ui, cx, id("pull-music"), card, 22.0, out);
    let list = Rect::new(r.x, card.bottom() + 10.0, r.w, r.bottom() - card.bottom() - 10.0);
    ui.slab(list, 22.0, Glass::Tile, [0.0; 4], 1.0);
    ui.label_mid("Notifications", list.x + 16.0, list.y + 19.0, 120.0, NAME, text);
    let entries: Vec<Entry> = centre::entries(cx);
    let all = Rect::new(list.right() - 78.0, list.y + 7.0, 68.0, 24.0);
    let res = ui.interact(id("pull-all"), all);
    ui.dl.rect(all, 12.0, fade(ui.th.press, res.glow));
    ui.label_centre("Show all", all.cx(), all.cy(), 64.0, Style::text(11.5, 600), mix(second, text, res.glow));
    ui.focus_ring(all, 12.0, res.focused);
    if res.clicked {
        out.push(Action::Toggle(Kind::Centre));
    }
    if entries.is_empty() {
        ui.symbol(glyph::BELL, list.cx(), list.cy() + 2.0, 22.0, ui.th.text3);
        ui.label_centre("All read", list.cx(), list.cy() + 26.0, list.w, NOTE, second);
        return;
    }
    let room = ((list.h - 42.0) / 46.0).floor().max(1.0) as usize;
    for (i, e) in entries.iter().take(room).enumerate() {
        let row = Rect::new(list.x + 7.0, list.y + 36.0 + i as f32 * 46.0, list.w - 14.0, 44.0);
        let res = ui.row(sub(id("pull-entry"), e.key), row, 15.0, false);
        centre::picture(ui, e, Rect::centred(row.x + 23.0, row.cy(), 28.0, 28.0));
        ui.label_mid(&e.title, row.x + 46.0, row.cy() - 8.0, row.w - 88.0, Style::text(12.0, 600), text);
        ui.label_mid(
            if e.body.is_empty() { &e.app } else { &e.body },
            row.x + 46.0,
            row.cy() + 8.0,
            row.w - 58.0,
            NOTE,
            second,
        );
        ui.label_right(&e.age(), row.right() - 10.0, row.cy() - 8.0, 40.0, Style::text(10.5, 400), second);
        if res.clicked {
            centre::open(e, out);
        }
    }
}

fn bottom(ui: &mut Ui, cx: &Context, r: Rect, out: &mut Vec<Action>) {
    let light = ui.th.light;
    let left: [(&str, &str, &str, Action); 3] = [
        ("pull-settings", glyph::SETTINGS, "Settings", Action::Settings(0)),
        ("pull-windows", glyph::DISPLAY, "Windows settings", Action::Open("ms-settings:".into())),
        ("pull-tasks", glyph::GAUGE, "Task Manager", Action::Open(super::menu_bar::task_manager())),
    ];
    let mut x = r.x;
    for (key, g, name, a) in left {
        let w = ui.width(name, TEXT) + 46.0;
        if pill(ui, key, Rect::new(x, r.y, w, r.h), g, name) {
            out.push(Action::Dismiss);
            out.push(a);
        }
        x += w + 8.0;
    }
    let mut x = r.right();
    let right: [(&str, &str, Action); 4] = [
        ("pull-power", glyph::POWER, Action::PowerMenu),
        ("pull-sleep", glyph::SLEEP, Action::Sleep),
        ("pull-lock", glyph::LOCK, Action::Lock),
        (
            "pull-light",
            glyph::APPEARANCE,
            edit(move |c| c.appearance = if light { Appearance::Dark } else { Appearance::Light }),
        ),
    ];
    for (key, g, a) in right {
        x -= r.h;
        let b = Rect::new(x, r.y, r.h, r.h);
        x -= 8.0;
        let k = id(key);
        let res = ui.tile(k, b, r.h * 0.5, false);
        let text = ui.th.text;
        ui.symbol(g, b.cx(), b.cy(), 15.0, text);
        if res.clicked {
            if !matches!(a, Action::Edit(_)) {
                out.push(Action::Dismiss);
            }
            out.push(a);
        }
    }
    let _ = (cx, VK_LEFT, VK_RIGHT);
}

fn pill(ui: &mut Ui, key: &str, r: Rect, symbol: &str, name: &str) -> bool {
    let res = ui.tile(id(key), r, r.h * 0.5, false);
    let text = ui.th.text;
    ui.symbol(symbol, r.x + 20.0, r.cy(), 14.0, text);
    ui.label_mid(name, r.x + 34.0, r.cy(), r.w - 40.0, TEXT, text);
    if res.hovered {
        ui.dl.border(r, r.h * 0.5, 0.8, rgba(0xFFFFFF, 0.16 * res.glow), rgba(0xFFFFFF, 0.02));
    }
    res.clicked
}
