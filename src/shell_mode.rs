//! Meniscus in the place of Explorer, an experiment for people who want it. Off unless switched on.
//!
//! Winlogon starts the program named in its `Shell` value after sign-in. The value exists for the whole
//! computer and, since Windows XP, for a single user (`HKEY_CURRENT_USER`), which needs no administrator.
//! Shell Launcher, the modern way, is reserved for the Enterprise, Education and IoT editions.
//!
//! What starts is not the desktop itself but a small supervisor (`--shell`). It keeps the desktop
//! running, and it gives the computer back to Explorer
//!   1. when the user quits Meniscus,
//!   2. when Meniscus ends by itself three times within two minutes,
//!   3. when nobody confirms the first sign-in within a minute.
//!
//! Giving back means: the value is removed, then Explorer starts. Should even the supervisor fail, then
//! Ctrl+Alt+Del and Task Manager still work, see docs/RECOVERY.md.

use crate::config::settings::data_dir;
use crate::lifecycle;
use crate::platform::system::windows_dir;
use crate::utils::{hstr, log};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Controls::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HRESULT, PCWSTR, w};

const KEY: PCWSTR = w!("Software\\Microsoft\\Windows NT\\CurrentVersion\\Winlogon");
const VALUE: PCWSTR = w!("Shell");
/// Seconds to answer after the first sign-in.
const TRIAL: u32 = 60;

static STANDALONE: AtomicBool = AtomicBool::new(false);

/// This process is the desktop, there is no Explorer behind it.
pub fn standalone() -> bool {
    STANDALONE.load(Ordering::Relaxed)
}

pub fn set_standalone(on: bool) {
    STANDALONE.store(on, Ordering::Relaxed);
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Status {
    #[default]
    Off,
    On,
    /// Somebody else's shell. Meniscus keeps its hands off.
    Other(String),
}

fn trial_file() -> PathBuf {
    data_dir().join("shell-trial")
}

fn read(key: PCWSTR) -> Option<String> {
    unsafe {
        let mut b = [0u16; 1024];
        let mut n = size_of_val(&b) as u32;
        RegGetValueW(HKEY_CURRENT_USER, key, VALUE, RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as _), Some(&mut n))
            .ok()
            .ok()?;
        Some(crate::utils::from_wide(&b)).filter(|s| !s.trim().is_empty())
    }
}

/// The program has to be in quotes, its folder may have spaces.
fn write(key: PCWSTR, exe: &std::path::Path) -> Result<(), String> {
    let v = hstr(format!("\"{}\" --shell", exe.display()));
    let bytes = (v.len() as u32 + 1) * 2;
    unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, key, VALUE, REG_SZ.0, Some(v.as_ptr() as _), bytes)
            .ok()
            .map_err(|e| e.message())
    }
}

fn judge(value: Option<String>) -> Status {
    match value {
        None => Status::Off,
        Some(v) if v.to_lowercase().contains("meniscus.exe\" --shell") => Status::On,
        Some(v) if v.trim().eq_ignore_ascii_case("explorer.exe") => Status::Off,
        Some(v) => Status::Other(v),
    }
}

pub fn status() -> Status {
    judge(read(KEY))
}

/// Takes effect with the next sign-in. Only for the installed copy: Winlogon must always find the file.
pub fn enable() -> Result<(), String> {
    if let Status::Other(s) = status() {
        return Err(format!("Another shell is set up for this user: {s}"));
    }
    if !lifecycle::is_installed() {
        return Err(
            "Install Meniscus first (Startup and data). Windows has to find the program in a fixed place.".into()
        );
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(data_dir())
        .and_then(|_| std::fs::write(trial_file(), "The next sign-in asks whether to keep it.\n"))
        .map_err(|e| e.to_string())?;
    write(KEY, &exe)?;
    log::info("Meniscus is the shell of this user from the next sign-in on");
    Ok(())
}

/// Explorer is the shell again. Leaves the value of another program alone.
pub fn disable() -> Result<(), String> {
    let _ = std::fs::remove_file(trial_file());
    if status() != Status::On {
        return Ok(());
    }
    match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, VALUE) } {
        ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => {
            log::info("Explorer is the shell of this user again");
            Ok(())
        }
        e => Err(e.to_hresult().message()),
    }
}

// -------------------------------------------------------------------------------- supervisor

/// Three ends by itself within two minutes are no accident any more.
fn hopeless(ends: &mut Vec<Instant>, now: Instant) -> bool {
    ends.push(now);
    ends.retain(|t| now.duration_since(*t) < Duration::from_secs(120));
    ends.len() >= 3
}

/// Body of `--shell`, started by Windows after sign-in.
pub fn supervise() {
    log::init();
    log::info("Meniscus runs as the shell");
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => return give_back(&e.to_string()),
    };
    if trial_file().exists() {
        std::thread::spawn(|| {
            if ask() {
                let _ = std::fs::remove_file(trial_file());
            } else {
                // The desktop ends normally, and the loop below hands over to Explorer.
                let _ = disable();
                lifecycle::tell_running(2);
            }
        });
    }
    // What Explorer would start after sign-in. Windows brings this along for shells other than its own.
    launch("System32\\runonce.exe", &["/AlternateShellStartup"]);
    let mut ends = Vec::new();
    loop {
        match std::process::Command::new(&exe).arg("--standalone").status() {
            Ok(s) if s.success() => return give_back("the user has quit Meniscus"),
            Ok(s) => {
                log::error(format!("the desktop ended with {s}"));
                if hopeless(&mut ends, Instant::now()) {
                    return give_back("the desktop ended by itself three times");
                }
            }
            Err(e) => return give_back(&e.to_string()),
        }
    }
}

fn give_back(why: &str) {
    log::warn(format!("back to Explorer: {why}"));
    // Explorer only becomes the desktop when it finds itself in the registry.
    if let Err(e) = disable() {
        log::error(format!("the shell entry could not be removed: {e}"));
    }
    if crate::platform::shell::explorer_tray().is_none() {
        launch("explorer.exe", &[]);
    }
}

/// Starts a part of Windows, named by its path in the Windows folder. A copy with a data folder of its own is there to be tested, perhaps next to
/// a running Explorer, and only notes what it would do.
fn launch(program: &str, args: &[&str]) {
    if std::env::var_os("MENISCUS_DATA").is_some() {
        return log::info(format!("would start {program} {}", args.join(" ")));
    }
    if let Err(e) = std::process::Command::new(windows_dir().join(program)).args(args).spawn() {
        log::error(format!("{program}: {e}"));
    }
}

static LEFT: AtomicU32 = AtomicU32::new(0);

/// Asks whether to stay. No answer is a no, in case nothing can be seen or clicked.
fn ask() -> bool {
    unsafe extern "system" fn tick(h: HWND, msg: TASKDIALOG_NOTIFICATIONS, wp: WPARAM, _: LPARAM, _: isize) -> HRESULT {
        unsafe {
            match msg {
                TDN_CREATED => {
                    let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE);
                }
                TDN_TIMER => {
                    let left = TRIAL.saturating_sub(wp.0 as u32 / 1000);
                    if LEFT.swap(left, Ordering::Relaxed) != left {
                        let t = hstr(text(left));
                        SendMessageW(
                            h,
                            TDM_SET_ELEMENT_TEXT.0 as u32,
                            Some(WPARAM(TDE_CONTENT.0 as usize)),
                            Some(LPARAM(t.as_ptr() as isize)),
                        );
                    }
                    if left == 0 {
                        SendMessageW(h, TDM_CLICK_BUTTON.0 as u32, Some(WPARAM(IDNO.0 as usize)), None);
                    }
                }
                _ => {}
            }
        }
        S_OK
    }
    fn text(left: u32) -> String {
        format!(
            "Windows Explorer is not running. Desktop icons and some apps from the Microsoft Store are not available.\n\n\
             Without an answer, Explorer comes back in {left} seconds."
        )
    }
    let content = hstr(text(TRIAL));
    let buttons = [
        TASKDIALOG_BUTTON { nButtonID: IDYES.0, pszButtonText: w!("Keep Meniscus") },
        TASKDIALOG_BUTTON { nButtonID: IDNO.0, pszButtonText: w!("Go back to Explorer") },
    ];
    let c = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        dwFlags: TDF_CALLBACK_TIMER,
        pszWindowTitle: w!("Meniscus"),
        pszMainInstruction: w!("Keep Meniscus as your desktop?"),
        pszContent: PCWSTR(content.as_ptr()),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: IDNO.0,
        pfCallback: Some(tick),
        ..Default::default()
    };
    let mut pressed = 0;
    let shown = unsafe { TaskDialogIndirect(&c, Some(&mut pressed), None, None::<*mut BOOL>) };
    shown.is_ok() && pressed == IDYES.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_shells_are_respected() {
        assert_eq!(judge(None), Status::Off);
        assert_eq!(judge(Some("explorer.exe".into())), Status::Off);
        assert_eq!(
            judge(Some(r#""C:\Users\a\AppData\Local\Programs\Meniscus\Meniscus.exe" --shell"#.into())),
            Status::On
        );
        assert_eq!(judge(Some("cmd.exe".into())), Status::Other("cmd.exe".into()));
    }

    /// On a key that means nothing to Windows.
    #[test]
    fn the_entry_is_written_as_it_is_read() {
        let key = w!("Software\\Meniscus test");
        assert_eq!(judge(read(key)), Status::Off);
        write(key, std::path::Path::new(r"C:\Program Files\Meniscus\Meniscus.exe")).unwrap();
        assert_eq!(read(key).as_deref(), Some(r#""C:\Program Files\Meniscus\Meniscus.exe" --shell"#));
        assert_eq!(judge(read(key)), Status::On);
        assert_eq!(unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key) }, ERROR_SUCCESS);
        assert_eq!(judge(read(key)), Status::Off);
    }

    #[test]
    fn repeated_crashes_end_the_experiment() {
        let t = Instant::now();
        let s = |n| t + Duration::from_secs(n);
        let mut ends = Vec::new();
        assert!(!hopeless(&mut ends, s(0)));
        assert!(!hopeless(&mut ends, s(10)));
        assert!(!hopeless(&mut ends, s(125)));
        assert!(hopeless(&mut ends, s(126)));
    }

    /// Shows the question for a second and answers it like somebody who is not there.
    #[test]
    #[ignore]
    fn no_answer_means_no() {
        std::thread::spawn(|| unsafe {
            for _ in 0..100 {
                std::thread::sleep(Duration::from_millis(50));
                if let Ok(h) = FindWindowW(w!("#32770"), w!("Meniscus")) {
                    SendMessageW(h, TDM_CLICK_BUTTON.0 as u32, Some(WPARAM(IDNO.0 as usize)), None);
                    return;
                }
            }
        });
        assert!(!ask());
    }
}
