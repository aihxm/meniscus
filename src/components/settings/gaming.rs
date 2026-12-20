//! The page about games.

use super::*;
use crate::config::gaming::{Game, Restore, Rules};

/// The rules of entry `at` of the list: 0 stands for everything that is not in it.
fn rules(c: &mut Config, at: usize) -> Option<&mut Rules> {
    if at == 0 { Some(&mut c.gaming.rules) } else { c.gaming.games.get_mut(at - 1).map(|g| &mut g.rules) }
}

/// Programs with a window that could be added, with a way to choose any other.
fn choices(cx: &Context) -> Vec<MenuItem> {
    let mut seen = Vec::new();
    let mut items = Vec::new();
    for w in &cx.sys.tasks.windows {
        if w.exe.is_empty() || seen.contains(&&w.exe) || cx.cfg.gaming.find(&w.exe).is_some() {
            continue;
        }
        seen.push(&w.exe);
        let (name, exe) = (cx.sys.app_of(w).name, w.exe.clone());
        let label = name.clone();
        items.push(MenuItem::new(label, edit(move |c| c.gaming.games.push(Game::new(&name, &exe)))));
    }
    if !items.is_empty() {
        items.push(MenuItem::separator());
    }
    items.push(MenuItem::new("Choose a program…", Action::PickGame).icon(glyph::FOLDER));
    items
}

fn list(ui: &mut Ui, cx: &Context, st: &mut State, f: &mut Form, out: &mut Vec<Action>) {
    let games = &cx.cfg.gaming.games;
    let (text, accent) = (ui.th.text, ui.th.accent);
    f.group(ui, games.len() + 2);
    for at in 0..=games.len() {
        let game = at.checked_sub(1).map(|i| &games[i]);
        let key = sub(id("game"), at as u64);
        let r = Rect::new(f.x, f.y, f.w, f.row);
        // The row below the controls, so that a click on one of them does not choose the row.
        let chosen = st.game == at;
        let res = ui.row(key, Rect { w: r.w - 112.0, ..r }.inset(4.0), 12.0, chosen);
        let mark = ui.smooth(sub(key, 2), chosen);
        match game {
            None => f.row(ui, "Other games", "Every program that fills a display"),
            Some(g) => f.row(ui, &g.name, g.program.rsplit('\\').next().unwrap_or(&g.program)),
        };
        ui.dl.rect(Rect::new(r.x + 6.0, r.cy() - 9.0, 2.6, 18.0), 1.3, fade(accent, mark));
        if res.clicked {
            st.game = at;
        }
        let Some(g) = game else { continue };
        if ui.switch(sub(key, 3), r.right() - 16.0, r.cy(), g.enabled) {
            out.push(edit(move |c| {
                if let Some(g) = c.gaming.games.get_mut(at - 1) {
                    g.enabled = !g.enabled;
                }
            }));
        }
        let bin = Rect::centred(r.right() - 88.0, r.cy(), 28.0, 28.0);
        let gone = ui.interact(sub(key, 4), bin);
        ui.dl.rect(bin, 14.0, fade(ui.th.hover, gone.glow));
        ui.symbol(glyph::DELETE, bin.cx(), bin.cy(), 12.0, mix(ui.th.text2, text, gone.glow));
        ui.focus_ring(bin, 14.0, gone.focused);
        if gone.clicked {
            st.game = 0;
            out.push(edit(move |c| {
                if at <= c.gaming.games.len() {
                    c.gaming.games.remove(at - 1);
                }
            }));
        }
    }
    let (y, w) = (f.y, f.w);
    if f.button(ui, "Add a game", "Counts as a game in a window too", "Add…") {
        let near = Rect::new(f.x + w - 110.0, y, 94.0, f.row);
        out.push(Action::Menu(near, false, choices(cx)));
    }
}

pub fn draw(ui: &mut Ui, cx: &Context, st: &mut State, f: &mut Form, out: &mut Vec<Action>) {
    let g = &cx.cfg.gaming;
    st.game = st.game.min(g.games.len());
    f.group(ui, 2);
    let note = match &cx.sys.game {
        Some(name) => format!("{name} is running"),
        None => format!("By hand, or with {}", cx.cfg.shortcuts.gaming),
    };
    if f.switch(ui, "Gaming Mode", &note, cx.cfg.attention.focus == Focus::Gaming) {
        out.push(Action::Gaming);
    }
    if f.switch(ui, "Recognise games", "In full screen, with or without a frame, and those in the list", g.automatic) {
        out.push(edit(|c| c.gaming.automatic = !c.gaming.automatic));
    }
    list(ui, cx, st, f, out);

    let at = st.game;
    let game = at.checked_sub(1).map(|i| &g.games[i]);
    let now = game.map_or(g.rules, |g| g.rules);
    let second = ui.th.text2;
    let title = format!("While {} runs", game.map_or("another game", |g| &g.name));
    ui.label_mid(&title, f.x + 4.0, f.y + 22.0, f.w - 8.0, NAME, second);
    f.y += 24.0;
    f.group(ui, if game.is_some() { 4 } else { 3 });
    let note = if game.is_some() {
        "On every display. Shortcuts are left to the game"
    } else {
        "On every display, not only on that of the game"
    };
    let mut change = |ui: &mut Ui, f: &mut Form, name, note, on, flip: fn(&mut Rules)| {
        if f.switch(ui, name, note, on) {
            out.push(edit(move |c| {
                if let Some(r) = rules(c, at) {
                    flip(r);
                }
            }));
        }
    };
    change(ui, f, "Hide everything", note, now.hide_everywhere, |r| r.hide_everywhere = !r.hide_everywhere);
    let note = "No capture of the desktop, no effects, no movement";
    change(ui, f, "Rest glass and wallpaper", note, now.rest_glass, |r| r.rest_glass = !r.rest_glass);
    let note = "Messages wait in the Notification Centre";
    change(ui, f, "No banners", note, now.silent, |r| r.silent = !r.silent);
    if let Some(g) = game {
        const WHEN: [Restore; 2] = [Restore::Left, Restore::Closed];
        let now = (g.restore == Restore::Closed) as usize;
        let options = ["When I leave it", "When it closes"];
        if let Some(i) =
            f.segments(ui, "Glass and banners return", "The dock always comes at once", &options, now, 216.0)
        {
            out.push(edit(move |c| {
                if let Some(g) = c.gaming.games.get_mut(at - 1) {
                    g.restore = WHEN[i];
                }
            }));
        }
    }
}
