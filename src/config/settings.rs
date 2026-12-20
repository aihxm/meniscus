//! User settings. Stored as TOML in `%APPDATA%\Meniscus\config.toml`, written atomically, with the
//! previous version kept next to it as `config.bak`.

use super::gaming::Gaming;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeId {
    #[default]
    Obsidian,
    Tide,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    #[default]
    Dark,
    Light,
    /// Follows the Windows app mode.
    Auto,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Typeface {
    /// San Francisco where it is installed, otherwise Inter.
    #[default]
    Auto,
    Inter,
    /// Segoe UI Variable.
    Windows,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Scene {
    #[default]
    Folds,
    Tide,
    Current,
    /// The picture the user had before Meniscus started. Never modified.
    Mine,
}

impl Scene {
    pub const GENERATED: [Scene; 3] = [Scene::Folds, Scene::Tide, Scene::Current];

    pub fn shader_index(self) -> u32 {
        match self {
            Scene::Folds | Scene::Mine => 0,
            Scene::Tide => 1,
            Scene::Current => 2,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Scene::Folds => "Folds",
            Scene::Tide => "Tide",
            Scene::Current => "Current",
            Scene::Mine => "My picture",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Tone {
    #[default]
    Silver,
    Teal,
    Cobalt,
    Copper,
}

impl Tone {
    pub const ALL: [Tone; 4] = [Tone::Silver, Tone::Teal, Tone::Cobalt, Tone::Copper];
    pub fn name(self) -> &'static str {
        match self {
            Tone::Silver => "Silver",
            Tone::Teal => "Teal",
            Tone::Cobalt => "Cobalt",
            Tone::Copper => "Copper",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Motion {
    #[default]
    Full,
    /// Opacity only, no movement.
    Reduced,
    Off,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum GlassSource {
    /// Wallpaper when nothing is behind a surface, live desktop capture when a window is.
    #[default]
    Live,
    /// Live as well, but from the single windows, so that screenshots and recordings show the glass.
    Recordable,
    /// Never capture anything.
    Wallpaper,
}

/// How finely the live glass looks at the desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Detail {
    /// One texel per logical pixel: full on ordinary displays, less on dense ones.
    #[default]
    Auto,
    Full,
    Half,
}

impl Detail {
    /// Texels per physical pixel on a display of this scale.
    pub fn of(self, scale: f32) -> f32 {
        match self {
            Detail::Auto => (1.0 / scale.max(1.0)).max(0.5),
            Detail::Full => 1.0,
            Detail::Half => 0.5,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wallpaper {
    pub scene: Scene,
    pub tone: Tone,
    pub animated: bool,
    /// 0 to 1.
    pub intensity: f32,
}

impl Default for Wallpaper {
    fn default() -> Self {
        Self { scene: Scene::Folds, tone: Tone::Silver, animated: false, intensity: 0.5 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Visibility {
    /// Steps aside for windows that need its place.
    #[default]
    Smart,
    /// Keeps its place, maximised windows end above it.
    Always,
    /// Only comes when the pointer touches the edge.
    Edge,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dock {
    /// Icon edge length in logical pixels.
    pub size: f32,
    /// Extra size under the pointer, 0 to 1.
    pub magnification: f32,
    pub visibility: Visibility,
    /// Settings of version 1, read once and then replaced by `visibility`.
    #[serde(skip_serializing)]
    auto_hide: bool,
    #[serde(skip_serializing)]
    reserve_space: bool,
    pub icon_plates: bool,
    pub labels: bool,
    pub all_displays: bool,
    /// Application ids in dock order. `None` until the first start has read the taskbar pins.
    pub pinned: Option<Vec<String>>,
}

impl Default for Dock {
    fn default() -> Self {
        Self {
            size: 50.0,
            magnification: 0.45,
            visibility: Visibility::Smart,
            auto_hide: false,
            reserve_space: false,
            icon_plates: true,
            labels: true,
            all_displays: true,
            pinned: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Performance {
    /// Upper limit for animation frames per second. 0 follows the display.
    pub max_fps: u32,
    pub wallpaper_fps: u32,
    pub glass: GlassSource,
    /// Frames per second of the live glass.
    pub live_fps: u32,
    pub live_detail: Detail,
}

impl Default for Performance {
    fn default() -> Self {
        Self { max_fps: 0, wallpaper_fps: 30, glass: GlassSource::Live, live_fps: 30, live_detail: Detail::Auto }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shortcuts {
    pub launcher: String,
    pub control_centre: String,
    pub settings: String,
    pub pull_down: String,
    /// Calls the dock anywhere, also over full-screen programs.
    pub dock: String,
    pub notifications: String,
    pub groups: String,
    /// Goes to the next workspace.
    pub workspace: String,
    /// Gaming Mode on or off, also from within a game.
    pub gaming: String,
    /// Emergency exit: restores the Windows desktop and quits.
    pub quit: String,
}

impl Default for Shortcuts {
    fn default() -> Self {
        Self {
            launcher: "Alt+Space".into(),
            control_centre: "Ctrl+Alt+C".into(),
            settings: "Ctrl+Alt+S".into(),
            pull_down: "Ctrl+Alt+B".into(),
            dock: "Ctrl+Alt+D".into(),
            notifications: "Ctrl+Alt+N".into(),
            groups: "Ctrl+Alt+G".into(),
            workspace: "Ctrl+Alt+W".into(),
            gaming: "Ctrl+Alt+Shift+G".into(),
            quit: "Ctrl+Alt+Shift+Q".into(),
        }
    }
}

/// Whether notifications of other programs may be read. Windows does not ask for programs that were
/// not installed from a package, so Meniscus asks itself and does nothing before the answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Consent {
    #[default]
    Ask,
    Yes,
    No,
}

/// What may appear by itself, and how much the desktop moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Focus {
    #[default]
    Off,
    DoNotDisturb,
    Work,
    Personal,
    Gaming,
}

/// Which messages get a banner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Banners {
    None,
    /// Battery, errors, and what Meniscus was asked to do.
    Important,
    All,
}

impl Focus {
    pub const MODES: [Focus; 4] = [Focus::DoNotDisturb, Focus::Work, Focus::Personal, Focus::Gaming];

    pub fn name(self) -> &'static str {
        match self {
            Focus::Off => "Off",
            Focus::DoNotDisturb => "Do Not Disturb",
            Focus::Work => "Work",
            Focus::Personal => "Personal",
            Focus::Gaming => "Gaming",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Focus::Off => "Everything may appear",
            Focus::DoNotDisturb => "No banners, messages wait in the centre",
            Focus::Work => "Only important banners, no music in the bar",
            Focus::Personal => "All banners, device cards and music",
            Focus::Gaming => "Nothing appears, glass and wallpaper rest",
        }
    }

    pub fn banners(self) -> Banners {
        match self {
            Focus::Off | Focus::Personal => Banners::All,
            Focus::Work => Banners::Important,
            Focus::DoNotDisturb | Focus::Gaming => Banners::None,
        }
    }

    /// Cards for headphones that connect.
    pub fn cards(self) -> bool {
        !matches!(self, Focus::DoNotDisturb | Focus::Gaming)
    }

    pub fn music(self) -> bool {
        self != Focus::Work
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Attention {
    pub focus: Focus,
    /// Setting of version 3, replaced by `gaming.automatic`.
    #[serde(skip_serializing)]
    gaming_in_full_screen: Option<bool>,
    /// Notifications of other programs show up in the centre.
    pub notifications: Consent,
    /// Setting of version 2. Its "on" was never asked for, so only an "off" carries over.
    #[serde(skip_serializing)]
    windows_notifications: Option<bool>,
    /// A focus mode without banners also switches on Do Not Disturb of Windows.
    pub silence_windows: bool,
}

impl Default for Attention {
    fn default() -> Self {
        Self {
            focus: Focus::Off,
            gaming_in_full_screen: None,
            notifications: Consent::Ask,
            windows_notifications: None,
            silence_windows: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Widget {
    Clock,
    Calendar,
    Music,
    Weather,
    Battery,
    System,
}

impl Widget {
    pub const ALL: [Widget; 6] =
        [Widget::Clock, Widget::Calendar, Widget::Music, Widget::Weather, Widget::Battery, Widget::System];

    pub fn name(self) -> &'static str {
        match self {
            Widget::Clock => "Clock",
            Widget::Calendar => "Calendar",
            Widget::Music => "Now playing",
            Widget::Weather => "Weather",
            Widget::Battery => "Batteries",
            Widget::System => "System",
        }
    }

    /// Takes the whole width.
    pub fn wide(self) -> bool {
        matches!(self, Widget::Music | Widget::Weather)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Widgets {
    /// Those that are shown, in their order.
    pub order: Vec<Widget>,
    /// Also on the desktop, behind all windows.
    pub on_desktop: bool,
    pub place: String,
    pub latitude: f64,
    pub longitude: f64,
    pub fahrenheit: bool,
}

impl Default for Widgets {
    fn default() -> Self {
        Self {
            order: vec![Widget::Clock, Widget::Calendar, Widget::Music, Widget::System, Widget::Battery],
            on_desktop: false,
            place: String::new(),
            latitude: 0.0,
            longitude: 0.0,
            fahrenheit: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Launcher {
    /// Ask the index of Windows for files.
    pub files: bool,
    /// Documents that were opened last, on the first page.
    pub recent_documents: bool,
    /// Address for web searches, `{}` is replaced by the query.
    pub web_search: String,
    pub recent_searches: Vec<String>,
    /// Application id and number of launches.
    pub usage: std::collections::BTreeMap<String, u32>,
}

impl Default for Launcher {
    fn default() -> Self {
        Self {
            files: true,
            recent_documents: true,
            web_search: "https://duckduckgo.com/?q={}".into(),
            recent_searches: Vec::new(),
            usage: Default::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Files without this entry come from version 1.
    #[serde(default)]
    pub version: u32,
    pub theme: ThemeId,
    pub appearance: Appearance,
    /// 0 solid, 0.5 as designed, 1 clear.
    pub clarity: f32,
    pub typeface: Typeface,
    pub motion: Motion,
    /// The compact bar that is always there.
    pub menu_bar: bool,
    /// The bar that comes down when the pointer rests at the upper edge.
    pub pull_down: bool,
    pub replace_taskbar: bool,
    /// Choosing a window group minimises all other windows.
    pub group_alone: bool,
    pub device_panels: bool,
    /// Meniscus keeps a tray of its own, with the icons programs register from now on.
    pub own_tray: bool,
    /// The Windows key alone opens the launcher.
    pub windows_key: bool,
    pub start_with_windows: bool,
    pub wallpaper: Wallpaper,
    pub dock: Dock,
    pub performance: Performance,
    pub shortcuts: Shortcuts,
    pub attention: Attention,
    pub gaming: Gaming,
    pub widgets: Widgets,
    pub launcher: Launcher,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            version: VERSION,
            theme: ThemeId::Obsidian,
            appearance: Appearance::Dark,
            clarity: 0.5,
            typeface: Typeface::Auto,
            motion: Motion::Full,
            menu_bar: false,
            pull_down: true,
            replace_taskbar: true,
            group_alone: false,
            own_tray: false,
            windows_key: false,
            device_panels: true,
            start_with_windows: false,
            wallpaper: Default::default(),
            dock: Default::default(),
            performance: Default::default(),
            shortcuts: Default::default(),
            attention: Default::default(),
            gaming: Default::default(),
            widgets: Default::default(),
            launcher: Default::default(),
        }
    }
}

const VERSION: u32 = 4;

pub fn data_dir() -> PathBuf {
    // MENISCUS_DATA lets tests and portable installs keep their own folder.
    if let Some(p) = std::env::var_os("MENISCUS_DATA") {
        return PathBuf::from(p);
    }
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_else(|| ".".into())).join("Meniscus")
}

/// Name of this instance. One that keeps its own folder also runs for itself, next to the ordinary one.
pub fn instance_name() -> String {
    match std::env::var("MENISCUS_DATA") {
        Ok(p) => format!("Meniscus {:08x}", crate::utils::hash(&p) as u32),
        Err(_) => "Meniscus".into(),
    }
}

impl Config {
    /// Selects a theme together with the wallpaper that belongs to it.
    pub fn apply_theme(&mut self, theme: ThemeId) {
        self.theme = theme;
        if self.wallpaper.scene != Scene::Mine {
            (self.wallpaper.scene, self.wallpaper.tone) = match theme {
                ThemeId::Obsidian => (Scene::Folds, Tone::Silver),
                ThemeId::Tide => (Scene::Tide, Tone::Teal),
            };
        }
    }

    pub fn path() -> PathBuf {
        data_dir().join("config.toml")
    }

    pub fn load() -> Self {
        let path = Self::path();
        for p in [path.clone(), path.with_extension("bak")] {
            let Ok(text) = std::fs::read_to_string(&p) else { continue };
            match toml::from_str::<Config>(&text) {
                Ok(c) => return c.sanitised(),
                Err(e) => crate::utils::log::warn(format!("{} is not valid and was skipped: {e}", p.display())),
            }
        }
        Self::default()
    }

    /// Hand-edited files may hold anything, so every number is brought back into range.
    pub fn sanitised(mut self) -> Self {
        if std::mem::take(&mut self.dock.auto_hide) {
            self.dock.visibility = Visibility::Edge;
        } else if std::mem::take(&mut self.dock.reserve_space) {
            self.dock.visibility = Visibility::Always;
        }
        if self.version < 2 {
            // The pull-down bar takes over from the fixed one. It can be switched on again.
            self.menu_bar = false;
        }
        if self.attention.windows_notifications.take() == Some(false) {
            self.attention.notifications = Consent::No;
        }
        if self.attention.gaming_in_full_screen.take() == Some(false) {
            self.gaming.automatic = false;
        }
        self.version = VERSION;
        let fix = |v: &mut f32, lo: f32, hi: f32, d: f32| *v = if v.is_finite() { v.clamp(lo, hi) } else { d };
        fix(&mut self.clarity, 0.0, 1.0, 0.5);
        fix(&mut self.wallpaper.intensity, 0.0, 1.0, 0.5);
        fix(&mut self.dock.size, 32.0, 80.0, 50.0);
        fix(&mut self.dock.magnification, 0.0, 1.0, 0.45);
        self.performance.wallpaper_fps = self.performance.wallpaper_fps.clamp(10, 60);
        self.performance.live_fps = self.performance.live_fps.clamp(15, 120);
        if self.performance.max_fps != 0 {
            self.performance.max_fps = self.performance.max_fps.clamp(30, 240);
        }
        self.launcher.recent_searches.truncate(8);
        let mut seen = Vec::new();
        self.widgets.order.retain(|w| {
            !seen.contains(w) && {
                seen.push(*w);
                true
            }
        });
        let globe = self.widgets.latitude.abs() <= 90.0 && self.widgets.longitude.abs() <= 180.0;
        if !globe {
            self.widgets.place.clear();
        }
        if !self.launcher.web_search.starts_with("https://") || !self.launcher.web_search.contains("{}") {
            self.launcher.web_search = Launcher::default().web_search;
        }
        self
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::path();
        let dir = path.parent().ok_or("no settings folder")?;
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let text = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, text).map_err(|e| format!("{}: {e}", tmp.display()))?;
        if path.exists() {
            let _ = std::fs::copy(&path, path.with_extension("bak"));
        }
        std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_a_round_trip() {
        let mut c = Config { theme: ThemeId::Tide, ..Default::default() };
        c.dock.pinned = Some(vec!["Microsoft.Windows.Explorer".into()]);
        c.launcher.usage.insert("a b\\c.exe".into(), 3);
        let text = toml::to_string_pretty(&c).unwrap();
        assert_eq!(toml::from_str::<Config>(&text).unwrap(), c);
    }

    #[test]
    fn partial_and_absurd_files_are_repaired() {
        let c: Config = toml::from_str("theme = \"tide\"\nclarity = 9.0\n[dock]\nsize = -4.0\n").unwrap();
        let c = c.sanitised();
        assert_eq!(c.theme, ThemeId::Tide);
        assert_eq!(c.clarity, 1.0);
        assert_eq!(c.dock.size, 32.0);
        assert!(c.pull_down);
    }

    #[test]
    fn settings_of_version_one_carry_over() {
        let old = |t: &str| toml::from_str::<Config>(t).unwrap().sanitised();
        assert_eq!(old("[dock]\nauto_hide = true\n").dock.visibility, Visibility::Edge);
        assert_eq!(old("[dock]\nreserve_space = true\n").dock.visibility, Visibility::Always);
        assert!(!old("menu_bar = true\n").menu_bar);
        assert!(!old("version = 3\n[attention]\ngaming_in_full_screen = false\n").gaming.automatic);
        // Once saved by this version, the choice stays.
        let c = Config { menu_bar: true, ..Default::default() };
        assert!(old(&toml::to_string_pretty(&c).unwrap()).menu_bar);
    }
}
