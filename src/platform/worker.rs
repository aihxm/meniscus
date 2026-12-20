//! One background thread for calls that can block, and the mailbox that brings results back to the
//! main thread. Callbacks from Core Audio and WinRT use the same mailbox.

use crate::platform::{
    apps, audio, brightness, calendar, desks, devices, files, media, notices, radios, weather, wifi,
};
use crate::renderer::icons::IconPixels;
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::System::Com::{COINIT, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub enum Message {
    Icon(u64, Option<IconPixels>),
    Apps(Vec<apps::InstalledApp>),
    AudioChanged,
    Audio(audio::State),
    /// Something about the media session changed, query it again.
    MediaChanged,
    Media(Option<media::NowPlaying>),
    /// The program reported a new position in the track.
    TimelineChanged,
    Timeline(f32, f32),
    RadiosChanged,
    Radios(radios::State),
    /// A Bluetooth device came, went, connected or disconnected.
    DevicesChanged,
    Devices(Vec<devices::Device>),
    Displays(Vec<brightness::Display>),
    /// What a display confirmed after its slider moved.
    BrightnessSet(isize, f32),
    WifiChanged,
    /// The signal of the connection changed.
    WifiSignal,
    WifiScanned,
    WifiOutcome(wifi::Outcome),
    Wifi(wifi::State),
    /// Programs changed their tray icons.
    TrayChanged,
    /// Title and text of a balloon, only without Explorer.
    Balloon(String, String),
    /// A Focus session of Windows began or ended, or Do Not Disturb was switched.
    QuietChanged,
    /// Whether a Focus session runs, and whether Windows is silenced.
    Quiet(bool, Option<bool>),
    Desks(Vec<desks::Desk>),
    /// The recycle bin holds something.
    Bin(bool),
    /// Windows delivered a notification.
    NoticesChanged,
    /// Something has worked out: title and text.
    Told(String, String),
    /// The Windows key was pressed and released alone.
    WindowsKey,
    /// Notifications of other programs, or `None` when Windows does not allow to read them.
    Notices(Option<Vec<notices::Notice>>),
    /// Appointments of one month.
    Appointments(calendar::Day, Vec<calendar::Appointment>),
    Weather(Result<weather::Weather, String>),
    /// A program has ended that `process::Exit` watched.
    Ended(u32),
    /// The user picked the program of a game.
    Game(String),
    /// A place was looked up for the weather.
    Place(Result<(String, f64, f64), String>),
    /// Files for this query of the launcher.
    Files(String, Vec<files::File>),
    Recent(Vec<files::File>),
    /// Decoded picture for the wallpaper texture of a monitor.
    Picture(isize, Vec<u8>),
    /// Result of a user request that failed, shown as a notification.
    Failed(String, String),
    /// The live capture of this monitor delivered a new frame.
    Frame(isize, Vec<RECT>),
    /// The live capture of this monitor stopped for good.
    CaptureEnded(isize, u64, String),
    /// A window behind the glass started or stopped to forbid capture.
    ProtectionChanged,
    /// The graphics device is gone, for example after a driver update.
    DeviceLost(String),
}

impl Message {
    /// Only says that something could be read again, so it can wait until somebody looks.
    pub fn is_hint(&self) -> bool {
        use Message::*;
        matches!(
            self,
            AudioChanged
                | MediaChanged
                | TimelineChanged
                | RadiosChanged
                | DevicesChanged
                | WifiChanged
                | WifiSignal
                | TrayChanged
                | QuietChanged
                | NoticesChanged
        )
    }
}

static MAILBOX: Mutex<Vec<Message>> = Mutex::new(Vec::new());
static TARGET: AtomicIsize = AtomicIsize::new(0);

pub fn set_target(hwnd: HWND) {
    TARGET.store(hwnd.0 as isize, Ordering::Release);
}

/// Hands a message to the main thread. Callable from any thread.
pub fn post(m: Message) {
    let mut q = MAILBOX.lock().unwrap_or_else(|e| e.into_inner());
    let first = q.is_empty();
    q.push(m);
    drop(q);
    if first {
        let target = TARGET.load(Ordering::Acquire);
        unsafe {
            let _ = PostMessageW(Some(HWND(target as _)), crate::platform::window::WM_WAKE, WPARAM(0), LPARAM(0));
        }
    }
}

pub fn take() -> Vec<Message> {
    std::mem::take(&mut *MAILBOX.lock().unwrap_or_else(|e| e.into_inner()))
}

type Job = Box<dyn FnOnce() + Send>;

pub struct Worker {
    /// Quick answers: audio, media, radios, brightness.
    fast: Sender<Job>,
    /// Long scans: icons, application list.
    slow: Sender<Job>,
    /// Starting programs and shell dialogs. Shell extensions expect a single-threaded apartment.
    shell: Sender<Job>,
}

fn run(rx: Receiver<Job>, model: COINIT) {
    unsafe {
        let _ = CoInitializeEx(None, model);
    }
    for job in rx {
        job();
    }
}

impl Worker {
    pub fn new() -> Self {
        let spawn = |name: &str, model: COINIT| {
            let (tx, rx) = channel::<Job>();
            let _ = std::thread::Builder::new().name(name.into()).stack_size(1 << 20).spawn(move || run(rx, model));
            tx
        };
        Self {
            fast: spawn("meniscus-calls", COINIT_MULTITHREADED),
            slow: spawn("meniscus-scan", COINIT_MULTITHREADED),
            shell: spawn("meniscus-shell", COINIT_APARTMENTTHREADED),
        }
    }

    pub fn call(&self, f: impl FnOnce() + Send + 'static) {
        let _ = self.fast.send(Box::new(f));
    }

    pub fn shell(&self, f: impl FnOnce() + Send + 'static) {
        let _ = self.shell.send(Box::new(f));
    }

    pub fn scan(&self, f: impl FnOnce() + Send + 'static) {
        let _ = self.slow.send(Box::new(f));
    }
}
