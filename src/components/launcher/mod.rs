//! Spotlight-style launcher: applications, files, Windows settings, actions, sums and the web.

mod search;

use super::pages::Page;
use super::{Action, Context, Kind, MARGIN, MenuItem, edit};
use crate::config::settings::{Appearance, Focus, ThemeId};
use crate::platform::files::File;
use crate::renderer::animation::{Motion, QUICK, SMOOTH};
use crate::renderer::draw::{Rect, fade, rgba};
use crate::renderer::materials::Glass;
use crate::renderer::text::Style;
use crate::ui::{Ui, glyph, hash_of, id, sub};
use crate::utils::fold;
use search::{Filter, Hit, Picture, search, suggestions};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub const WIDTH: f32 = 640.0;
const FIELD: f32 = 58.0;
const CHIPS: f32 = 42.0;
const ROW: f32 = 52.0;
const VISIBLE: usize = 7;
const SUGGESTED: usize = 7;
pub const HEIGHT: f32 = FIELD + CHIPS + ROW * VISIBLE as f32 + 10.0;

const INPUT: Style = Style::text(21.0, 400);
const TITLE: Style = Style::text(15.0, 600);
const SUB: Style = Style::text(11.5, 400);

pub struct State {
    pub query: String,
    caret: usize,
    hits: Vec<Hit>,
    selected: usize,
    scroll: f32,
    filter: Filter,
    stale: bool,
    /// Text for which files have been asked for.
    asked: String,
    /// Every application in a grid, as long as nothing is typed.
    pub all: bool,
    /// Id and name in alphabetical order, read when the grid opens.
    sorted: Vec<(String, String)>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            query: String::new(),
            caret: 0,
            hits: Vec::new(),
            selected: 0,
            scroll: 0.0,
            filter: Filter::All,
            stale: true,
            asked: String::new(),
            all: false,
            sorted: Vec::new(),
        }
    }
}

impl State {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The application list changed while the launcher was open.
    pub fn invalidate(&mut self) {
        self.stale = true;
        self.sorted.clear();
    }

    fn insert(&mut self, s: &str) {
        self.query.insert_str(self.caret, s);
        self.caret += s.len();
        self.changed();
    }

    fn changed(&mut self) {
        self.stale = true;
        self.selected = 0;
        self.scroll = 0.0;
    }

    fn previous(&self) -> usize {
        self.query[..self.caret].char_indices().next_back().map_or(0, |(i, _)| i)
    }

    fn next(&self) -> usize {
        self.query[self.caret..].chars().next().map_or(self.caret, |c| self.caret + c.len_utf8())
    }
}

fn run(st: &State, hit: &Hit, out: &mut Vec<Action>) {
    let q = st.query.trim().to_owned();
    if !q.is_empty() && hit.filter != Filter::Sum {
        out.push(edit(move |c| {
            c.launcher.recent_searches.retain(|r| !r.eq_ignore_ascii_case(&q));
            c.launcher.recent_searches.insert(0, q.clone());
            c.launcher.recent_searches.truncate(8);
        }));
    }
    out.push(Action::Dismiss);
    out.push(hit.action.clone());
}

const COLUMNS: usize = 7;
const CELL: f32 = 92.0;
const BAR: f32 = 46.0;

/// Arrow keys and Enter in the grid of all applications. Letters go to the search field.
fn grid_keys(ui: &mut Ui, st: &mut State, out: &mut Vec<Action>) {
    let n = st.sorted.len();
    let pressed = std::mem::take(&mut ui.st.input.keys);
    for k in pressed {
        let by = match VIRTUAL_KEY(k) {
            VK_RIGHT => 1,
            VK_LEFT => -1,
            VK_DOWN => COLUMNS as i32,
            VK_UP => -(COLUMNS as i32),
            VK_NEXT => COLUMNS as i32 * 4,
            VK_PRIOR => -(COLUMNS as i32) * 4,
            VK_HOME => -(n as i32),
            VK_END => n as i32,
            VK_ESCAPE => {
                st.all = false;
                ui.keep_moving();
                continue;
            }
            VK_RETURN => {
                if let Some((app, _)) = st.sorted.get(st.selected) {
                    out.push(Action::Dismiss);
                    out.push(Action::Launch(app.clone()));
                }
                continue;
            }
            _ => {
                ui.st.input.keys.push(k);
                continue;
            }
        };
        st.selected = (st.selected as i32 + by).clamp(0, n as i32 - 1).max(0) as usize;
        let row = (st.selected / COLUMNS) as f32 * CELL;
        let room = HEIGHT - FIELD - BAR;
        st.scroll = st.scroll.clamp((row + CELL - room + 12.0).max(0.0), row.max(0.0));
    }
}

pub fn draw(ui: &mut Ui, cx: &Context, st: &mut State, out: &mut Vec<Action>) {
    if st.all && st.query.is_empty() {
        grid_keys(ui, st, out);
    } else if st.query.is_empty() && ui.st.input.key(VK_DOWN) {
        open_grid(st);
    }
    keys(ui, st, out);
    if st.stale {
        st.stale = false;
        st.hits = search(cx, st);
        st.selected = st.selected.min(st.hits.len().saturating_sub(1));
        let q = st.query.trim();
        let sum = st.hits.first().is_some_and(|h| h.filter == Filter::Sum);
        if !sum
            && cx.cfg.launcher.files
            && q.chars().count() >= 2
            && matches!(st.filter, Filter::All | Filter::Files)
            && st.asked != q
        {
            st.asked = q.to_owned();
            out.push(Action::Files(st.asked.clone()));
        }
    }

    let empty = st.query.trim().is_empty();
    let suggested = if empty { suggestions(cx) } else { Vec::new() };
    let recents: Vec<String> =
        if empty { cx.cfg.launcher.recent_searches.iter().take(4).cloned().collect() } else { Vec::new() };
    let documents: &[File] = if empty && cx.cfg.launcher.recent_documents { &cx.sys.recent } else { &[] };
    let rows = st.hits.len().min(VISIBLE);
    let grid = st.all && empty;
    let body = if grid {
        HEIGHT - FIELD
    } else if empty {
        let apps = if suggested.is_empty() { 0.0 } else { 116.0 };
        let searches = if recents.is_empty() { 0.0 } else { recents.len() as f32 * 36.0 + 12.0 };
        // Documents and earlier searches share the space below the programs.
        let lists =
            if documents.is_empty() { searches } else { searches.max(documents.len().min(4) as f32 * 36.0 + 12.0) };
        apps + if lists > 0.0 { lists + 22.0 } else { 0.0 } + BAR
    } else {
        CHIPS + rows as f32 * ROW + 10.0
    };
    let h = FIELD + ui.anim_from(id("launcher-height"), 0.0, body, Motion(0.26, 0.9));
    let panel = Rect::new(MARGIN, MARGIN, WIDTH, h);
    let radius = 28.0f32.min(panel.h * 0.5);
    ui.slab(panel, radius, Glass::Panel, [0.0; 4], 1.0);
    ui.claim(panel);

    field(ui, st, Rect::new(panel.x, panel.y, panel.w, FIELD));
    if body < 1.0 {
        return;
    }
    ui.rule(panel.x + 20.0, panel.y + FIELD, panel.w - 40.0);
    ui.clip(Rect::new(panel.x, panel.y + FIELD, panel.w, (h - FIELD - 2.0).max(0.0)));
    if grid {
        all_apps(ui, cx, st, panel, out);
        bar(ui, st, Rect::new(panel.x, panel.bottom() - BAR, panel.w, BAR), out);
    } else if empty {
        start_page(ui, cx, st, &suggested, &recents, documents, panel, out);
        bar(ui, st, Rect::new(panel.x, panel.bottom() - BAR, panel.w, BAR), out);
    } else {
        results(ui, st, panel, rows, out);
    }
    ui.unclip();
}

fn open_grid(st: &mut State) {
    (st.all, st.selected, st.scroll) = (true, 0, 0.0);
}

/// What the Start menu has at its lower edge: all applications, settings and the power button.
fn bar(ui: &mut Ui, st: &mut State, r: Rect, out: &mut Vec<Action>) {
    let (text, second) = (ui.th.text, ui.th.text2);
    ui.rule(r.x + 20.0, r.y, r.w - 40.0);
    let name = if st.all { "Back" } else { "All apps" };
    let style = Style::text(12.0, 600);
    let w = ui.width(name, style) + 46.0;
    let b = Rect::new(r.x + 12.0, r.y + 8.0, w, 30.0);
    let res = ui.row(id("launcher-all"), b, 15.0, false);
    ui.symbol(if st.all { glyph::LEFT } else { glyph::APPS }, b.x + 18.0, b.cy(), 12.5, second);
    ui.label_mid(name, b.x + 33.0, b.cy(), w, style, text);
    if res.clicked {
        if st.all {
            st.all = false;
        } else {
            open_grid(st);
        }
        ui.keep_moving();
    }
    for (i, (key, g)) in
        [("launcher-power", glyph::POWER), ("launcher-settings", glyph::SETTINGS)].into_iter().enumerate()
    {
        let b = Rect::centred(r.right() - 29.0 - i as f32 * 36.0, r.y + 23.0, 32.0, 32.0);
        let res = ui.row(id(key), b, 16.0, false);
        ui.symbol(g, b.cx(), b.cy(), 14.5, text);
        if res.clicked && i == 0 {
            out.push(Action::Menu(b, true, power_menu()));
        } else if res.clicked {
            out.push(Action::Dismiss);
            out.push(Action::Open("ms-settings:".into()));
        }
    }
}

pub fn power_menu() -> Vec<MenuItem> {
    vec![
        MenuItem::new("Lock", Action::Lock).icon(glyph::LOCK),
        MenuItem::new("Sleep", Action::Sleep).icon(glyph::SLEEP),
        MenuItem::separator(),
        MenuItem::new("Sign out", Action::SignOut).icon(glyph::EXIT),
        MenuItem::new("Restart", Action::Restart).icon(glyph::REFRESH),
        MenuItem::new("Shut down", Action::ShutDown).icon(glyph::POWER),
    ]
}

fn all_apps(ui: &mut Ui, cx: &Context, st: &mut State, panel: Rect, out: &mut Vec<Action>) {
    if st.sorted.is_empty() {
        let mut l: Vec<(String, String, String)> =
            cx.sys.index.list.iter().map(|a| (fold(&a.name), a.id.clone(), a.name.clone())).collect();
        l.sort();
        st.sorted = l.into_iter().map(|(_, id, name)| (id, name)).collect();
    }
    let text = ui.th.text;
    let view = Rect::new(panel.x, panel.y + FIELD + 1.0, panel.w, HEIGHT - FIELD - BAR - 1.0);
    let tall = st.sorted.len().div_ceil(COLUMNS) as f32 * CELL + 12.0;
    st.scroll = (st.scroll - ui.st.input.wheel * CELL).clamp(0.0, (tall - view.h).max(0.0));
    let scroll = ui.anim(id("launcher-grid"), st.scroll, SMOOTH);
    let w = (panel.w - 24.0) / COLUMNS as f32;
    ui.clip(view);
    for (i, (app, name)) in st.sorted.iter().enumerate() {
        let cell = Rect::new(
            panel.x + 12.0 + (i % COLUMNS) as f32 * w,
            view.y + 6.0 + (i / COLUMNS) as f32 * CELL - scroll,
            w,
            CELL,
        );
        if cell.bottom() < view.y || cell.y > view.bottom() {
            continue;
        }
        let res = ui.row(sub(id("grid"), hash_of(app)), cell.inset(2.0), 16.0, st.selected == i);
        ui.app_icon(hash_of(&app.to_lowercase()), app, Rect::centred(cell.cx(), cell.y + 35.0, 44.0, 44.0), true, 1.0);
        ui.label_centre(name, cell.cx(), cell.y + 74.0, w - 12.0, SUB, text);
        if res.clicked {
            out.push(Action::Dismiss);
            out.push(Action::Launch(app.clone()));
        }
    }
    ui.unclip();
    if tall > view.h {
        let len = (view.h * view.h / tall).max(30.0);
        let y = view.y + (view.h - len) * (scroll / (tall - view.h)).clamp(0.0, 1.0);
        ui.dl.rect(Rect::new(panel.right() - 7.0, y, 2.5, len), 1.2, fade(text, 0.22));
    }
}

fn keys(ui: &mut Ui, st: &mut State, out: &mut Vec<Action>) {
    let ctrl = crate::platform::window::key_down(VK_CONTROL);
    let typed = std::mem::take(&mut ui.st.input.text);
    if !typed.is_empty() && !ctrl {
        // A leading space is usually the rest of Alt+Space.
        let t = if st.query.is_empty() { typed.trim_start() } else { &typed };
        if !t.is_empty() {
            st.insert(t);
        }
    }
    for k in std::mem::take(&mut ui.st.input.keys) {
        match VIRTUAL_KEY(k) {
            VK_ESCAPE if st.query.is_empty() => out.push(Action::Dismiss),
            VK_ESCAPE => st.reset(),
            VK_BACK if st.caret > 0 => {
                let from =
                    if ctrl { st.query[..st.caret].trim_end().rfind(' ').map_or(0, |i| i + 1) } else { st.previous() };
                st.query.replace_range(from..st.caret, "");
                st.caret = from;
                st.changed();
            }
            VK_DELETE if st.caret < st.query.len() => {
                let to = st.next();
                st.query.replace_range(st.caret..to, "");
                st.changed();
            }
            VK_LEFT => st.caret = st.previous(),
            VK_RIGHT => st.caret = st.next(),
            VK_HOME => st.caret = 0,
            VK_END => st.caret = st.query.len(),
            VK_V if ctrl => {
                if let Some(t) = crate::platform::window::clipboard_text() {
                    let line: String = t.lines().next().unwrap_or("").chars().take(200).collect();
                    st.insert(&line);
                }
            }
            VK_DOWN if !st.hits.is_empty() => st.selected = (st.selected + 1) % st.hits.len(),
            VK_UP if !st.hits.is_empty() => st.selected = (st.selected + st.hits.len() - 1) % st.hits.len(),
            VK_TAB => {
                let all = [Filter::All, Filter::Apps, Filter::Files, Filter::Settings, Filter::Actions, Filter::Web];
                let i = all.iter().position(|f| *f == st.filter).unwrap_or(0);
                let back = crate::platform::window::key_down(VK_SHIFT);
                st.filter = all[(i + if back { all.len() - 1 } else { 1 }) % all.len()];
                st.changed();
            }
            VK_RETURN => {
                if st.stale {
                    // Enter arrived together with the last character: run it on the next pass.
                    ui.st.input.keys.push(k);
                    ui.keep_moving();
                } else if let Some(hit) = st.hits.get(st.selected) {
                    run(st, &hit.clone(), out);
                }
            }
            _ => {}
        }
    }
}

fn field(ui: &mut Ui, st: &State, r: Rect) {
    let (text, dim) = (ui.th.text, ui.th.text3);
    let second = ui.th.text2;
    ui.symbol(glyph::SEARCH, r.x + 32.0, r.cy(), 19.0, text);
    let x = r.x + 58.0;
    let max = r.w - 58.0 - 66.0;
    if st.query.is_empty() {
        ui.label_mid("Search", x, r.cy(), max, INPUT, dim);
    }
    let w = ui.label_mid(&st.query, x, r.cy(), max, INPUT, text);
    let before = if st.caret == st.query.len() { w } else { ui.width(&st.query[..st.caret], INPUT) };
    let caret = ui.anim(id("launcher-caret"), before.min(max), Motion(0.09, 1.0));
    let accent = ui.th.accent;
    ui.dl.rect(Rect::new(x + caret + 0.5, r.cy() - 12.5, 2.0, 25.0), 1.0, accent);
    if let Some(h) = st.hits.get(st.selected) {
        let verb = match h.filter {
            Filter::Actions => "Run",
            Filter::Web => "Search",
            Filter::Sum => "Copy",
            _ => "Open",
        };
        // Completes the typed text with the rest of the name, like the reference does.
        let typed = st.query.chars().count();
        let rest: String = if fold(&h.title).starts_with(&fold(&st.query)) {
            h.title.chars().skip(typed).collect()
        } else {
            String::new()
        };
        let hint = if rest.is_empty() { format!(" — {verb}") } else { format!("{rest} — {verb}") };
        ui.label_mid(&hint, x + w + 5.0, r.cy(), max - w - 5.0, INPUT, dim);
        let b = Rect::centred(r.right() - 34.0, r.cy(), 30.0, 30.0);
        picture(ui, &h.picture, b, second);
    }
}

fn picture(ui: &mut Ui, p: &Picture, r: Rect, c: crate::renderer::draw::Color) {
    match p {
        Picture::App(a) => ui.app_icon(hash_of(&a.to_lowercase()), a, r, true, 1.0),
        Picture::File(path, folder) => file_icon(ui, path, *folder, r),
        Picture::Symbol(g) => {
            ui.plate(r, 1.0);
            let c = if ui.th.light { c } else { rgba(0xFFFFFF, 0.92) };
            ui.symbol(g, r.cx(), r.cy(), r.w * 0.5, c);
        }
    }
}

/// Icon of the file type. Pictures and programs have icons of their own, everything else shares one.
fn file_icon(ui: &mut Ui, path: &str, folder: bool, r: Rect) {
    let end = path.rsplit('\\').next().unwrap_or(path);
    let kind = end.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_lowercase());
    let own = matches!(kind.as_str(), "exe" | "lnk" | "ico" | "url");
    let key = if folder {
        id("file-folder")
    } else if own {
        hash_of(&path.to_lowercase())
    } else {
        sub(id("file-kind"), hash_of(&kind))
    };
    ui.app_icon(key, path, r, false, 1.0);
}

fn start_page(
    ui: &mut Ui,
    cx: &Context,
    st: &mut State,
    apps: &[String],
    recents: &[String],
    documents: &[File],
    panel: Rect,
    out: &mut Vec<Action>,
) {
    let (text, second) = (ui.th.text, ui.th.text2);
    let mut y = panel.y + FIELD + 12.0;
    if !apps.is_empty() {
        let w = (panel.w - 24.0) / SUGGESTED as f32;
        for (i, a) in apps.iter().enumerate() {
            let cell = Rect::new(panel.x + 12.0 + i as f32 * w, y, w, 94.0);
            let res = ui.row(sub(id("suggested"), hash_of(a)), cell.inset(2.0), 16.0, false);
            ui.app_icon(hash_of(&a.to_lowercase()), a, Rect::centred(cell.cx(), cell.y + 35.0, 46.0, 46.0), true, 1.0);
            let name = cx.sys.name_of(a).unwrap_or_default();
            ui.label_centre(&name, cell.cx(), cell.y + 76.0, w - 12.0, SUB, text);
            if res.clicked {
                out.push(Action::Dismiss);
                out.push(Action::Launch(a.clone()));
            }
        }
        y += 104.0;
    }
    let both = !recents.is_empty() && !documents.is_empty();
    let half = if both { (panel.w - 32.0) * 0.5 } else { panel.w - 24.0 };
    let head = Style::text(11.5, 600);
    if !documents.is_empty() {
        let x = panel.x + 12.0;
        ui.label_mid("Recent documents", x + 12.0, y + 10.0, half, head, second);
        for (i, f) in documents.iter().take(4).enumerate() {
            let r = Rect::new(x, y + 22.0 + i as f32 * 36.0, half, 36.0);
            let res = ui.row(sub(id("document"), hash_of(&f.path)), r, 12.0, false);
            file_icon(ui, &f.path, f.folder, Rect::centred(r.x + 22.0, r.cy(), 21.0, 21.0));
            ui.label_mid(&f.name, r.x + 42.0, r.cy(), r.w - 54.0, Style::text(13.0, 400), text);
            if res.clicked {
                out.push(Action::Dismiss);
                out.push(Action::Open(f.path.clone()));
            }
        }
    }
    if !recents.is_empty() {
        let x = if both { panel.x + 20.0 + half } else { panel.x + 12.0 };
        ui.label_mid("Recent searches", x + 12.0, y + 10.0, half, head, second);
        for (i, q) in recents.iter().enumerate() {
            let r = Rect::new(x, y + 22.0 + i as f32 * 36.0, half, 36.0);
            let res = ui.row(sub(id("recent"), hash_of(q)), r, 12.0, false);
            ui.symbol(glyph::RECENT, r.x + 22.0, r.cy(), 14.0, second);
            ui.label_mid(q, r.x + 42.0, r.cy(), r.w - 54.0, Style::text(13.0, 400), text);
            if res.clicked {
                st.query = q.clone();
                st.caret = st.query.len();
                st.changed();
                ui.keep_moving();
            }
        }
    }
}

fn results(ui: &mut Ui, st: &mut State, panel: Rect, rows: usize, out: &mut Vec<Action>) {
    let (text, second) = (ui.th.text, ui.th.text2);
    let mut x = panel.x + 16.0;
    let cy = panel.y + FIELD + CHIPS * 0.5 + 2.0;
    for (f, name) in Filter::CHIPS {
        let w = ui.width(name, SUB) + 22.0;
        let r = Rect::new(x, cy - 12.0, w, 24.0);
        let res = ui.interact(sub(id("chip"), f as u64), r);
        let on = ui.smooth(sub(id("chip-on"), f as u64), st.filter == f);
        let base = crate::renderer::draw::mix(ui.th.hover, ui.th.press, res.glow);
        let accent = ui.th.accent;
        ui.dl.rect(r, 12.0, crate::renderer::draw::mix(base, accent, on));
        let c = crate::renderer::draw::mix(text, ui.th.on_accent, on);
        ui.label_centre(name, r.cx(), r.cy(), w, Style::text(11.5, 500), c);
        if res.clicked {
            st.filter = if st.filter == f { Filter::All } else { f };
            st.changed();
            ui.keep_moving();
        }
        x += w + 8.0;
    }

    let top = panel.y + FIELD + CHIPS;
    if ui.st.input.wheel != 0.0 {
        st.scroll = (st.scroll - ui.st.input.wheel).clamp(0.0, st.hits.len().saturating_sub(VISIBLE) as f32);
    } else {
        let s = st.selected as f32;
        st.scroll = st.scroll.clamp((s - VISIBLE as f32 + 1.0).max(0.0), s.max(st.scroll.min(s)));
    }
    let scroll = ui.anim(id("launcher-scroll"), st.scroll, SMOOTH) * ROW;
    let view = Rect::new(panel.x, top, panel.w, rows as f32 * ROW + 4.0);
    ui.clip(view);
    // One selection slab that glides between the rows.
    if !st.hits.is_empty() {
        let sy = ui.anim(id("launcher-selection"), st.selected as f32, QUICK) * ROW - scroll;
        let slab = Rect::new(panel.x + 12.0, top + sy, panel.w - 24.0, ROW);
        let c = ui.th.press;
        ui.dl.rect(slab, 15.0, c);
        ui.dl.border(slab, 15.0, 0.8, rgba(0xFFFFFF, 0.16), rgba(0xFFFFFF, 0.03));
    }
    let mut chosen = None;
    for (i, h) in st.hits.iter().enumerate() {
        let r = Rect::new(panel.x + 12.0, top + i as f32 * ROW - scroll, panel.w - 24.0, ROW);
        if r.bottom() < view.y || r.y > view.bottom() {
            continue;
        }
        let res = ui.respond(sub(id("hit"), i as u64), r, false);
        ui.dl.rect(r, 15.0, fade(ui.th.hover, res.glow));
        picture(ui, &h.picture, Rect::centred(r.x + 30.0, r.cy(), 32.0, 32.0), second);
        ui.label_mid(&h.title, r.x + 58.0, r.cy() - 8.5, r.w - 76.0, TITLE, text);
        ui.label_mid(&h.detail, r.x + 58.0, r.cy() + 9.5, r.w - 76.0, SUB, second);
        if res.clicked {
            chosen = Some(i);
        }
    }
    ui.unclip();
    if let Some(i) = chosen {
        st.selected = i;
        let h = st.hits[i].clone();
        run(st, &h, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caret_respects_character_borders() {
        let mut st = State::default();
        st.insert("aüb");
        st.caret = st.previous();
        st.caret = st.previous();
        assert_eq!(&st.query[st.caret..], "üb");
        st.caret = st.next();
        assert_eq!(&st.query[st.caret..], "b");
    }
}
