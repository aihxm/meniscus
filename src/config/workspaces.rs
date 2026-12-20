//! Named arrangements of windows, kept in a file of their own next to the settings.

use super::settings::data_dir;
use crate::utils::log;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stance {
    #[default]
    Normal,
    Maximised,
    Minimised,
}

/// One window of an arrangement.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    /// What starts the program: an entry of the applications folder or a path.
    pub launch: String,
    /// Application id windows of it carry.
    pub app: String,
    /// Title at the time, to tell several windows of one program apart.
    pub title: String,
    /// Left, top, right, bottom in pixels of the whole desktop.
    pub rect: [i32; 4],
    pub stance: Stance,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Workspace {
    pub name: String,
    #[serde(rename = "window")]
    pub windows: Vec<Place>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct File {
    workspace: Vec<Workspace>,
}

/// More would not fit on the panel.
pub const MOST: usize = 12;

fn path() -> PathBuf {
    data_dir().join("workspaces.toml")
}

pub fn load() -> Vec<Workspace> {
    let Ok(text) = std::fs::read_to_string(path()) else { return Vec::new() };
    match toml::from_str::<File>(&text) {
        Ok(mut f) => {
            f.workspace.truncate(MOST);
            f.workspace
        }
        Err(e) => {
            log::warn(format!(
                "workspaces.toml could not be read and is kept as workspaces.broken.toml: {}",
                e.message()
            ));
            let _ = std::fs::rename(path(), path().with_file_name("workspaces.broken.toml"));
            Vec::new()
        }
    }
}

pub fn save(list: &[Workspace]) -> Result<(), String> {
    let text = toml::to_string_pretty(&File { workspace: list.to_vec() }).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(data_dir()).map_err(|e| e.to_string())?;
    // Written next to the old one first, so that a power cut never leaves half a file.
    let new = path().with_extension("new");
    std::fs::write(&new, text).and_then(|_| std::fs::rename(&new, path())).map_err(|e| e.to_string())
}

/// A name that is not taken yet.
pub fn free_name(list: &[Workspace]) -> String {
    (1..).map(|i| format!("Workspace {i}")).find(|n| !list.iter().any(|w| w.name == *n)).unwrap()
}

/// How alike two titles are, 0 to 1: the share of words they have in common. Programs put the name of a
/// document in front and their own behind, so the same document scores highest.
fn alike(a: &str, b: &str) -> f32 {
    if a == b {
        return 1.0;
    }
    let words = |s: &str| s.split_whitespace().map(str::to_lowercase).collect::<Vec<_>>();
    let (a, b) = (words(a), words(b));
    let both = a.iter().filter(|w| b.contains(w)).count() as f32;
    both / a.len().max(b.len()).max(1) as f32 * 0.99
}

/// Which open window takes which place. `open` holds application id and title. Every window and every
/// place is used once, the best pairs first.
pub fn assign(places: &[Place], open: &[(String, String)]) -> Vec<Option<usize>> {
    let mut pairs = Vec::new();
    for (p, place) in places.iter().enumerate() {
        for (w, (app, title)) in open.iter().enumerate() {
            if place.app.eq_ignore_ascii_case(app) {
                pairs.push((alike(&place.title, title), p, w));
            }
        }
    }
    pairs.sort_by(|a, b| b.0.total_cmp(&a.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    let mut out = vec![None; places.len()];
    let mut taken = vec![false; open.len()];
    for (_, p, w) in pairs {
        if out[p].is_none() && !taken[w] {
            out[p] = Some(w);
            taken[w] = true;
        }
    }
    out
}

/// Moves a rectangle onto the screens that are there now. A window on a display that has been
/// unplugged would otherwise be lost.
pub fn rescue(r: [i32; 4], screens: &[[i32; 4]]) -> [i32; 4] {
    let seen = |s: &[i32; 4]| {
        let w = (r[2].min(s[2]) - r[0].max(s[0])).max(0) as i64;
        let h = (r[3].min(s[3]) - r[1].max(s[1])).max(0) as i64;
        w * h
    };
    let area = (r[2] - r[0]).max(1) as i64 * (r[3] - r[1]).max(1) as i64;
    let Some(first) = screens.first() else { return r };
    if screens.iter().map(seen).sum::<i64>() * 4 >= area {
        return r;
    }
    let s = screens.iter().max_by_key(|s| seen(s)).filter(|s| seen(s) > 0).unwrap_or(first);
    let (w, h) = ((r[2] - r[0]).min(s[2] - s[0]), (r[3] - r[1]).min(s[3] - s[1]));
    let (x, y) = (r[0].clamp(s[0], s[2] - w), r[1].clamp(s[1], s[3] - h));
    [x, y, x + w, y + h]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(app: &str, title: &str) -> Place {
        Place { app: app.into(), title: title.into(), ..Default::default() }
    }

    #[test]
    fn windows_find_their_places_again() {
        let places = [
            place("editor", "notes.txt - Editor"),
            place("editor", "plan.txt - Editor"),
            place("browser", "News - Browser"),
        ];
        let open = [
            ("Browser".to_owned(), "Weather - Browser".to_owned()),
            ("editor".to_owned(), "plan.txt - Editor".to_owned()),
            ("editor".to_owned(), "other.txt - Editor".to_owned()),
        ];
        assert_eq!(assign(&places, &open), [Some(2), Some(1), Some(0)]);
        assert_eq!(assign(&places, &open[..1]), [None, None, Some(0)]);
    }

    #[test]
    fn windows_come_back_from_missing_screens() {
        let screens = [[0, 0, 1920, 1040]];
        assert_eq!(rescue([100, 100, 900, 700], &screens), [100, 100, 900, 700]);
        assert_eq!(rescue([2000, 100, 2800, 700], &screens), [1120, 100, 1920, 700]);
        assert_eq!(rescue([-5000, 0, -2000, 2000], &screens), [0, 0, 1920, 1040]);
        assert_eq!(rescue([1, 2, 3, 4], &[]), [1, 2, 3, 4]);
    }

    #[test]
    fn workspaces_survive_the_file() {
        let w = vec![Workspace {
            name: "Work \"quoted\"".into(),
            windows: vec![Place {
                launch: r"C:\a\b.exe".into(),
                app: "b".into(),
                title: "T".into(),
                rect: [-5, 0, 10, 20],
                stance: Stance::Maximised,
            }],
        }];
        let text = toml::to_string_pretty(&File { workspace: w.clone() }).unwrap();
        assert_eq!(toml::from_str::<File>(&text).unwrap().workspace, w);
        assert_eq!(free_name(&[Workspace { name: "Workspace 1".into(), ..Default::default() }]), "Workspace 2");
    }
}
