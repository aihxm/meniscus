//! The pages about notifications and widgets.

use super::*;

pub(super) fn messages(ui: &mut Ui, cx: &Context, f: &mut Form, out: &mut Vec<Action>) {
    let a = &cx.cfg.attention;
    const MODES: [Focus; 5] = [Focus::Off, Focus::DoNotDisturb, Focus::Work, Focus::Personal, Focus::Gaming];
    let now = MODES.iter().position(|m| *m == a.focus).unwrap_or(0);
    f.boxed(ui, 96.0);
    let (text, second) = (ui.th.text, ui.th.text2);
    ui.label_mid("Mode", f.x + 16.0, f.y + 24.0, 100.0, NAME, text);
    ui.label_right(a.focus.about(), f.x + f.w - 16.0, f.y + 24.0, 340.0, NOTE, second);
    let r = Rect::new(f.x + 16.0, f.y + 48.0, f.w - 32.0, 32.0);
    if let Some(i) = ui.segments(id("focus-modes"), r, &["Off", "Silent", "Work", "Personal", "Gaming"], now) {
        out.push(edit(move |c| c.attention.focus = MODES[i]));
    }
    f.y += 96.0;
    f.first = false;
    f.group(ui, 2);
    let note = match cx.sys.silenced {
        None => "This version of Windows cannot be asked",
        Some(true) => "Do Not Disturb of Windows is on",
        Some(false) => "Modes without banners switch on Do Not Disturb",
    };
    if f.switch(ui, "Silence Windows as well", note, a.silence_windows)
        && (cx.sys.silenced.is_some() || a.silence_windows)
    {
        out.push(edit(|c| c.attention.silence_windows = !c.attention.silence_windows));
    }
    let note = if cx.sys.session { "A session is running" } else { "Only the Clock app may start one" };
    if f.button(ui, "Focus sessions of Windows", note, "Open Clock") {
        out.push(Action::Open("ms-clock:focus".into()));
    }
    f.group(ui, 3);
    let note = match (a.notifications, cx.sys.notices_allowed) {
        (Consent::Yes, false) => "Windows does not allow it, see its privacy settings",
        (Consent::Yes, _) => "Read from the list of Windows, never saved",
        _ => "Title, text and time, from the list of Windows",
    };
    let on = a.notifications == Consent::Yes;
    if f.switch(ui, "Messages of other apps", note, on) {
        out.push(edit(move |c| c.attention.notifications = if on { Consent::No } else { Consent::Yes }));
    }
    if f.button(ui, "Banners of other apps", "Windows shows them and decides which", "Open") {
        out.push(Action::Open("ms-settings:notifications".into()));
    }
    if f.switch(ui, "Device cards", "When headphones or speakers connect", cx.cfg.device_panels) {
        out.push(edit(|c| c.device_panels = !c.device_panels));
    }
}

pub(super) fn widgets(ui: &mut Ui, cx: &Context, st: &mut State, f: &mut Form, out: &mut Vec<Action>) {
    let w = &cx.cfg.widgets;
    f.boxed(ui, 104.0);
    let text = ui.th.text;
    let step = (f.w - 32.0 + 8.0) / 3.0;
    for (i, kind) in Widget::ALL.into_iter().enumerate() {
        let on = w.order.contains(&kind);
        let r = Rect::new(f.x + 16.0 + (i % 3) as f32 * step, f.y + 14.0 + (i / 3) as f32 * 40.0, step - 8.0, 34.0);
        let key = sub(id("widget-choice"), i as u64);
        let res = ui.interact(key, r);
        let t = ui.smooth(sub(key, 1), on);
        let base = mix(ui.th.track, ui.th.press, res.glow);
        ui.dl.rect(r, 17.0, mix(base, ui.th.accent, t));
        ui.dl.border(r, 17.0, 0.8, rgba(0xFFFFFF, 0.22), rgba(0xFFFFFF, 0.03));
        let c = mix(text, ui.th.on_accent, t);
        ui.label_centre(kind.name(), r.cx(), r.cy(), r.w - 16.0, Style::text(12.0, 600), c);
        ui.focus_ring(r, 17.0, res.focused);
        if res.clicked {
            out.push(edit(move |c| match c.widgets.order.iter().position(|x| *x == kind) {
                Some(i) => {
                    c.widgets.order.remove(i);
                }
                None => c.widgets.order.push(kind),
            }));
        }
    }
    f.y += 104.0;
    f.first = false;

    f.group(ui, 2);
    if f.switch(ui, "Show on the desktop", "Behind all windows, at the right edge", w.on_desktop) {
        out.push(edit(|c| c.widgets.on_desktop = !c.widgets.on_desktop));
    }
    if f.button(ui, "Order", "Drag them in the Notification Centre, under Edit widgets", "Open") {
        out.push(Action::Toggle(crate::components::Kind::Centre));
    }

    f.group(ui, 2);
    if let Some(name) = &mut st.place {
        let typed = std::mem::take(&mut ui.st.input.text);
        name.extend(typed.chars().filter(|c| !c.is_control()));
        name.truncate(name.char_indices().nth(60).map_or(name.len(), |(i, _)| i));
        let mut done = false;
        for k in std::mem::take(&mut ui.st.input.keys) {
            match VIRTUAL_KEY(k) {
                VK_BACK => {
                    name.pop();
                }
                VK_RETURN => {
                    if !name.trim().is_empty() {
                        out.push(Action::Place(name.trim().to_owned()));
                    }
                    done = true;
                }
                VK_ESCAPE => done = true,
                _ => {}
            }
        }
        if done {
            st.place = None;
            ui.keep_moving();
        }
    }
    let r = f.row(
        ui,
        "Weather",
        if w.place.is_empty() {
            "From open-meteo.com, once you name a place"
        } else {
            "From open-meteo.com, with the rough position only"
        },
    );
    let field = Rect::new(r.right() - 16.0 - 210.0, r.cy() - 15.0, 210.0, 30.0);
    let res = ui.interact(id("weather-place"), field);
    let typing = ui.smooth(id("weather-typing"), st.place.is_some());
    let accent = ui.th.accent;
    ui.dl.rect(field, 15.0, mix(ui.th.track, ui.th.press, res.glow));
    ui.dl.border(
        field,
        15.0,
        1.0 + 0.6 * typing,
        mix(rgba(0xFFFFFF, 0.18), accent, typing),
        mix(rgba(0xFFFFFF, 0.04), accent, typing),
    );
    let faint = ui.th.text3;
    let (shown, c) = match &st.place {
        Some(p) if p.is_empty() => ("Town or city, then Enter", faint),
        Some(p) => (p.as_str(), text),
        None if w.place.is_empty() => ("Choose a place…", faint),
        None => (w.place.as_str(), text),
    };
    let wide = ui.label_mid(shown, field.x + 14.0, field.cy(), field.w - 44.0, Style::text(12.0, 500), c);
    if let Some(p) = &st.place {
        let x = if p.is_empty() { 0.0 } else { wide };
        ui.dl.rect(Rect::new(field.x + 15.0 + x, field.cy() - 8.0, 1.6, 16.0), 0.8, accent);
    } else if !w.place.is_empty() {
        let b = Rect::centred(field.right() - 16.0, field.cy(), 22.0, 22.0);
        let gone = ui.interact(id("weather-clear"), b);
        ui.symbol(glyph::CLOSE, b.cx(), b.cy(), 8.5, mix(ui.th.text2, text, gone.glow));
        if gone.clicked {
            out.push(edit(|c| c.widgets.place.clear()));
        }
    }
    ui.focus_ring(field, 15.0, res.focused && st.place.is_none());
    if res.clicked && st.place.is_none() {
        st.place = Some(String::new());
        ui.keep_moving();
    } else if st.place.is_some() && ui.st.input.pressed.is_some() && !res.hovered {
        st.place = None;
    }
    if let Some(i) = f.segments(ui, "Temperature", "", &["°C", "°F"], w.fahrenheit as usize, 120.0) {
        out.push(edit(move |c| c.widgets.fahrenheit = i == 1));
    }
}
