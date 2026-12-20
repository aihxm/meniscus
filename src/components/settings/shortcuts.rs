//! The page about shortcuts.

use super::*;

/// Shortcut text for a key press, or `None` for keys that cannot be used.
fn describe(k: u16) -> Option<String> {
    let key = match VIRTUAL_KEY(k) {
        VK_SPACE => "Space".to_owned(),
        VK_TAB => "Tab".to_owned(),
        VK_RETURN => "Enter".to_owned(),
        v if (VK_F1.0..=VK_F24.0).contains(&v.0) => format!("F{}", v.0 - VK_F1.0 + 1),
        v if (b'A' as u16..=b'Z' as u16).contains(&v.0) || (b'0' as u16..=b'9' as u16).contains(&v.0) => {
            (v.0 as u8 as char).to_string()
        }
        _ => return None,
    };
    let mut s = String::new();
    for (vk, name) in [(VK_CONTROL, "Ctrl+"), (VK_MENU, "Alt+"), (VK_SHIFT, "Shift+"), (VK_LWIN, "Win+")] {
        if key_down(vk) {
            s.push_str(name);
        }
    }
    s.push_str(&key);
    crate::platform::window::parse_shortcut(&s).map(|_| s)
}

fn shortcut(c: &mut Config, i: usize) -> &mut String {
    match i {
        0 => &mut c.shortcuts.launcher,
        1 => &mut c.shortcuts.control_centre,
        2 => &mut c.shortcuts.settings,
        3 => &mut c.shortcuts.pull_down,
        4 => &mut c.shortcuts.notifications,
        5 => &mut c.shortcuts.groups,
        6 => &mut c.shortcuts.workspace,
        7 => &mut c.shortcuts.dock,
        8 => &mut c.shortcuts.gaming,
        _ => &mut c.shortcuts.quit,
    }
}

pub(super) fn shortcuts(ui: &mut Ui, cx: &Context, st: &mut State, f: &mut Form, out: &mut Vec<Action>) {
    if let Some(i) = st.recording {
        for k in std::mem::take(&mut ui.st.input.keys) {
            if k == VK_ESCAPE.0 {
                st.recording = None;
            } else if let Some(s) = describe(k) {
                st.recording = None;
                out.push(edit(move |c| *shortcut(c, i) = s.clone()));
            }
        }
    }
    let s = &cx.cfg.shortcuts;
    f.row = 48.0;
    f.group(ui, 10);
    let rows = [
        ("Launcher", "Search apps, files, settings and actions", &s.launcher),
        ("Control Centre", "", &s.control_centre),
        ("Settings", "", &s.settings),
        ("System bar", "Opens the pull-down bar with its panel", &s.pull_down),
        ("Notification Centre", "", &s.notifications),
        ("Window groups", "", &s.groups),
        ("Next workspace", "Goes through the arrangements you have kept", &s.workspace),
        ("Dock", "Calls it anywhere, also over full-screen programs", &s.dock),
        ("Gaming Mode", "On or off, also from within a game", &s.gaming),
        ("Quit and restore Windows", "Works even when nothing else responds to clicks", &s.quit),
    ];
    for (i, (name, note, keys)) in rows.into_iter().enumerate() {
        let taken = cx.sys.shortcut_errors.contains(keys);
        let r = f.row(ui, name, if taken { "Another app already uses this shortcut" } else { note });
        let on = st.recording == Some(i);
        let label = if on { "Press the new keys" } else { keys.as_str() };
        let w = ui.width(label, Style::text(12.0, 600)) + 28.0;
        let b = Rect::new(r.right() - 16.0 - w, r.cy() - 14.0, w, 28.0);
        let key = sub(id("shortcut"), i as u64);
        let res = ui.interact(key, b);
        let t = ui.smooth(sub(key, 1), on);
        let base = mix(ui.th.track, ui.th.press, res.glow);
        ui.dl.rect(b, 10.0, mix(base, ui.th.accent, t));
        ui.dl.border(b, 10.0, 0.8, rgba(0xFFFFFF, 0.22), rgba(0xFFFFFF, 0.03));
        let c = if taken && !on { ui.th.warning } else { mix(ui.th.text, ui.th.on_accent, t) };
        ui.label_centre(label, b.cx(), b.cy(), w, Style::text(12.0, 600), c);
        ui.focus_ring(b, 10.0, res.focused && !on);
        if res.clicked {
            st.recording = if on { None } else { Some(i) };
        }
    }
    let second = ui.th.text2;
    ui.paragraph(
        "Click a shortcut, then press the new combination: Ctrl, Alt, Shift or Win with a letter, a digit, Space, Tab or Enter, or a function key alone. Esc cancels.",
        f.x + 4.0,
        f.y + 11.0,
        f.w - 8.0,
        2,
        NOTE,
        second,
    );
    f.y += 44.0;
}
