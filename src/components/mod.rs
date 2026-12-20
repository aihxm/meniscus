//! Components read `Context`, draw through `Ui` and return `Action`s. They never touch Windows
//! themselves, which keeps every side effect in one place (`app.rs`).

pub mod centre;
pub mod control_centre;
pub mod device_panel;
pub mod dock;
pub mod groups;
pub mod launcher;
pub mod menu;
pub mod menu_bar;
pub mod notifications;
pub mod now_playing;
pub mod pages;
pub mod pull_down;
pub mod settings;
pub mod widgets;

use crate::config::settings::{Config, Focus};
use crate::config::workspaces::Workspace;
use crate::platform::apps::Index;
use crate::platform::calendar::{Appointment, Day};
use crate::platform::files::File;
use crate::platform::media::{Command, NowPlaying};
use crate::platform::notices::Notice;
use crate::platform::system::{Battery, Load};
use crate::platform::tasks::{AppWindow, Tasks};
use crate::platform::weather::Weather;
use crate::platform::{audio, brightness, desks, devices, radios, tray, wifi};
use crate::renderer::draw::Rect;
use windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY;

/// Transparent space around every floating surface, for shadows and spring overshoot.
pub const MARGIN: f32 = 40.0;

/// Everything the components know about the system. Filled from events, never polled by them.
#[derive(Default)]
pub struct Sys {
    pub tasks: Tasks,
    pub index: Index,
    pub audio: audio::State,
    pub media: Option<NowPlaying>,
    pub radios: radios::State,
    pub devices: Vec<devices::Device>,
    /// Brightness of every screen.
    pub displays: Vec<brightness::Display>,
    pub wifi: wifi::State,
    /// Icons of other programs. Filled only while Meniscus keeps a tray of its own.
    pub tray: Vec<tray::Item>,
    pub own_tray: bool,
    /// A Focus session of Windows runs.
    pub session: bool,
    /// Windows keeps its banners back. `None` when it cannot be asked.
    pub silenced: Option<bool>,
    pub desks: Vec<desks::Desk>,
    pub battery: Option<Battery>,
    /// The mode in force: the chosen one, or Gaming while a game asks for silence.
    pub focus: Focus,
    /// Name of the game that runs.
    pub game: Option<String>,
    /// Glass and wallpaper may move by themselves.
    pub lively: bool,
    /// What Meniscus had to say and nobody has put away yet.
    pub messages: Vec<centre::Message>,
    /// Notifications of other programs, newest first.
    pub notices: Vec<Notice>,
    /// Those that left the list of Windows since Meniscus started, newest first. Never on disk.
    pub history: Vec<Notice>,
    /// Windows lets us read them.
    pub notices_allowed: bool,
    pub appointments: Vec<Appointment>,
    pub weather: Option<Weather>,
    pub load: Load,
    /// Files for a query of the launcher, and the documents used last.
    pub files: (String, Vec<File>),
    pub recent: Vec<File>,
    /// Windows the user has put together.
    pub groups: Vec<Vec<isize>>,
    /// Named arrangements, and the one chosen last.
    pub workspaces: Vec<Workspace>,
    pub workspace: Option<usize>,
    pub date: String,
    pub time: String,
    pub language: String,
    pub bin_full: bool,
    pub installed: bool,
    /// Runs with package identity, and whether Windows would let us register one.
    pub identity: bool,
    pub developer: bool,
    pub shell: crate::shell_mode::Status,
    /// There is no Explorer, Meniscus is the desktop.
    pub standalone: bool,
    pub edition: String,
    pub shortcut_errors: Vec<String>,
    pub live_glass: bool,
    /// Windows applications use their light mode.
    pub windows_light: bool,
    /// The native taskbar is on screen at the moment, so the dock makes room for it.
    pub taskbar_shown: bool,
    pub gpu_name: String,
    /// Name of the typeface in use.
    pub typeface: String,
    pub memory: (u64, u64, u64),
}

/// An application as the dock and the menu bar see it.
#[derive(Clone, Debug, PartialEq)]
pub struct AppId {
    /// Launch id: AppsFolder entry or program path.
    pub id: String,
    pub name: String,
}

impl Sys {
    /// Matches a window with an installed application.
    pub fn app_of(&self, w: &AppWindow) -> AppId {
        let found =
            self.index.by_id(&w.app).or_else(|| self.index.by_target(&w.exe)).or_else(|| self.index.by_folder(&w.exe));
        match found {
            Some(a) => AppId { id: a.id.clone(), name: a.name.clone() },
            None => {
                let file = w.exe.rsplit('\\').next().unwrap_or(&w.exe).trim_end_matches(".exe");
                let mut name = file.to_owned();
                if let Some(c) = name.get_mut(0..1) {
                    c.make_ascii_uppercase();
                }
                AppId { id: if w.exe.is_empty() { w.app.clone() } else { w.exe.clone() }, name }
            }
        }
    }

    pub fn name_of(&self, id: &str) -> Option<String> {
        if let Some(a) = self.index.by_id(id).or_else(|| self.index.by_target(id)) {
            return Some(a.name.clone());
        }
        // Until the list of applications has been read, pins show up with a provisional name.
        if self.index.list.is_empty() {
            let end =
                id.rsplit(['\\', '!', '.']).find(|s| !s.eq_ignore_ascii_case("exe") && !s.is_empty()).unwrap_or(id);
            return Some(end.to_owned());
        }
        let path = std::path::Path::new(id);
        (path.is_absolute() && path.exists())
            .then(|| path.file_stem().unwrap_or_default().to_string_lossy().into_owned())
    }

    pub fn foreground(&self) -> Option<&AppWindow> {
        self.tasks.windows.iter().find(|w| w.hwnd == self.tasks.foreground)
    }
}

pub struct Context<'a> {
    pub cfg: &'a Config,
    pub sys: &'a Sys,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    MenuBar,
    Dock,
    ControlCentre,
    Launcher,
    Device,
    Menu,
    Toast,
    Settings,
    /// The system bar at the upper edge.
    PullDown,
    /// Notification Centre.
    Centre,
    /// Widgets on the desktop.
    Board,
    /// Window groups.
    Groups,
}

#[derive(Clone, Debug)]
pub struct MenuItem {
    pub label: String,
    pub icon: Option<&'static str>,
    pub hint: String,
    pub checked: bool,
    pub enabled: bool,
    pub action: Option<Action>,
}

impl MenuItem {
    pub fn new(label: impl Into<String>, action: Action) -> Self {
        Self {
            label: label.into(),
            icon: None,
            hint: String::new(),
            checked: false,
            enabled: true,
            action: Some(action),
        }
    }
    pub fn separator() -> Self {
        Self { label: String::new(), icon: None, hint: String::new(), checked: false, enabled: false, action: None }
    }
    pub fn icon(mut self, g: &'static str) -> Self {
        self.icon = Some(g);
        self
    }
    pub fn hint(mut self, h: &str) -> Self {
        self.hint = h.to_owned();
        self
    }
    pub fn checked(mut self, on: bool) -> Self {
        self.checked = on;
        self
    }
    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }
    pub fn is_separator(&self) -> bool {
        self.action.is_none() && self.label.is_empty()
    }
}

/// A change to the settings. Applied, saved and followed up by the application.
#[derive(Clone)]
pub struct Edit(pub std::rc::Rc<dyn Fn(&mut Config)>);

impl std::fmt::Debug for Edit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Edit")
    }
}

#[derive(Clone, Debug)]
pub enum WifiAsk {
    Scan,
    Connect(Box<wifi::Network>, wifi::Secret),
    Disconnect,
    /// Name of the profile.
    Forget(String),
}

#[derive(Clone, Debug)]
pub enum Action {
    Launch(String),
    Activate(isize),
    Minimise(isize),
    Close(isize),
    /// WM_SYSCOMMAND code for a window.
    System(isize, u32),
    Open(String),
    OpenWith(String, String),
    Toggle(Kind),
    /// Opens the settings window on a page.
    Settings(usize),
    Dismiss,
    /// Opens a menu near a rectangle of the calling surface.
    Menu(Rect, bool, Vec<MenuItem>),
    /// Opens the panel for an audio output.
    Device(Rect),
    Volume(audio::Flow, f32),
    Mute(audio::Flow),
    /// Makes a device the default one.
    Endpoint(audio::Flow, String),
    /// Screen and level.
    Brightness(isize, f32),
    /// Opens the Control Centre on one of its pages.
    Page(pages::Page),
    Wifi(WifiAsk),
    /// Shows the icons of other programs: our own list, or the hidden ones of Windows.
    OpenTray,
    /// Presses one of them.
    Tray(u64, tray::Press),
    /// Moves the calling surface by logical pixels.
    MoveWindow(f32, f32),
    Radio {
        wifi: bool,
        on: bool,
    },
    WindowsLight(bool),
    Media(Command),
    Edit(Edit),
    /// Gaming Mode on or off.
    Gaming,
    /// Asks for the program of a game.
    PickGame,
    /// Sends a shortcut to the foreground application.
    Chord(Vec<VIRTUAL_KEY>),
    EmptyBin,
    RevealTaskbar,
    /// Gives the keyboard to the calling surface.
    TakeFocus,
    /// Puts messages away: numbers in the list of Windows, and our own.
    Forget(Vec<u32>, Vec<u64>),
    ClearHistory,
    /// A month of the calendar came into view.
    Month(Day),
    /// Asks the index of Windows for files.
    Files(String),
    Copy(String),
    /// Looks up a place for the weather.
    Place(String),
    /// Brings these windows to the front together.
    Stage(Vec<isize>),
    /// Adds the second group of windows to the first.
    Combine(Vec<isize>, Vec<isize>),
    Separate(Vec<isize>),
    /// Keeps the windows of this desktop, as a new workspace or in place of an old one.
    KeepWorkspace(Option<usize>),
    RenameWorkspace(usize, String),
    DropWorkspace(usize),
    Workspace(usize),
    /// Goes to a virtual desktop, or sends windows there.
    Desk(windows::core::GUID),
    SendToDesk(Vec<isize>, windows::core::GUID),
    Lock,
    Sleep,
    /// The dialogue of Windows for shutting down, restarting and signing out.
    PowerMenu,
    /// Ends the Windows session, for when there is no Explorer to ask.
    SignOut,
    Restart,
    ShutDown,
    /// Package identity: register or remove.
    Identity(bool),
    /// Meniscus instead of Explorer from the next sign-in on.
    ShellMode(bool),
    ResetSettings,
    Install,
    Uninstall,
    Quit,
}

pub fn edit(f: impl Fn(&mut Config) + 'static) -> Action {
    Action::Edit(Edit(std::rc::Rc::new(f)))
}

/// Symbol for the current connection, and whether it counts as on.
pub fn network_symbol(r: &radios::State) -> (&'static str, bool) {
    use crate::ui::glyph;
    match r.link {
        radios::Link::Wifi => (glyph::WIFI[(r.bars.clamp(1, 4) - 1) as usize], true),
        radios::Link::Wired => (glyph::WIRED, true),
        radios::Link::None if r.wifi == Some(true) => (glyph::WIFI[0], false),
        radios::Link::None => (glyph::OFFLINE, false),
    }
}

pub fn volume_symbol(a: &audio::State) -> &'static str {
    use crate::ui::glyph;
    if a.muted {
        return glyph::MUTE;
    }
    glyph::VOLUME[if a.volume <= 0.005 { 0 } else { (a.volume * 2.999) as usize + 1 }.min(3)]
}
