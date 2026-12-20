//! The pages about appearance, wallpaper, dock and desktop.

use super::form::{card, percent, scene_picture};
use super::*;

pub(super) fn appearance(ui: &mut Ui, cx: &Context, f: &mut Form, out: &mut Vec<Action>) {
    f.boxed(ui, 172.0);
    f.first = false;
    let w = (f.w - 32.0 - 16.0) * 0.5;
    for (i, (theme, name, scene, tone)) in
        [(ThemeId::Obsidian, "Obsidian", Scene::Folds, Tone::Silver), (ThemeId::Tide, "Tide", Scene::Tide, Tone::Teal)]
            .into_iter()
            .enumerate()
    {
        let r = Rect::new(f.x + 16.0 + i as f32 * (w + 16.0), f.y + 16.0, w, 118.0);
        let clicked = card(ui, sub(id("theme"), i as u64), r, name, cx.cfg.theme == theme, |ui, r| {
            scene_picture(ui, r, scene, tone);
            let d = Rect::centred(r.cx(), r.bottom() - 18.0, 112.0, 20.0);
            ui.dl.glass(d, 7.0, Glass::Tile, [0.0; 4], 0.9);
            for k in 0..6 {
                let c = [0xF2F4F8, 0x4FA3C4, 0x0A7CFF, 0x8E8E99, 0xFFB340, 0x30D158][k];
                ui.dl.rect(Rect::centred(d.x + 16.0 + k as f32 * 16.0, d.cy(), 11.0, 11.0), 3.0, rgba(c, 0.95));
            }
        });
        if clicked {
            out.push(edit(move |c| c.apply_theme(theme)));
        }
    }
    f.y += 172.0;

    f.group(ui, 4);
    let now = match cx.cfg.appearance {
        Appearance::Dark => 0,
        Appearance::Light => 1,
        Appearance::Auto => 2,
    };
    if let Some(i) =
        f.segments(ui, "Glass", "Automatic follows the Windows app mode", &["Dark", "Light", "Automatic"], now, 236.0)
    {
        out.push(edit(move |c| c.appearance = [Appearance::Dark, Appearance::Light, Appearance::Auto][i]));
    }
    let v = cx.cfg.clarity;
    if let Some(v) = f.slider(ui, "Transparency", "From solid to clear", v, &percent(v)) {
        out.push(edit(move |c| c.clarity = v));
    }
    const FACES: [Typeface; 3] = [Typeface::Auto, Typeface::Inter, Typeface::Windows];
    let now = FACES.iter().position(|t| *t == cx.cfg.typeface).unwrap_or(0);
    let note = format!("{} is in use", cx.sys.typeface);
    if let Some(i) = f.segments(ui, "Typeface", &note, &["Automatic", "Inter", "Windows"], now, 236.0) {
        out.push(edit(move |c| c.typeface = FACES[i]));
    }
    if f.switch(ui, "Light Windows apps", "Changes the app mode of Windows itself", cx.sys.windows_light) {
        out.push(Action::WindowsLight(!cx.sys.windows_light));
    }
}

pub(super) fn wallpaper(ui: &mut Ui, cx: &Context, f: &mut Form, out: &mut Vec<Action>) {
    let wp = &cx.cfg.wallpaper;
    f.boxed(ui, 134.0);
    f.first = false;
    let scenes = [Scene::Folds, Scene::Tide, Scene::Current, Scene::Mine];
    let w = (f.w - 32.0 - 3.0 * 14.0) / 4.0;
    for (i, s) in scenes.into_iter().enumerate() {
        let r = Rect::new(f.x + 16.0 + i as f32 * (w + 14.0), f.y + 16.0, w, 80.0);
        if card(ui, sub(id("scene"), i as u64), r, s.name(), wp.scene == s, |ui, r| scene_picture(ui, r, s, wp.tone)) {
            out.push(edit(move |c| c.wallpaper.scene = s));
        }
    }
    f.y += 134.0;

    let own = wp.scene == Scene::Mine;
    f.group(ui, 3);
    let r = f.row(ui, "Colour", if own { "Applies to the generated scenes" } else { wp.tone.name() });
    for (i, t) in Tone::ALL.into_iter().enumerate() {
        let c = Rect::centred(r.right() - 30.0 - (3 - i) as f32 * 38.0, r.cy(), 26.0, 26.0);
        let key = sub(id("tone"), i as u64);
        let res = ui.interact(key, c.inset(-4.0));
        let on = ui.smooth(sub(key, 1), wp.tone == t);
        let p = palette(t);
        ui.dl.gradient(c, 13.0, p[3], p[2]);
        ui.dl.border(c, 13.0, 0.8, rgba(0xFFFFFF, 0.5), rgba(0xFFFFFF, 0.1));
        let a = ui.th.accent;
        let k = on.max(res.glow * 0.4);
        ui.dl.border(c.inset(-3.5), 16.5, 2.0, fade(a, k), fade(a, k));
        if res.clicked {
            out.push(edit(move |c| c.wallpaper.tone = t));
        }
    }
    let note = if own { "Your own picture stays still" } else { "Pauses when windows cover it" };
    if f.switch(ui, "Slow movement", note, wp.animated) {
        out.push(edit(|c| c.wallpaper.animated = !c.wallpaper.animated));
    }
    if let Some(v) = f.slider(ui, "Strength", "How far the shapes travel", wp.intensity, &percent(wp.intensity)) {
        out.push(edit(move |c| c.wallpaper.intensity = v));
    }
    let second = ui.th.text2;
    ui.paragraph(
        "Meniscus draws its wallpaper above the one set in Windows and never changes your settings. Quit the app and your own picture is back.",
        f.x + 4.0,
        f.y + 12.0,
        f.w - 8.0,
        2,
        NOTE,
        second,
    );
}

pub(super) fn dock(ui: &mut Ui, cx: &Context, f: &mut Form, out: &mut Vec<Action>) {
    let d = &cx.cfg.dock;
    f.group(ui, 2);
    if let Some(v) = f.slider(ui, "Icon size", "", (d.size - 32.0) / 48.0, &format!("{:.0}", d.size)) {
        out.push(edit(move |c| c.dock.size = (32.0 + v * 48.0).round()));
    }
    if let Some(v) = f.slider(ui, "Magnification", "", d.magnification, &percent(d.magnification)) {
        out.push(edit(move |c| c.dock.magnification = v));
    }
    f.group(ui, 4);
    const WHEN: [Visibility; 3] = [Visibility::Smart, Visibility::Always, Visibility::Edge];
    let now = WHEN.iter().position(|w| *w == d.visibility).unwrap_or(0);
    let note = [
        "Steps aside for windows, gone in full screen",
        "Maximised windows end above it",
        "Comes when the pointer rests at the edge",
    ][now];
    if let Some(i) = f.segments(ui, "Visibility", note, &["Smart", "Always", "At the edge"], now, 236.0) {
        out.push(edit(move |c| c.dock.visibility = WHEN[i]));
    }
    if f.switch(ui, "Icon plates", "Gives round and irregular icons the same shape", d.icon_plates) {
        out.push(edit(|c| c.dock.icon_plates = !c.dock.icon_plates));
    }
    if f.switch(ui, "Names above icons", "", d.labels) {
        out.push(edit(|c| c.dock.labels = !c.dock.labels));
    }
    if f.switch(ui, "Show on every display", "", d.all_displays) {
        out.push(edit(|c| c.dock.all_displays = !c.dock.all_displays));
    }
}

pub(super) fn desktop(ui: &mut Ui, cx: &Context, f: &mut Form, out: &mut Vec<Action>) {
    f.group(ui, 2);
    let note = if cx.cfg.menu_bar {
        "Rests while the menu bar is there"
    } else {
        "Rest the pointer at the upper edge of the screen"
    };
    if f.switch(ui, "Pull-down bar", note, cx.cfg.pull_down) {
        out.push(edit(|c| c.pull_down = !c.pull_down));
    }
    if f.switch(ui, "Menu bar", "A compact bar that is always there", cx.cfg.menu_bar) {
        out.push(edit(|c| c.menu_bar = !c.menu_bar));
    }
    f.group(ui, 2);
    if f.switch(ui, "Files in search", "Asks the index that Windows keeps", cx.cfg.launcher.files) {
        out.push(edit(|c| c.launcher.files = !c.launcher.files));
    }
    if f.switch(ui, "Recent documents", "On the first page of the launcher", cx.cfg.launcher.recent_documents) {
        out.push(edit(|c| c.launcher.recent_documents = !c.launcher.recent_documents));
    }
    f.group(ui, 2);
    if f.switch(ui, "One window group at a time", "Choosing a group minimises all other windows", cx.cfg.group_alone) {
        out.push(edit(|c| c.group_alone = !c.group_alone));
    }
    if f.button(ui, "Displays", "Arrangement, resolution and scale", "Open") {
        out.push(Action::Open("ms-settings:display".into()));
    }
}
