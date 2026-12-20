//! What Meniscus gives up while a game runs, for all games and for single ones.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    /// No surface on any display, and no shortcuts. Otherwise only the display of the game is left alone.
    pub hide_everywhere: bool,
    /// No live glass, no moving wallpaper, no decorative animation.
    pub rest_glass: bool,
    /// No banners.
    pub silent: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self { hide_everywhere: false, rest_glass: true, silent: true }
    }
}

/// When live glass and banners come back. The dock is there as soon as another window has the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Restore {
    Left,
    #[default]
    Closed,
}

/// A program that counts as a game even in a window.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Game {
    pub name: String,
    /// File name of the program, or its whole path.
    pub program: String,
    /// Off: this program never counts as a game, not even in full screen.
    pub enabled: bool,
    pub restore: Restore,
    #[serde(flatten)]
    pub rules: Rules,
}

impl Default for Game {
    fn default() -> Self {
        Self {
            name: String::new(),
            program: String::new(),
            enabled: true,
            restore: Default::default(),
            rules: Rules { hide_everywhere: true, ..Default::default() },
        }
    }
}

impl Game {
    pub fn new(name: &str, program: &str) -> Self {
        Self { name: name.into(), program: program.into(), ..Default::default() }
    }

    /// `path` is the lower-case path of a running program.
    fn is(&self, path: &str) -> bool {
        let wanted = self.program.trim().to_lowercase();
        let file = path.rsplit('\\').next().unwrap_or(path);
        !wanted.is_empty() && if wanted.contains('\\') { path == wanted } else { file == wanted }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Gaming {
    /// Recognise games by themselves. The shortcut works either way.
    pub automatic: bool,
    /// For programs that fill a display and are not in the list.
    #[serde(flatten)]
    pub rules: Rules,
    pub games: Vec<Game>,
}

impl Default for Gaming {
    fn default() -> Self {
        Self { automatic: true, rules: Default::default(), games: vec![Game::new("Rocket League", "RocketLeague.exe")] }
    }
}

impl Gaming {
    pub fn find(&self, path: &str) -> Option<&Game> {
        self.games.iter().find(|g| g.is(path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROCKET: &str = "d:\\steam\\steamapps\\common\\rocketleague\\binaries\\win64\\rocketleague.exe";

    #[test]
    fn games_are_found_by_name_or_path() {
        let mut g = Gaming::default();
        assert_eq!(g.find(ROCKET).map(|g| g.name.as_str()), Some("Rocket League"));
        assert!(g.find("c:\\windows\\explorer.exe").is_none());
        assert!(g.find("").is_none());
        g.games = vec![Game::new("Mine", "D:\\Games\\Game.exe"), Game::new("Empty", " ")];
        assert!(g.find("d:\\games\\game.exe").is_some());
        assert!(g.find("e:\\other\\game.exe").is_none());
    }

    #[test]
    fn single_rules_can_be_written_by_hand() {
        let g: Gaming = toml::from_str(
            "silent = false\n[[games]]\nname = \"A\"\nprogram = \"a.exe\"\nrestore = \"left\"\nrest_glass = false\n",
        )
        .unwrap();
        assert!(g.automatic && !g.rules.silent && g.rules.rest_glass);
        assert_eq!(g.games[0].restore, Restore::Left);
        assert!(g.games[0].enabled && g.games[0].rules.silent && !g.games[0].rules.rest_glass);
        assert_eq!(toml::from_str::<Gaming>(&toml::to_string_pretty(&g).unwrap()).unwrap(), g);
    }
}
