//! Window groups in the spirit of Stage Manager. Windows of one program belong together, and groups can
//! be combined by dragging one onto another. Choosing a group brings all of its windows to the front
//! where they are: nothing is resized, reparented or taken over.

use super::{Action, Context, MARGIN, edit};
use crate::platform::tasks::AppWindow;
use crate::renderer::animation::{OPEN, SNAP};
use crate::renderer::draw::{Rect, fade, mix, rgba};
use crate::renderer::materials::Glass;
use crate::renderer::text::Style;
use crate::ui::{Ui, glyph, hash_of, id, sub};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

const CARD: (f32, f32) = (236.0, 190.0);
const GAP: f32 = 14.0;
const PAD: f32 = 20.0;
const FOOT: f32 = 52.0;
const HEAD: f32 = 44.0;
/// More groups than this do not fit on one page, the rest stays reachable through the dock.
const MOST: usize = 12;

const NAME: Style = Style::text(13.0, 600);
const NOTE: Style = Style::text(11.5, 400);

pub struct Group<'a> {
    pub key: u64,
    pub name: String,
    pub windows: Vec<&'a AppWindow>,
    /// Put together by the user, so it can be taken apart again.
    pub combined: bool,
}

impl Group<'_> {
    fn ids(&self) -> Vec<isize> {
        self.windows.iter().map(|w| w.hwnd).collect()
    }
}

/// Groups in a stable order: those made by the user first, then one per program.
pub fn list<'a>(cx: &Context<'a>) -> Vec<Group<'a>> {
    let all = &cx.sys.tasks.windows;
    let mut out: Vec<Group> = Vec::new();
    let mut used: Vec<isize> = Vec::new();
    for set in &cx.sys.groups {
        let windows: Vec<&AppWindow> = all.iter().filter(|w| set.contains(&w.hwnd)).collect();
        if windows.is_empty() {
            continue;
        }
        used.extend(windows.iter().map(|w| w.hwnd));
        let mut names: Vec<String> = Vec::new();
        for w in &windows {
            let n = cx.sys.app_of(w).name;
            if !names.contains(&n) {
                names.push(n);
            }
        }
        out.push(Group { key: sub(id("group-set"), set[0] as u64), name: names.join(" + "), windows, combined: true });
    }
    for w in all.iter().filter(|w| !used.contains(&w.hwnd)) {
        let app = cx.sys.app_of(w);
        let key = sub(id("group-app"), hash_of(&app.id.to_lowercase()));
        match out.iter_mut().find(|g| g.key == key) {
            Some(g) => g.windows.push(w),
            None => out.push(Group { key, name: app.name, windows: vec![w], combined: false }),
        }
    }
    out.truncate(MOST);
    out
}

fn grid(n: usize, screen: f32) -> (usize, usize) {
    let fit = ((screen - 80.0 - PAD * 2.0 + GAP) / (CARD.0 + GAP)).floor().max(1.0) as usize;
    let cols = n.clamp(1, fit.min(4));
    (cols, n.div_ceil(cols).max(1))
}

/// Size of the panel on a screen of this width.
pub fn size(cx: &Context, screen: f32) -> (f32, f32) {
    let (cols, rows) = grid(list(cx).len(), screen);
    let w = (cols as f32 * (CARD.0 + GAP) - GAP + PAD * 2.0).max(608.0);
    (w, HEAD + rows as f32 * (CARD.1 + GAP) - GAP + PAD + desks_height(cx) + spaces_height(cx, w) + FOOT)
}

/// Windows whose last look is remembered.
pub const PICTURES: usize = 24;

/// Key of the picture a window had when the panel was open before.
pub fn still_key(hwnd: isize) -> u64 {
    sub(id("window-still"), hwnd as u64)
}

const DESKS: f32 = 48.0;
const SPACE: (f32, f32) = (180.0, 74.0);

fn desks_height(cx: &Context) -> f32 {
    if cx.sys.desks.len() > 1 { DESKS } else { 0.0 }
}

fn space_columns(w: f32) -> usize {
    ((w - PAD * 2.0 + 10.0) / (SPACE.0 + 10.0)).floor().max(1.0) as usize
}

/// One more place than there are workspaces, for the button that keeps the present one.
fn spaces_height(cx: &Context, w: f32) -> f32 {
    let n = (cx.sys.workspaces.len() + 1).min(crate::config::workspaces::MOST);
    34.0 + n.div_ceil(space_columns(w)) as f32 * (SPACE.1 + 10.0)
}

#[derive(Default)]
pub struct State {
    selected: Option<usize>,
    drag: Option<Drag>,
    /// Workspace whose name is being typed.
    naming: Option<(usize, String)>,
}

struct Drag {
    key: u64,
    from: (f32, f32),
    active: bool,
}

pub fn draw(ui: &mut Ui, cx: &Context, st: &mut State, surface: (f32, f32), out: &mut Vec<Action>) {
    let groups = list(cx);
    let r = Rect::new(MARGIN, MARGIN, surface.0 - MARGIN * 2.0, surface.1 - MARGIN * 2.0);
    ui.slab(r, 34.0, Glass::Panel, [0.0; 4], 1.0);
    ui.claim(r);
    let (text, second) = (ui.th.text, ui.th.text2);
    ui.label_mid("Window groups", r.x + PAD + 4.0, r.y + 27.0, 200.0, Style::text(15.0, 600), text);
    let hint = if groups.len() > 1 { "Drag one group onto another to combine them" } else { "" };
    ui.label_right(hint, r.right() - PAD - 4.0, r.y + 27.0, 280.0, NOTE, second);

    naming(ui, st, out);
    let n = groups.len();
    let cols = ((r.w - PAD * 2.0 + GAP) / (CARD.0 + GAP)).round().max(1.0) as usize;
    if let Some(choice) = keys(ui, st, n, cols, out) {
        choose(&groups[choice], out);
    }
    if n == 0 {
        ui.label_centre("No windows are open", r.cx(), r.y + HEAD + CARD.1 * 0.5, 300.0, NAME, second);
    }

    let pointer = ui.pointer();
    if ui.st.input.released.is_some()
        && let Some(d) = st.drag.take()
        && d.active
    {
        let target = (0..n).find(|i| groups[*i].key != d.key && place(r, *i, cols).contains(pointer));
        let desk = desk_places(cx, r).into_iter().position(|p| p.contains(pointer)).map(|i| &cx.sys.desks[i]);
        if let Some(g) = groups.iter().find(|g| g.key == d.key) {
            if let Some(t) = target {
                out.push(Action::Combine(groups[t].ids(), g.ids()));
            } else if let Some(desk) = desk.filter(|d| !d.current) {
                out.push(Action::SendToDesk(g.ids(), desk.id));
            }
        }
        ui.keep_moving();
    }
    let dragging = st.drag.as_ref().filter(|d| d.active).map(|d| d.key);
    desks(ui, cx, r, dragging.is_some(), out);
    spaces(ui, cx, st, r, out);
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|i| Some(groups[*i].key) == dragging);
    for i in order {
        let g = &groups[i];
        let home = place(r, i, cols);
        let k = sub(g.key, 1);
        let mut c = Rect { x: ui.anim(sub(k, 1), home.x, SNAP), y: ui.anim(sub(k, 2), home.y, SNAP), ..home };
        let res = ui.interact(g.key, home);
        let carried = dragging == Some(g.key);
        if carried {
            c = Rect::centred(pointer.0, pointer.1, home.w, home.h).scaled(0.8);
        } else if let Some(d) = st.drag.as_mut().filter(|d| d.key == g.key) {
            d.active = (pointer.0 - d.from.0).hypot(pointer.1 - d.from.1) > 8.0;
            ui.keep_moving();
        } else if res.held && st.drag.is_none() {
            st.drag = Some(Drag { key: g.key, from: pointer, active: false });
        }
        let aimed = dragging.is_some() && !carried && home.contains(pointer);
        card(ui, cx, g, c, st.selected == Some(i), aimed, &res, out);
        if res.clicked && dragging.is_none() {
            choose(g, out);
        }
    }

    ui.rule(r.x + PAD, r.bottom() - FOOT + 6.0, r.w - PAD * 2.0);
    let cy = r.bottom() - FOOT * 0.5 + 3.0;
    ui.label_mid("Show only the chosen group", r.x + PAD + 4.0, cy, 260.0, NAME, text);
    if ui.switch(id("groups-alone"), r.right() - PAD - 4.0, cy, cx.cfg.group_alone) {
        out.push(edit(|c| c.group_alone = !c.group_alone));
    }
}

/// Keys while a workspace gets its name.
fn naming(ui: &mut Ui, st: &mut State, out: &mut Vec<Action>) {
    let Some((i, name)) = &mut st.naming else { return };
    name.extend(std::mem::take(&mut ui.st.input.text).chars().filter(|c| !c.is_control()));
    *name = name.chars().take(32).collect();
    let mut done = false;
    for k in std::mem::take(&mut ui.st.input.keys) {
        match VIRTUAL_KEY(k) {
            VK_BACK => {
                name.pop();
            }
            VK_RETURN => {
                out.push(Action::RenameWorkspace(*i, name.clone()));
                done = true;
            }
            VK_ESCAPE => done = true,
            _ => {}
        }
    }
    if done {
        st.naming = None;
        ui.keep_moving();
    }
}

/// Places of the virtual desktops in a row above the workspaces.
fn desk_places(cx: &Context, r: Rect) -> Vec<Rect> {
    let n = cx.sys.desks.len();
    if n < 2 {
        return Vec::new();
    }
    let y = r.bottom() - FOOT - spaces_height(cx, r.w) - DESKS + 8.0;
    let room = r.w - PAD * 2.0 - 84.0;
    let w = (room / n as f32 - 8.0).clamp(40.0, 130.0);
    (0..n)
        .map(|i| Rect::new(r.x + PAD + 84.0 + i as f32 * (w + 8.0), y, w, 30.0))
        .filter(|p| p.right() <= r.right() - PAD + 1.0)
        .collect()
}

fn desks(ui: &mut Ui, cx: &Context, r: Rect, carrying: bool, out: &mut Vec<Action>) {
    let places = desk_places(cx, r);
    let Some(first) = places.first() else { return };
    let (text, second) = (ui.th.text, ui.th.text2);
    let pointer = ui.pointer();
    ui.label_mid("Desktops", r.x + PAD + 4.0, first.cy(), 80.0, NAME, if carrying { text } else { second });
    for (p, d) in places.iter().zip(&cx.sys.desks) {
        let key = sub(id("desk"), d.id.to_u128() as u64);
        let res = ui.tile(key, *p, 15.0, d.current);
        let on = ui.smooth(sub(key, 5), d.current);
        // While a group is carried around, the other desktops offer themselves.
        let aimed = ui.smooth(sub(key, 6), carrying && !d.current && p.contains(pointer));
        let hint = ui.smooth(sub(key, 7), carrying && !d.current);
        let a = fade(ui.th.accent, hint * 0.5 + aimed * 0.5);
        ui.dl.border(*p, 15.0, 1.6, a, a);
        ui.label_centre(&d.name, p.cx(), p.cy(), p.w - 14.0, Style::text(12.0, 600), mix(text, ui.th.on_lit, on));
        if res.clicked && !d.current && !carrying {
            out.push(Action::Desk(d.id));
        }
    }
}

fn spaces(ui: &mut Ui, cx: &Context, st: &mut State, r: Rect, out: &mut Vec<Action>) {
    let (text, second) = (ui.th.text, ui.th.text2);
    let all = &cx.sys.workspaces;
    let top = r.bottom() - FOOT - spaces_height(cx, r.w);
    ui.rule(r.x + PAD, top, r.w - PAD * 2.0);
    ui.label_mid("Workspaces", r.x + PAD + 4.0, top + 18.0, 120.0, NAME, text);
    let hint = if all.is_empty() {
        "Keeps which windows are open and where they are"
    } else {
        "A click brings the windows back, and starts what is missing"
    };
    ui.label_right(hint, r.right() - PAD - 4.0, top + 18.0, 360.0, NOTE, second);
    let cols = space_columns(r.w);
    let cell = |i: usize| {
        Rect::new(
            r.x + PAD + (i % cols) as f32 * (SPACE.0 + 10.0),
            top + 34.0 + (i / cols) as f32 * (SPACE.1 + 10.0),
            SPACE.0,
            SPACE.1,
        )
    };
    for (i, w) in all.iter().enumerate() {
        let key = sub(id("workspace"), i as u64);
        let c = cell(i);
        let named = st.naming.as_ref().filter(|n| n.0 == i).map(|n| n.1.clone());
        let res = ui.tile(key, c, 18.0, false);
        let on = ui.smooth(sub(key, 5), cx.sys.workspace == Some(i));
        let a = fade(ui.th.accent, on * 0.9);
        ui.dl.border(c, 18.0, 1.6, a, a);
        match &named {
            Some(n) => {
                let f = Rect::new(c.x + 8.0, c.y + 7.0, c.w - 16.0, 25.0);
                let accent = ui.th.accent;
                ui.dl.rect(f, 8.0, ui.th.track);
                ui.dl.border(f, 8.0, 1.4, accent, accent);
                let x = ui.label_mid(n, f.x + 8.0, f.cy(), f.w - 20.0, NAME, text);
                ui.dl.rect(Rect::new(f.x + 9.0 + x, f.cy() - 7.5, 1.6, 15.0), 0.8, accent);
            }
            None => {
                ui.label_mid(&w.name, c.x + 13.0, c.y + 19.0, c.w - 26.0 - 66.0 * res.glow, NAME, text);
            }
        }
        // Programs of the workspace, each once.
        let mut apps: Vec<&str> = Vec::new();
        for p in &w.windows {
            if !apps.contains(&p.launch.as_str()) {
                apps.push(&p.launch);
            }
        }
        let mut x = c.x + 24.0;
        for a in apps.iter().take(5) {
            ui.app_icon(hash_of(&a.to_lowercase()), a, Rect::centred(x, c.bottom() - 21.0, 22.0, 22.0), true, 1.0);
            x += 25.0;
        }
        if apps.len() > 5 {
            ui.label_mid(&format!("+{}", apps.len() - 5), x - 8.0, c.bottom() - 21.0, 30.0, NOTE, second);
        }
        // Keep again, rename, delete.
        let mut over = false;
        if named.is_none() {
            for (k, g) in [glyph::DELETE, glyph::RENAME, glyph::REFRESH].into_iter().enumerate() {
                let b = Rect::centred(c.right() - 18.0 - k as f32 * 23.0, c.y + 18.0, 22.0, 22.0);
                let hit = ui.respond(sub(key, 20 + k as u64), b, false);
                over |= hit.hovered;
                let show = res.glow.max(hit.glow);
                ui.dl.rect(b, 11.0, fade(ui.th.press, hit.glow));
                ui.symbol(g, b.cx(), b.cy(), 10.5, fade(text, show));
                if hit.clicked {
                    match k {
                        0 => out.push(Action::DropWorkspace(i)),
                        1 => st.naming = Some((i, w.name.clone())),
                        _ => out.push(Action::KeepWorkspace(Some(i))),
                    }
                    ui.keep_moving();
                }
            }
        }
        if res.clicked && named.is_none() && !over {
            out.push(Action::Workspace(i));
        }
    }
    if all.len() < crate::config::workspaces::MOST {
        let c = cell(all.len());
        let res = ui.tile(id("workspace-new"), c, 18.0, false);
        ui.symbol(glyph::ADD, c.cx(), c.y + 26.0, 15.0, text);
        ui.label_centre("Keep this desktop", c.cx(), c.y + 53.0, c.w - 16.0, Style::text(12.0, 600), text);
        if res.clicked {
            st.naming = None;
            out.push(Action::KeepWorkspace(None));
        }
    }
}

fn place(r: Rect, i: usize, cols: usize) -> Rect {
    let (c, row) = ((i % cols) as f32, (i / cols) as f32);
    Rect::new(r.x + PAD + c * (CARD.0 + GAP), r.y + HEAD + row * (CARD.1 + GAP), CARD.0, CARD.1)
}

fn choose(g: &Group, out: &mut Vec<Action>) {
    // `Stage` first: the panel closes without giving the focus back.
    out.push(Action::Stage(g.ids()));
}

fn keys(ui: &mut Ui, st: &mut State, n: usize, cols: usize, out: &mut Vec<Action>) -> Option<usize> {
    if st.naming.is_some() {
        return None;
    }
    let pressed = std::mem::take(&mut ui.st.input.keys);
    for k in pressed {
        let step = |by: i32| -> Option<usize> {
            let i = st.selected.map_or(if by > 0 { -1 } else { n as i32 }, |i| i as i32);
            (n > 0).then(|| (i + by).rem_euclid(n as i32) as usize)
        };
        match VIRTUAL_KEY(k) {
            VK_ESCAPE => out.push(Action::Dismiss),
            VK_RIGHT => st.selected = step(1),
            VK_LEFT => st.selected = step(-1),
            VK_DOWN => st.selected = step(if st.selected.is_some() { cols as i32 } else { 1 }),
            VK_UP => st.selected = step(if st.selected.is_some() { -(cols as i32) } else { -1 }),
            VK_RETURN | VK_SPACE if st.selected.is_some() => return st.selected.filter(|i| *i < n),
            v if (VK_1.0..=VK_9.0).contains(&v.0) && ((v.0 - VK_1.0) as usize) < n => {
                return Some((v.0 - VK_1.0) as usize);
            }
            // Tab belongs to the toolkit.
            _ => ui.st.input.keys.push(k),
        }
    }
    None
}

fn card(
    ui: &mut Ui,
    cx: &Context,
    g: &Group,
    r: Rect,
    selected: bool,
    aimed: bool,
    res: &crate::ui::Response,
    out: &mut Vec<Action>,
) {
    let (text, second) = (ui.th.text, ui.th.text2);
    let show = ui.anim_from(sub(g.key, 9), 0.0, 1.0, OPEN);
    let lift = ui.smooth(sub(g.key, 10), aimed);
    let press = ui.smooth(sub(g.key, 11), res.held);
    let r = r.scaled((0.94 + 0.06 * show) * (1.0 + 0.02 * res.glow - 0.02 * press + 0.03 * lift));
    let tint = fade(ui.th.lit, 0.03 + 0.06 * res.glow + 0.10 * lift);
    ui.slab(r, 22.0, Glass::Tile, tint, 1.0);
    if lift > 0.01 {
        let a = fade(ui.th.accent, lift);
        ui.dl.border(r, 22.0, 2.0, a, a);
    }
    ui.focus_ring(r, 22.0, selected || res.focused);

    // The window used last is the big one. Up to two others stand next to it.
    let mut shown = g.windows.clone();
    shown.sort_by_key(|w| (w.minimised, w.hwnd != cx.sys.tasks.foreground));
    let area = Rect::new(r.x + 12.0, r.y + 12.0, r.w - 24.0, r.h - 58.0);
    let rest = shown.len().min(3).saturating_sub(1);
    let main = if rest == 0 { area } else { Rect { w: area.w * 0.66, ..area } };
    for (i, w) in shown.iter().take(3).enumerate() {
        let t = match i {
            0 => main,
            i => {
                let h = (area.h - 8.0) * 0.5;
                Rect::new(main.right() + 8.0, area.y + (i as f32 - 1.0) * (h + 8.0), area.w - main.w - 8.0, h)
            }
        };
        let hole = if ui.th.light { rgba(0xFFFFFF, 0.26) } else { rgba(0x000000, 0.20) };
        ui.dl.rect(t, 10.0, hole);
        if w.minimised {
            // Windows keeps no picture of minimised windows. Ours is from the last time this panel was open.
            if let Some(still) = ui.icons.get(still_key(w.hwnd)) {
                ui.dl.icon(still, t.inset(3.0), 8.0, [0.62, 0.62, 0.62, 1.0]);
            }
            let app = cx.sys.app_of(w);
            let s = (t.h * 0.5).min(52.0);
            ui.app_icon(hash_of(&app.id.to_lowercase()), &app.id, Rect::centred(t.cx(), t.cy(), s, s), true, 0.75);
        } else {
            ui.st.thumbs.push((w.hwnd, t.inset(3.0)));
        }
    }

    let cy = r.bottom() - 24.0;
    let mut x = r.x + 14.0;
    let mut seen: Vec<String> = Vec::new();
    for w in &g.windows {
        let app = cx.sys.app_of(w);
        if seen.len() == 3 || seen.contains(&app.id) {
            continue;
        }
        ui.app_icon(hash_of(&app.id.to_lowercase()), &app.id, Rect::centred(x + 11.0, cy, 24.0, 24.0), true, 1.0);
        x += 27.0;
        seen.push(app.id);
    }
    x += 6.0;
    let split = Rect::centred(r.right() - 24.0, cy, 26.0, 26.0);
    let max = r.right() - 14.0 - x - if g.combined { 30.0 } else { 0.0 };
    ui.label_mid(&g.name, x, cy - 8.0, max, NAME, text);
    let count = match g.windows.len() {
        1 => "1 window".to_owned(),
        n => format!("{n} windows"),
    };
    ui.label_mid(&count, x, cy + 8.0, max, NOTE, second);
    if g.combined {
        let b = ui.respond(sub(g.key, 12), split, false);
        ui.dl.rect(split, 13.0, fade(ui.th.press, 0.5 + b.glow));
        ui.symbol(glyph::CLOSE, split.cx(), split.cy(), 9.0, text);
        if b.clicked {
            out.push(Action::Separate(g.ids()));
        }
    }
}
