//! Code points of Segoe Fluent Icons used by the interface.

pub const SEARCH: &str = "\u{E721}";
pub const BLUETOOTH: &str = "\u{E702}";
pub const WIRED: &str = "\u{E839}";
pub const WIFI: [&str; 4] = ["\u{E872}", "\u{E873}", "\u{E874}", "\u{E701}"];
pub const OFFLINE: &str = "\u{F384}";
pub const VOLUME: [&str; 4] = ["\u{E992}", "\u{E993}", "\u{E994}", "\u{E995}"];
pub const MUTE: &str = "\u{E74F}";
pub const SETTINGS: &str = "\u{E713}";
pub const BRIGHTNESS: &str = "\u{E706}";
pub const DIM: &str = "\u{EC8A}";
pub const MOON: &str = "\u{E708}";
pub const APPEARANCE: &str = "\u{E793}";
pub const SCREENSHOT: &str = "\u{E722}";
pub const PROJECT: &str = "\u{E7F4}";
pub const LOCK: &str = "\u{E72E}";
pub const POWER: &str = "\u{E7E8}";
pub const SLEEP: &str = "\u{E708}";
pub const PLAY: &str = "\u{F5B0}";
pub const PAUSE: &str = "\u{F8AE}";
pub const NEXT: &str = "\u{F8AD}";
pub const PREVIOUS: &str = "\u{F8AC}";
pub const CHECK: &str = "\u{E73E}";
pub const RIGHT: &str = "\u{E76C}";
pub const SPEAKER: &str = "\u{E7F5}";
pub const HEADPHONES: &str = "\u{E7F6}";
pub const PALETTE: &str = "\u{E790}";
pub const PICTURE: &str = "\u{E8B9}";
pub const GAUGE: &str = "\u{EC4A}";
pub const DISPLAY: &str = "\u{E7F8}";
pub const KEYBOARD: &str = "\u{E765}";
pub const INFO: &str = "\u{E946}";
pub const DOCK: &str = "\u{E90E}";
pub const CLOSE: &str = "\u{E711}";
pub const GLOBE: &str = "\u{E774}";
pub const HELP: &str = "\u{E897}";
pub const RECENT: &str = "\u{E81C}";
pub const REVEAL: &str = "\u{E70E}";
pub const WARNING: &str = "\u{E7BA}";
pub const MUSIC: &str = "\u{E8D6}";
pub const WAVES: &str = "\u{E9D9}";
pub const FOLDER: &str = "\u{E8B7}";
pub const EXIT: &str = "\u{F3B1}";

pub const BELL: &str = "\u{EA8F}";
pub const CALENDAR: &str = "\u{E787}";
pub const GAME: &str = "\u{E7FC}";
pub const WORK: &str = "\u{E821}";
pub const PERSON: &str = "\u{E77B}";
pub const ADD: &str = "\u{E710}";
pub const REMOVE: &str = "\u{E738}";
pub const DOWN: &str = "\u{E70D}";
pub const LEFT: &str = "\u{E76B}";
pub const CALCULATOR: &str = "\u{E8EF}";
pub const GROUPS: &str = "\u{E7C4}";
pub const PROCESSOR: &str = "\u{EEA1}";
pub const RAM: &str = "\u{EEA0}";
pub const DRIVE: &str = "\u{EDA2}";
pub const PLUG: &str = "\u{E83E}";
pub const CLOUD: &str = "\u{E753}";
pub const MIC: &str = "\u{E720}";
pub const MIC_OFF: &str = "\u{EC54}";
pub const MOUSE: &str = "\u{E962}";
pub const PEN: &str = "\u{EDC6}";
pub const PHONE: &str = "\u{E8EA}";
pub const WATCH: &str = "\u{E121}";
pub const REFRESH: &str = "\u{E72C}";
pub const MORE: &str = "\u{E712}";
pub const APPS: &str = "\u{E71D}";
pub const RENAME: &str = "\u{E8AC}";
pub const DELETE: &str = "\u{E74D}";
pub const WIDGETS: &str = "\u{F246}";

/// Battery outline with ten fill steps, plain and charging.
pub fn battery(percent: u8, charging: bool) -> String {
    let step = (percent as u32 + 5) / 10;
    let base = if charging { 0xE85A } else { 0xE850 };
    let code = match (step, charging) {
        (10, false) => 0xE83F,
        (10, true) => 0xEA93,
        (s, _) => base + s,
    };
    char::from_u32(code).unwrap_or(' ').to_string()
}
