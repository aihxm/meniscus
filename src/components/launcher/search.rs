//! Finds what a query may mean and puts it in order.

use super::*;
use crate::platform::apps::InstalledApp;
use crate::platform::files::File;
use crate::utils::{calc, fold};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    All,
    Apps,
    Files,
    Settings,
    Actions,
    Web,
    /// Results of the calculator. Not a filter of its own.
    Sum,
}

impl Filter {
    pub(super) const CHIPS: [(Filter, &'static str); 5] = [
        (Filter::Apps, "Applications"),
        (Filter::Files, "Files"),
        (Filter::Settings, "Settings"),
        (Filter::Actions, "Actions"),
        (Filter::Web, "Web"),
    ];
}

#[derive(Clone, Debug)]
pub(super) enum Picture {
    App(String),
    /// Path, and whether it is a folder.
    File(String, bool),
    Symbol(&'static str),
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub(super) title: String,
    pub(super) detail: String,
    pub(super) picture: Picture,
    pub(super) action: Action,
    pub(super) filter: Filter,
    pub(super) score: i32,
}

/// Settings pages people look for, with extra words they might type.
const PAGES: &[(&str, &str, &str)] = &[
    ("Bluetooth and devices", "headphones pair mouse", "ms-settings:bluetooth"),
    ("Wi-Fi", "wireless network internet", "ms-settings:network-wifi"),
    ("Network and internet", "ethernet vpn proxy", "ms-settings:network"),
    ("Display", "screen resolution scale hdr monitor", "ms-settings:display"),
    ("Night light", "blue light warm", "ms-settings:nightlight"),
    ("Sound", "audio output input microphone speaker", "ms-settings:sound"),
    ("Notifications", "do not disturb alerts", "ms-settings:notifications"),
    ("Focus", "concentrate quiet", "ms-settings:focus"),
    ("Power and battery", "sleep energy", "ms-settings:powersleep"),
    ("Storage", "disk space clean", "ms-settings:storagesense"),
    ("Installed apps", "uninstall remove programs", "ms-settings:appsfeatures"),
    ("Default apps", "browser open with", "ms-settings:defaultapps"),
    ("Startup apps", "autostart boot", "ms-settings:startupapps"),
    ("Windows Update", "updates patch", "ms-settings:windowsupdate"),
    ("Date and time", "clock timezone", "ms-settings:dateandtime"),
    ("Language and region", "keyboard locale", "ms-settings:regionlanguage"),
    ("Accounts", "sign-in password pin", "ms-settings:yourinfo"),
    ("Privacy and security", "permissions camera location", "ms-settings:privacy"),
    ("Accessibility", "ease of access contrast magnifier", "ms-settings:easeofaccess"),
    ("Mouse", "pointer scroll", "ms-settings:mousetouchpad"),
    ("Printers and scanners", "print", "ms-settings:printers"),
    ("About this PC", "system version name specs", "ms-settings:about"),
];

/// Match quality of `name` for an already folded query. 0 means no match.
fn score(query: &str, name: &str) -> i32 {
    if query.is_empty() {
        return 0;
    }
    let name = fold(name);
    if name == query {
        return 1000;
    }
    if name.starts_with(query) {
        return 900 - name.len().min(99) as i32;
    }
    let words: Vec<&str> = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    if words.iter().any(|w| w.starts_with(query)) {
        return 700 - name.len().min(99) as i32;
    }
    // "vsc" finds "Visual Studio Code".
    let initials: String = words.iter().filter_map(|w| w.chars().next()).collect();
    if query.chars().count() >= 2 && initials.starts_with(query) {
        return 640 - name.len().min(99) as i32;
    }
    if name.contains(query) {
        return 500 - name.len().min(99) as i32;
    }
    // All query words somewhere in the name, in any order.
    if query.contains(' ') && query.split_whitespace().all(|q| words.iter().any(|w| w.starts_with(q))) {
        return 450;
    }
    // Letters in order, only for longer queries and with few gaps.
    if query.chars().count() >= 3 {
        let mut gaps = 0;
        let mut chars = name.chars();
        let mut first = true;
        for q in query.chars() {
            loop {
                match chars.next() {
                    Some(c) if c == q => break,
                    Some(_) if first => {}
                    Some(_) => gaps += 1,
                    None => return 0,
                }
            }
            first = false;
        }
        if gaps <= query.chars().count() {
            return 200 - gaps as i32 * 10;
        }
    }
    0
}

fn actions(cx: &Context) -> Vec<(&'static str, &'static str, &'static str, Action)> {
    let dark = cx.cfg.appearance != Appearance::Light;
    let quiet = cx.cfg.attention.focus == Focus::DoNotDisturb;
    vec![
        ("Meniscus settings", "preferences dock wallpaper glass options", glyph::SETTINGS, Action::Settings(0)),
        ("Obsidian theme", "dark black silver appearance", glyph::PALETTE, edit(|c| c.apply_theme(ThemeId::Obsidian))),
        ("Tide theme", "blue teal appearance", glyph::PALETTE, edit(|c| c.apply_theme(ThemeId::Tide))),
        (
            if dark { "Light appearance" } else { "Dark appearance" },
            "mode glass bright night",
            glyph::APPEARANCE,
            edit(move |c| c.appearance = if dark { Appearance::Light } else { Appearance::Dark }),
        ),
        (
            if cx.cfg.wallpaper.animated { "Stop wallpaper animation" } else { "Animate wallpaper" },
            "motion live background",
            glyph::WAVES,
            edit(|c| c.wallpaper.animated = !c.wallpaper.animated),
        ),
        ("Control Centre", "quick settings volume brightness", glyph::GAUGE, Action::Toggle(Kind::ControlCentre)),
        ("Notification Centre", "messages widgets calendar", glyph::BELL, Action::Toggle(Kind::Centre)),
        ("Window groups", "stage manager windows arrange", glyph::GROUPS, Action::Toggle(Kind::Groups)),
        (
            if quiet { "Turn off Do Not Disturb" } else { "Turn on Do Not Disturb" },
            "focus silent quiet mute notifications",
            glyph::MOON,
            edit(move |c| c.attention.focus = if quiet { Focus::Off } else { Focus::DoNotDisturb }),
        ),
        ("Work focus", "mode concentrate", glyph::WORK, edit(|c| c.attention.focus = Focus::Work)),
        ("Gaming Mode", "game play performance fps quiet focus", glyph::GAME, Action::Gaming),
        (
            "Task Manager",
            "processes kill end task performance",
            glyph::GAUGE,
            Action::Open(crate::components::menu_bar::task_manager()),
        ),
        ("Restart or shut down", "power off reboot sign out log off", glyph::POWER, Action::PowerMenu),
        ("Take a screenshot", "snip capture", glyph::SCREENSHOT, Action::Open("ms-screenclip:".into())),
        ("Lock screen", "sign out", glyph::LOCK, Action::Lock),
        ("Sleep", "standby suspend", glyph::SLEEP, Action::Sleep),
        ("Empty Recycle Bin", "trash delete", glyph::FOLDER, Action::EmptyBin),
        ("Show tray icons", "hidden overflow notification area background programs", glyph::MORE, Action::OpenTray),
        ("Wi-Fi networks", "wireless internet connect password", glyph::WIFI[3], Action::Page(Page::Wifi)),
        ("Bluetooth devices", "headphones battery paired", glyph::BLUETOOTH, Action::Page(Page::Bluetooth)),
        ("Sound devices", "output input microphone speakers volume", glyph::SPEAKER, Action::Page(Page::Sound)),
        ("Show Windows taskbar", "start native", glyph::REVEAL, Action::RevealTaskbar),
        (
            "Help and support",
            "discord community question problem bug",
            glyph::HELP,
            Action::Open(crate::SUPPORT_DISCORD_URL.into()),
        ),
        ("Quit Meniscus", "exit restore desktop", glyph::EXIT, Action::Quit),
    ]
}

/// Percent-encodes a query for a web or search address.
fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Second line of an application. Two of the same name are told apart by their folder.
fn describe(cx: &Context, a: &InstalledApp) -> String {
    let twin = cx.sys.index.list.iter().any(|b| b.id != a.id && b.name == a.name);
    let place = a.target.as_deref().or(a.id.contains('\\').then_some(a.id.as_str()));
    let folder = place.and_then(|p| p.rsplit('\\').nth(1));
    match folder {
        Some(f) if twin => format!("Application in {f}"),
        _ => "Application".into(),
    }
}

pub(super) fn search(cx: &Context, st: &State) -> Vec<Hit> {
    let q = fold(st.query.trim());
    let mut hits = Vec::new();
    if q.is_empty() {
        return hits;
    }
    let want = |f: Filter| st.filter == Filter::All || st.filter == f;
    if st.filter == Filter::All {
        hits.extend(sum(&st.query));
    }
    if want(Filter::Apps) {
        for a in &cx.sys.index.list {
            let s = score(&q, &a.name);
            if s > 0 {
                let used = cx.cfg.launcher.usage.get(&a.id).copied().unwrap_or(0).min(40) as i32;
                hits.push(Hit {
                    title: a.name.clone(),
                    detail: describe(cx, a),
                    picture: Picture::App(a.id.clone()),
                    action: Action::Launch(a.id.clone()),
                    filter: Filter::Apps,
                    score: s + used * 4 + 40,
                });
            }
        }
    }
    if want(Filter::Settings) {
        for (title, words, uri) in PAGES {
            let s = score(&q, title).max(words.split(' ').map(|w| score(&q, w) / 2).max().unwrap_or(0));
            if s > 0 {
                hits.push(Hit {
                    title: (*title).into(),
                    detail: "Windows settings".into(),
                    picture: Picture::Symbol(glyph::SETTINGS),
                    action: Action::Open((*uri).into()),
                    filter: Filter::Settings,
                    score: s,
                });
            }
        }
    }
    if want(Filter::Actions) {
        for (title, words, symbol, action) in actions(cx) {
            let s = score(&q, title).max(words.split(' ').map(|w| score(&q, w) / 2).max().unwrap_or(0));
            if s > 0 {
                hits.push(Hit {
                    title: title.into(),
                    detail: "Action".into(),
                    picture: Picture::Symbol(symbol),
                    action,
                    filter: Filter::Actions,
                    score: s + 20,
                });
            }
        }
    }
    if want(Filter::Files) && cx.sys.files.0 == st.query.trim() && !hits.iter().any(|h| h.filter == Filter::Sum) {
        for (i, f) in cx.sys.files.1.iter().enumerate() {
            // The index has already chosen the newest ones. An exact name still beats a vague program.
            let s = score(&q, &f.name).max(120) / 2 - i as i32;
            hits.push(file_hit(f, s));
        }
    }
    hits.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.len().cmp(&b.title.len())));
    hits.truncate(24);
    if want(Filter::Web) {
        let text = st.query.trim();
        hits.push(Hit {
            title: format!("Search the web for “{text}”"),
            detail: "Opens your default browser".into(),
            picture: Picture::Symbol(glyph::GLOBE),
            action: Action::Open(cx.cfg.launcher.web_search.replace("{}", &encode(text))),
            filter: Filter::Web,
            score: 0,
        });
    }
    if want(Filter::Files) {
        let text = st.query.trim();
        hits.push(Hit {
            title: format!("Search in files for “{text}”"),
            detail: "Opens the search of File Explorer".into(),
            picture: Picture::Symbol(glyph::FOLDER),
            action: Action::Open(format!("search-ms:query={}&", encode(text))),
            filter: Filter::Files,
            score: 0,
        });
    }
    hits
}

fn file_hit(f: &File, score: i32) -> Hit {
    // "C:\Users\me\Documents\Letters" reads better as "Documents › Letters".
    let home = std::env::var("USERPROFILE").unwrap_or_default();
    let place =
        f.place.strip_prefix(&home).map(|p| p.trim_start_matches('\\')).filter(|p| !p.is_empty()).unwrap_or(&f.place);
    Hit {
        title: f.name.clone(),
        detail: place.replace('\\', " › "),
        picture: Picture::File(f.path.clone(), f.folder),
        action: Action::Open(f.path.clone()),
        filter: Filter::Files,
        score,
    }
}

/// The answer, when the query is a sum or a conversion.
fn sum(query: &str) -> Option<Hit> {
    let (value, unit) = match calc::evaluate(query) {
        Some(v) => (v, String::new()),
        None => calc::convert(query)?,
    };
    let shown = calc::show(value);
    let plain = shown.replace('\u{202F}', "");
    Some(Hit {
        title: if unit.is_empty() { format!("= {shown}") } else { format!("= {shown} {unit}") },
        detail: "Enter copies the result".into(),
        picture: Picture::Symbol(glyph::CALCULATOR),
        action: Action::Copy(plain),
        filter: Filter::Sum,
        score: 5000,
    })
}

/// Most used applications first, filled up with dock pins.
pub(super) fn suggestions(cx: &Context) -> Vec<String> {
    let mut used: Vec<(&String, &u32)> = cx.cfg.launcher.usage.iter().collect();
    used.sort_by(|a, b| b.1.cmp(a.1));
    let mut out: Vec<String> = Vec::new();
    for i in used.into_iter().map(|u| u.0).chain(cx.cfg.dock.pinned.iter().flatten()) {
        if out.len() < SUGGESTED && cx.sys.name_of(i).is_some() && !out.iter().any(|o| o.eq_ignore_ascii_case(i)) {
            out.push(i.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn better_matches_rank_higher() {
        let order = ["code", "code editor", "visual studio code", "barcode", "cxoxdxe"];
        let s: Vec<i32> = order.iter().map(|n| score("code", n)).collect();
        assert!(s.windows(2).all(|w| w[0] > w[1]), "{s:?}");
        assert_eq!(score("code", "Paint"), 0);
    }

    #[test]
    fn initials_accents_and_word_order() {
        assert!(score("vsc", "Visual Studio Code") > 600);
        assert!(score(&fold("régla"), "Reglages") > 800);
        assert!(score("studio visual", "Visual Studio") > 0);
        assert_eq!(score("", "anything"), 0);
    }

    #[test]
    fn web_queries_are_encoded() {
        assert_eq!(encode("a b&c=ü"), "a%20b%26c%3D%C3%BC");
    }
}
