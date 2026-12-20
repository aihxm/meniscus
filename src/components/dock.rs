//! The dock: pinned and running applications on one polished slab.

use super::{Action, AppId, Context, MARGIN, MenuItem, edit, volume_symbol};
use crate::config::settings::Visibility;
use crate::platform::audio::Flow;
use crate::platform::system::windows_dir;
use crate::renderer::animation::{CLOSE, MAGNIFY, Motion, OPEN, QUICK, SMOOTH};
use crate::renderer::draw::{Rect, fade, lerp, rgb, rgba};
use crate::renderer::materials::Glass;
use crate::renderer::text::Style;
use crate::ui::{Ui, glyph, hash_of, id, sub};
use std::collections::HashMap;
use std::f32::consts::PI;
use std::time::Instant;

pub const BIN_FULL: &str = "bin:full";
pub const BIN_EMPTY: &str = "bin:empty";
/// Space between the slab and the screen edge.
pub const GAP: f32 = 8.0;
/// Space above the slab for magnified icons and labels.
const HEADROOM: f32 = 84.0;

#[derive(Clone, Debug, PartialEq)]
enum Item {
    Apps,
    App { app: AppId, windows: Vec<isize>, pinned: bool },
    Divider,
    Status,
    Bin,
}

impl Item {
    fn key(&self) -> u64 {
        match self {
            Item::Apps => id("dock-apps"),
            Item::App { app, .. } => hash_of(&app.id.to_lowercase()),
            Item::Divider => id("dock-divider"),
            Item::Status => id("dock-status"),
            Item::Bin => id("dock-bin"),
        }
    }
}

#[derive(Default)]
pub struct State {
    launching: HashMap<u64, Instant>,
    drag: Option<Drag>,
    /// Set by the application while a menu of this dock is open, so that it stays in place.
    pub pinned_open: bool,
    /// The pointer is over the dock, or has just called it from the screen edge.
    pub revealed: bool,
    /// The dock should not be on screen. Decided by the application.
    pub away: bool,
    /// It has finished leaving.
    pub gone: bool,
}

struct Drag {
    key: u64,
    start: f32,
    active: bool,
}

/// Sizes that follow from the settings and the number of items.
struct Metrics {
    icon: f32,
    pitch: f32,
    pad: f32,
    height: f32,
}

impl Metrics {
    fn new(size: f32) -> Self {
        Self { icon: size, pitch: size * 1.24, pad: size * 0.20, height: (size * 1.5).round() }
    }
}

fn items(cx: &Context) -> Vec<Item> {
    let mut out = vec![Item::Apps];
    let mut rest: Vec<(AppId, Vec<isize>)> = Vec::new();
    for w in &cx.sys.tasks.windows {
        let app = cx.sys.app_of(w);
        match rest.iter_mut().find(|(a, _)| a.id.eq_ignore_ascii_case(&app.id)) {
            Some((_, l)) => l.push(w.hwnd),
            None => rest.push((app, vec![w.hwnd])),
        }
    }
    for p in cx.cfg.dock.pinned.iter().flatten() {
        let Some(name) = cx.sys.name_of(p) else { continue };
        let windows =
            rest.iter().position(|(a, _)| a.id.eq_ignore_ascii_case(p)).map(|i| rest.remove(i).1).unwrap_or_default();
        out.push(Item::App { app: AppId { id: p.clone(), name }, windows, pinned: true });
    }
    out.extend(rest.into_iter().map(|(app, windows)| Item::App { app, windows, pinned: false }));
    out.push(Item::Divider);
    if !cx.cfg.menu_bar {
        out.push(Item::Status);
    }
    out.push(Item::Bin);
    out
}

/// Height of the slab in logical pixels.
pub fn bar_height(cfg: &crate::config::settings::Config) -> f32 {
    Metrics::new(cfg.dock.size).height
}

fn width_of(i: &Item, m: &Metrics) -> f32 {
    match i {
        Item::Divider => m.pitch * 0.42,
        Item::Status => 150.0,
        _ => m.pitch,
    }
}

/// Surface size for the current content, rounded so that single icons do not resize the swap chain.
pub fn size(cx: &Context, screen: f32) -> (f32, f32) {
    let m = Metrics::new(cx.cfg.dock.size);
    let len: f32 = items(cx).iter().map(|i| width_of(i, &m)).sum();
    let w = len + m.pad * 2.0 + cx.cfg.dock.magnification * m.pitch * 3.0 + MARGIN * 2.0;
    (((w / 160.0).ceil() * 160.0).min(screen), HEADROOM + m.height + GAP + 2.0)
}

/// Integral of a raised cosine: how far content moves when the dock swells around the pointer.
fn bulge(t: f32) -> f32 {
    if t <= -1.0 {
        -0.5
    } else if t >= 1.0 {
        0.5
    } else {
        (t + (PI * t).sin() / PI) * 0.5
    }
}

fn swell(t: f32) -> f32 {
    if t.abs() >= 1.0 { 0.0 } else { ((PI * t).cos() + 1.0) * 0.5 }
}

pub fn draw(ui: &mut Ui, cx: &Context, st: &mut State, surface: (f32, f32), out: &mut Vec<Action>) {
    let list = items(cx);
    // A very full dock shrinks instead of running off the screen.
    let wanted = Metrics::new(cx.cfg.dock.size);
    let need: f32 = list.iter().map(|i| width_of(i, &wanted)).sum::<f32>() + wanted.pad * 2.0 + MARGIN;
    let m = Metrics::new(cx.cfg.dock.size * (surface.0 / need).min(1.0));

    let size = ui.anim(id("dock-size"), m.icon, SMOOTH);
    let m = Metrics::new(size);
    let length: f32 = list.iter().map(|i| width_of(i, &m)).sum();
    let len = ui.anim(id("dock-length"), length, SMOOTH);

    let shown = !st.away;
    let hide = 1.0 - ui.anim_from(id("dock-shown"), 0.0, shown as u32 as f32, if shown { OPEN } else { CLOSE });
    st.gone = st.away && hide > 0.996;
    let drop = hide * (m.height + GAP + 30.0);

    let bottom = surface.1 - GAP + drop;
    let top = bottom - m.height;
    let x0 = (surface.0 - len) * 0.5;
    let px = ui.pointer().0 - x0;

    let dragging = st.drag.as_ref().is_some_and(|d| d.active);
    let inside = ui.st.input.inside && hide < 0.5 && !dragging;
    let amount = ui.anim(id("dock-hover"), inside as u32 as f32, MAGNIFY) * cx.cfg.dock.magnification;
    // The pointer position is smoothed only a little; more would feel like lag.
    let at = if inside { px } else { ui.st.input.pos.0 - x0 };
    let reach = m.pitch * 2.6;
    let warp = |b: f32| b + amount * reach * bulge((b - at) / reach);
    let grow = |b: f32| 1.0 + amount * swell((b - at) / reach);

    let bar = Rect::new(x0 + warp(0.0) - m.pad, top, warp(len) - warp(0.0) + m.pad * 2.0, m.height);
    let radius = m.height * 0.345;
    ui.slab(bar, radius, Glass::Dock, [0.0; 4], 1.0);

    // The whole slab catches the pointer; icons add what sticks out above it.
    let mut region = Rect::new(bar.x, bar.y, bar.w, (surface.1 - bar.y).max(1.0));
    let back = ui.respond(id("dock-bar"), bar, false);
    if back.right_clicked {
        let p = ui.pointer();
        out.push(Action::Menu(Rect::new(p.0, bar.y, 0.0, 0.0), true, dock_menu(cx)));
    }

    let mut hovered: Option<(f32, f32, String, u64)> = None;
    let mut cursor = 0.0;
    for item in &list {
        let key = item.key();
        let w = width_of(item, &m);
        let centre = cursor + w * 0.5;
        cursor += w;
        let mut c = ui.anim(sub(key, 1), centre, Motion(0.24, 0.95));
        let appear = ui.anim_from(sub(key, 2), 0.0, 1.0, OPEN);

        if let Some(d) = st.drag.as_ref()
            && d.active
            && d.key == key
        {
            c = ui.pointer().0 - x0;
        }
        let k = grow(c);
        let cx_px = x0 + warp(c);

        match item {
            Item::Divider => {
                let h = m.height * 0.52;
                ui.dl.gradient(
                    Rect::new(cx_px - 0.5, bar.cy() - h * 0.5, 1.0, h),
                    0.0,
                    rgba(0xFFFFFF, 0.30),
                    rgba(0xFFFFFF, 0.10),
                );
                continue;
            }
            Item::Status => {
                status(ui, cx, Rect::centred(cx_px, bar.cy(), w - 8.0, m.height - 14.0), out);
                continue;
            }
            _ => {}
        }

        let side = m.icon * k * (0.5 + 0.5 * appear);
        let mut base = bottom - m.height * 0.205;
        if let Some(t) = st.launching.get(&key).map(|t| t.elapsed().as_secs_f32()) {
            let running = matches!(item, Item::App { windows, .. } if !windows.is_empty());
            let phase = t / 0.62;
            if (running && phase.fract() < 0.08) || t > 3.1 {
                st.launching.remove(&key);
            } else if ui.motion == crate::config::settings::Motion::Full {
                base -= (phase * PI).sin().abs() * m.icon * 0.34 * (1.0 - t / 4.2);
                ui.keep_moving();
            }
        }
        let r = Rect::new(cx_px - side * 0.5, base - side, side, side);
        let cell = Rect::new(cx_px - w * k * 0.5, r.y.min(bar.y + 4.0), w * k, bar.bottom() - r.y.min(bar.y + 4.0));
        let res = ui.respond(key, cell, false);
        if res.glow > 0.02 {
            region = region.union(&cell);
        }
        let press = ui.anim(sub(key, 3), res.held as u32 as f32, QUICK);
        let dim = 1.0 - 0.28 * press;
        let alpha = ui.dl.set_opacity(appear.clamp(0.0, 1.0));
        ui.dl.shadow(Rect { y: r.y + side * 0.035, ..r }.scaled(0.95), side * 0.22, side * 0.055, rgba(0x000000, 0.34));
        let plates = cx.cfg.dock.icon_plates;

        let name = match item {
            Item::Apps => {
                apps_icon(ui, r, dim);
                "Apps".to_owned()
            }
            Item::Bin => {
                let path = if cx.sys.bin_full { BIN_FULL } else { BIN_EMPTY };
                ui.app_icon(hash_of(path), path, r, false, dim);
                "Recycle Bin".to_owned()
            }
            Item::App { app, windows, .. } => {
                ui.app_icon(hash_of(&app.id.to_lowercase()), &app.id, r, plates, dim);
                indicator(ui, sub(key, 4), cx_px, bottom - m.height * 0.095, windows, cx);
                app.name.clone()
            }
            _ => unreachable!(),
        };
        ui.dl.set_opacity(alpha);

        if res.hovered && !dragging {
            hovered = Some((cx_px, r.y, name, key));
        }
        handle(ui, cx, st, item, key, &res, r, out);
    }

    drag_update(ui, cx, st, &list, &m, x0, out);
    if cx.cfg.dock.labels {
        label(ui, hovered, surface.0);
    }
    if !st.away {
        ui.claim(region);
    }
}

/// Place of the slab without magnification, in logical pixels of its monitor.
pub fn at_rest(cx: &Context, width: f32, height: f32) -> Rect {
    let list = items(cx);
    let wanted = Metrics::new(cx.cfg.dock.size);
    let need = |m: &Metrics| list.iter().map(|i| width_of(i, m)).sum::<f32>() + m.pad * 2.0;
    let m = Metrics::new(cx.cfg.dock.size * (size(cx, width).0 / (need(&wanted) + MARGIN)).min(1.0));
    let w = need(&m);
    Rect::new((width - w) * 0.5, height - GAP - m.height, w, m.height)
}

fn handle(
    ui: &mut Ui,
    cx: &Context,
    st: &mut State,
    item: &Item,
    key: u64,
    res: &crate::ui::Response,
    r: Rect,
    out: &mut Vec<Action>,
) {
    let moved = st.drag.as_ref().is_some_and(|d| d.active);
    match item {
        Item::Apps => {
            if res.clicked {
                out.push(Action::Toggle(super::Kind::Launcher));
            }
        }
        Item::Bin => {
            if res.clicked {
                out.push(Action::Open("shell:RecycleBinFolder".into()));
            }
            if res.right_clicked {
                out.push(Action::Menu(
                    r,
                    true,
                    vec![
                        MenuItem::new("Open", Action::Open("shell:RecycleBinFolder".into())),
                        MenuItem::separator(),
                        MenuItem::new("Empty Recycle Bin…", Action::EmptyBin).enabled(cx.sys.bin_full),
                    ],
                ));
            }
        }
        Item::App { app, windows, pinned } => {
            if res.held && *pinned && ui.st.input.inside && st.drag.is_none() {
                st.drag = Some(Drag { key, start: ui.pointer().0, active: false });
            }
            let shift = crate::platform::window::key_down(windows::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT);
            if res.middle_clicked || (res.clicked && !moved && (windows.is_empty() || shift)) {
                st.launching.insert(key, Instant::now());
                out.push(Action::Launch(app.id.clone()));
            } else if res.clicked && !moved {
                let fg = cx.sys.tasks.foreground;
                let next = match windows.iter().position(|w| *w == fg) {
                    Some(_) if windows.len() == 1 => Action::Minimise(fg),
                    Some(i) => Action::Activate(windows[(i + 1) % windows.len()]),
                    None => Action::Activate(*windows.last().unwrap()),
                };
                out.push(next);
            }
            if res.right_clicked {
                out.push(Action::Menu(r, true, app_menu(cx, app, windows, *pinned)));
            }
        }
        _ => {}
    }
}

/// Dragging a pinned icon over its neighbours swaps them.
fn drag_update(ui: &mut Ui, cx: &Context, st: &mut State, list: &[Item], m: &Metrics, x0: f32, out: &mut Vec<Action>) {
    let Some(d) = st.drag.as_mut() else { return };
    let x = ui.pointer().0;
    if !d.active && (x - d.start).abs() > 8.0 {
        d.active = true;
    }
    if d.active {
        let pins = cx.cfg.dock.pinned.as_deref().unwrap_or_default();
        let from = pins.iter().position(|p| hash_of(&p.to_lowercase()) == d.key);
        let first = list.iter().position(|i| matches!(i, Item::App { pinned: true, .. })).unwrap_or(1);
        let slot = ((x - x0) / m.pitch - first as f32).floor().clamp(0.0, pins.len().saturating_sub(1) as f32) as usize;
        if let Some(from) = from
            && from != slot
        {
            out.push(edit(move |c| {
                if let Some(p) = c.dock.pinned.as_mut().filter(|p| from < p.len() && slot < p.len()) {
                    let v = p.remove(from);
                    p.insert(slot, v);
                }
            }));
        }
        ui.keep_moving();
    }
    if ui.st.input.released.is_some() || (ui.st.input.pressed.is_none() && !held()) {
        st.drag = None;
    }
}

fn held() -> bool {
    crate::platform::window::key_down(windows::Win32::UI::Input::KeyboardAndMouse::VK_LBUTTON)
}

fn indicator(ui: &mut Ui, key: u64, x: f32, y: f32, windows: &[isize], cx: &Context) {
    let on = ui.smooth(key, !windows.is_empty());
    let front = ui.smooth(sub(key, 1), windows.contains(&cx.sys.tasks.foreground));
    if on > 0.01 {
        let w = lerp(3.6, 12.0, front) * (0.4 + 0.6 * on);
        let c = if ui.th.light { rgba(0x0B0D12, 0.75 * on) } else { rgba(0xFFFFFF, lerp(0.62, 0.95, front) * on) };
        ui.dl.rect(Rect::centred(x, y, w, 3.6), 1.8, c);
    }
}

/// The launcher button: a search pill above a grid of tiles.
fn apps_icon(ui: &mut Ui, r: Rect, dim: f32) {
    ui.plate(r, dim);
    let u = r.w / 16.0;
    let soft = if ui.th.light { rgba(0x000000, 0.16) } else { rgba(0xFFFFFF, 0.24) };
    ui.dl.rect(Rect::new(r.x + 3.0 * u, r.y + 3.0 * u, 10.0 * u, 2.4 * u), 1.2 * u, soft);
    let colours = [0xE8EAF0, 0x4FA3C4, 0x0A7CFF, 0x8E8E99, 0xFFB340, 0x30D158];
    for (i, c) in colours.iter().enumerate() {
        let (col, row) = ((i % 3) as f32, (i / 3) as f32);
        let t = Rect::new(r.x + (3.0 + col * 3.65) * u, r.y + (6.7 + row * 3.4) * u, 2.7 * u, 2.7 * u);
        let c = rgb(if ui.th.light && i == 0 { 0x5A5F6B } else { *c });
        ui.dl.rect(t, 0.75 * u, [c[0] * dim, c[1] * dim, c[2] * dim, 1.0]);
    }
}

fn label(ui: &mut Ui, hovered: Option<(f32, f32, String, u64)>, width: f32) {
    let Some((x, y, name, key)) = hovered else { return };
    let a = ui.anim_from(sub(key, 9), 0.0, 1.0, SMOOTH);
    let style = Style::text(12.0, 600);
    let w = ui.width(&name, style).min(260.0) + 24.0;
    let r = Rect::centred(x.clamp(w * 0.5 + 12.0, width - w * 0.5 - 12.0), y - 24.0 + 5.0 * (1.0 - a), w, 28.0);
    ui.slab(r, 14.0, Glass::Thin, [0.0; 4], a);
    let c = fade(ui.th.text, a);
    ui.label_centre(&name, r.cx(), r.cy(), 260.0, style, c);
}

/// Shown only when the menu bar is switched off, so that clock and sound stay reachable.
fn status(ui: &mut Ui, cx: &Context, r: Rect, out: &mut Vec<Action>) {
    // The slab of the dock is too clear for small text, so this part has a body of its own.
    ui.dl.glass(r, 14.0, Glass::Thin, [0.0; 4], 0.92);
    let sound = Rect::new(r.x, r.y, 40.0, r.h);
    let res = ui.respond(id("dock-sound"), sound, false);
    ui.dl.rect(sound, 12.0, fade(ui.th.press, res.glow));
    let text = ui.th.text;
    ui.symbol(volume_symbol(&cx.sys.audio), sound.cx(), sound.cy(), 16.0, text);
    if res.clicked {
        out.push(Action::Device(sound));
    }
    if res.hovered && ui.st.input.wheel != 0.0 {
        out.push(Action::Volume(Flow::Output, (cx.sys.audio.volume + ui.st.input.wheel * 0.02).clamp(0.0, 1.0)));
    }
    let clock = Rect::new(sound.right() + 2.0, r.y, r.w - 42.0, r.h);
    let res = ui.respond(id("dock-clock"), clock, false);
    ui.dl.rect(clock, 12.0, fade(ui.th.press, res.glow));
    let second = ui.th.text2;
    ui.label_centre(&cx.sys.time, clock.cx(), clock.cy() - 8.5, clock.w, Style::text(15.0, 600), text);
    ui.label_centre(&cx.sys.date, clock.cx(), clock.cy() + 9.0, clock.w, Style::text(11.5, 400), second);
    if res.clicked {
        out.push(Action::Toggle(super::Kind::Centre));
    }
    if res.right_clicked {
        out.push(Action::Toggle(super::Kind::ControlCentre));
    }
}

fn app_menu(cx: &Context, app: &AppId, windows: &[isize], pinned: bool) -> Vec<MenuItem> {
    let mut m = Vec::new();
    for w in windows.iter().rev().take(8) {
        if let Some(t) = cx.sys.tasks.windows.iter().find(|t| t.hwnd == *w) {
            m.push(MenuItem::new(t.title.clone(), Action::Activate(*w)).checked(*w == cx.sys.tasks.foreground));
        }
    }
    if !m.is_empty() {
        m.push(MenuItem::separator());
    }
    m.push(MenuItem::new(if windows.is_empty() { "Open" } else { "New window" }, Action::Launch(app.id.clone())));
    let target = cx
        .sys
        .index
        .by_id(&app.id)
        .and_then(|a| a.target.clone())
        .or_else(|| app.id.contains(":\\").then(|| app.id.clone()));
    if let Some(t) = target.filter(|t| t.contains(":\\")) {
        m.push(MenuItem::new(
            "Show in File Explorer",
            Action::OpenWith(windows_dir().join("explorer.exe").to_string_lossy().into(), format!("/select,\"{t}\"")),
        ));
    }
    let key = app.id.clone();
    m.push(if pinned {
        MenuItem::new(
            "Remove from dock",
            edit(move |c| {
                if let Some(p) = c.dock.pinned.as_mut() {
                    p.retain(|x| !x.eq_ignore_ascii_case(&key));
                }
            }),
        )
    } else {
        MenuItem::new("Keep in dock", edit(move |c| c.dock.pinned.get_or_insert_default().push(key.clone())))
    });
    if !windows.is_empty() {
        m.push(MenuItem::separator());
        if windows.len() == 1 {
            m.push(MenuItem::new("Close window", Action::Close(windows[0])));
        } else {
            for w in windows.iter().take(8) {
                if let Some(t) = cx.sys.tasks.windows.iter().find(|t| t.hwnd == *w) {
                    m.push(MenuItem::new(format!("Close “{}”", shorten(&t.title)), Action::Close(*w)));
                }
            }
        }
    }
    m
}

fn shorten(s: &str) -> String {
    if s.chars().count() <= 26 { s.to_owned() } else { s.chars().take(25).chain(['…']).collect() }
}

fn dock_menu(cx: &Context) -> Vec<MenuItem> {
    let v = cx.cfg.dock.visibility;
    vec![
        MenuItem::new("Step aside for windows", edit(|c| c.dock.visibility = Visibility::Smart))
            .checked(v == Visibility::Smart),
        MenuItem::new("Always visible", edit(|c| c.dock.visibility = Visibility::Always))
            .checked(v == Visibility::Always),
        MenuItem::new("Only at the screen edge", edit(|c| c.dock.visibility = Visibility::Edge))
            .checked(v == Visibility::Edge),
        MenuItem::separator(),
        MenuItem::new(
            "Magnification",
            edit(|c| c.dock.magnification = if c.dock.magnification > 0.0 { 0.0 } else { 0.45 }),
        )
        .checked(cx.cfg.dock.magnification > 0.0),
        MenuItem::separator(),
        MenuItem::new("Dock settings…", Action::Settings(super::settings::PAGE_DOCK)).icon(glyph::SETTINGS),
        MenuItem::new("Task Manager", Action::Open(super::menu_bar::task_manager())),
        MenuItem::separator(),
        MenuItem::new("Quit Meniscus", Action::Quit),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bulge_is_monotonic_and_leaves_the_pointer_in_place() {
        assert_eq!(bulge(0.0), 0.0);
        let mut last = -1.0;
        for i in -120..=120 {
            let v = bulge(i as f32 / 100.0);
            assert!(v >= last);
            last = v;
        }
        assert_eq!(bulge(5.0), 0.5);
        assert!((swell(0.0) - 1.0).abs() < 1e-6 && swell(1.0) == 0.0);
    }
}
