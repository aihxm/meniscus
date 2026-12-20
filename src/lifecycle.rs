//! Everything that has to be undone when Meniscus ends, however it ends, plus install and removal.
//!
//! Two things of the system are changed while this program runs: the taskbar (its auto-hide flag and its
//! visibility), and Do Not Disturb of Windows when the user asked for that. Both are written to disk
//! before the first change. They are restored
//!   1. on a normal exit,
//!   2. from the panic hook,
//!   3. by a small guard process that waits for the main process to disappear,
//!   4. at the next start, should all of that have failed,
//!   5. by hand with `Meniscus.exe --restore`.

use crate::config::settings::{data_dir, instance_name};
use crate::platform::{identity, quiet, shell, system, window};
use crate::utils::{hstr, log};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Foundation::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistFile};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, PCWSTR, w};

const ABS_AUTOHIDE: u32 = 1;
static HIDDEN: AtomicBool = AtomicBool::new(false);

fn restore_file() -> PathBuf {
    data_dir().join("restore.toml")
}

fn read_state() -> Option<(u32, u32)> {
    let t: toml::Table = std::fs::read_to_string(restore_file()).ok()?.parse().ok()?;
    let n = |k: &str| t.get(k).and_then(|v| v.as_integer()).map(|v| v as u32);
    Some((n("process")?, n("taskbar")?))
}

/// Records the taskbar state, starts the guard, then hides the taskbar.
pub fn hide_taskbar() -> Result<(), String> {
    if HIDDEN.load(Ordering::Acquire) {
        shell::hide_taskbar();
        return Ok(());
    }
    // A file left over from a crash holds the true original. The present state may be our own.
    let original = read_state().map_or_else(shell::taskbar_state, |(_, t)| t);
    let dir = data_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let text = format!(
        "# Written before the taskbar was hidden. Removed again on exit.\nprocess = {}\ntaskbar = {original}\n",
        std::process::id()
    );
    std::fs::write(restore_file(), text).map_err(|e| format!("{}: {e}", restore_file().display()))?;
    start_guard()?;
    HIDDEN.store(true, Ordering::Release);
    shell::hide_taskbar();
    Ok(())
}

/// Switches on Do Not Disturb of Windows. The guard takes care of it should this process disappear.
pub fn silence_windows() -> Result<(), String> {
    start_guard()?;
    quiet::silence()
}

/// Brings the native taskbar back exactly as it was. Safe to call at any time and more than once.
pub fn restore() {
    quiet::unsilence();
    if let Some((_, state)) = read_state() {
        shell::set_taskbar_visible(true);
        if shell::taskbar_state() != state {
            shell::set_taskbar_state(state);
        }
        let _ = std::fs::remove_file(restore_file());
    } else if HIDDEN.load(Ordering::Acquire) {
        shell::set_taskbar_visible(true);
    }
    HIDDEN.store(false, Ordering::Release);
}

/// `--restore`: works without any record as well.
pub fn restore_by_hand() {
    let known = read_state().is_some();
    restore();
    if !known {
        shell::set_taskbar_visible(true);
        if shell::taskbar_state() & ABS_AUTOHIDE != 0 {
            shell::set_taskbar_state(2);
        }
    }
}

fn start_guard() -> Result<(), String> {
    static STARTED: AtomicBool = AtomicBool::new(false);
    if STARTED.swap(true, Ordering::AcqRel) {
        return Ok(());
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    std::process::Command::new(exe)
        .args(["--guard", &std::process::id().to_string()])
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("The guard process could not start: {e}"))
}

/// Body of the guard process. It sleeps in the kernel until the main process is gone.
pub fn guard(pid: u32) {
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(h, INFINITE);
            let _ = CloseHandle(h);
        }
    }
    // After a clean exit the file is gone. A new instance that took over has written its own id.
    if quiet::silencer() == Some(pid) {
        quiet::unsilence();
    }
    if read_state().is_some_and(|(p, _)| p == pid) {
        log::init();
        log::warn("Meniscus ended unexpectedly. The guard restored the taskbar.");
        restore();
    }
}

pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error(format!("panic: {info}"));
        restore();
        previous(info);
        // Half an application is worse than none: end here, whichever thread it was.
        std::process::exit(101);
    }));
}

// ------------------------------------------------------------------------------- safe start

fn attempts_file() -> PathBuf {
    data_dir().join("starting")
}

/// Counts starts that never reached a stable state. Returns true when the last two did not.
pub fn begin_start() -> bool {
    let _ = std::fs::create_dir_all(data_dir());
    // Left over from a crash that took the guard along.
    quiet::unsilence();
    let n: u32 = std::fs::read_to_string(attempts_file()).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
    let _ = std::fs::write(attempts_file(), (n + 1).to_string());
    n >= 2
}

/// The application has run for a while, or ended in an orderly way.
pub fn mark_stable() {
    let _ = std::fs::remove_file(attempts_file());
}

// -------------------------------------------------------------------------- single instance

pub struct Instance(HANDLE);

impl Instance {
    pub fn acquire() -> Option<Self> {
        unsafe {
            let h = CreateMutexW(None, true, &hstr(format!("Local\\{}.Instance", instance_name()))).ok()?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(h);
                return None;
            }
            Some(Self(h))
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Sends a command to the running instance: 1 opens the settings, 2 quits.
pub fn tell_running(command: usize) -> bool {
    unsafe {
        let Ok(h) = FindWindowW(window::CONTROL_CLASS, &hstr(instance_name())) else { return false };
        // Lets the other process take the foreground for its settings window.
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let _ = AllowSetForegroundWindow(pid);
        PostMessageW(Some(h), window::WM_COMMAND_FROM_INSTANCE, WPARAM(command), LPARAM(0)).is_ok()
    }
}

/// Asks a running instance to quit and waits for it. Returns false when it is still there.
pub fn quit_running() -> bool {
    for i in 0..100 {
        if let Some(i) = Instance::acquire() {
            drop(i);
            return true;
        }
        if i % 20 == 0 {
            tell_running(2);
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    false
}

// --------------------------------------------------------------------------- install, remove

const UNINSTALL: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Meniscus");

pub fn install_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Programs\\Meniscus")
}

fn installed_exe() -> PathBuf {
    install_dir().join("Meniscus.exe")
}

fn shortcut_path() -> PathBuf {
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default())
        .join("Microsoft\\Windows\\Start Menu\\Programs\\Meniscus.lnk")
}

/// This copy runs from the installation folder.
pub fn is_installed() -> bool {
    std::env::current_exe().is_ok_and(|e| e.as_os_str().eq_ignore_ascii_case(installed_exe()))
}

fn set_string(name: PCWSTR, value: &str) -> Result<(), String> {
    let v = hstr(value);
    let bytes = (v.len() as u32 + 1) * 2;
    unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, UNINSTALL, name, REG_SZ.0, Some(v.as_ptr() as _), bytes)
            .ok()
            .map_err(|e| e.message())
    }
}

fn set_number(name: PCWSTR, value: u32) -> Result<(), String> {
    unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, UNINSTALL, name, REG_DWORD.0, Some(&value as *const _ as _), 4)
            .ok()
            .map_err(|e| e.message())
    }
}

/// Inter is part of the program, so its licence goes with every copy.
const LICENCE: (&str, &str) = ("Inter-LICENSE.txt", include_str!("../assets/fonts/Inter-LICENSE.txt"));

/// Installs for the current user. No administrator rights, nothing outside the user's own folders.
pub fn install() -> Result<PathBuf, String> {
    let from = std::env::current_exe().map_err(|e| e.to_string())?;
    let to = installed_exe();
    if !from.as_os_str().eq_ignore_ascii_case(&to) {
        std::fs::create_dir_all(install_dir()).map_err(|e| format!("{}: {e}", install_dir().display()))?;
        std::fs::copy(&from, &to).map_err(|e| format!("{}: {e}", to.display()))?;
        let licence = install_dir().join(LICENCE.0);
        std::fs::write(&licence, LICENCE.1).map_err(|e| format!("{}: {e}", licence.display()))?;
    }
    if let Some(folder) = shortcut_path().parent() {
        std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(|e| e.message())?;
        let exe = hstr(to.to_string_lossy());
        let run = || -> windows::core::Result<()> {
            link.SetPath(&exe)?;
            link.SetWorkingDirectory(&hstr(install_dir().to_string_lossy()))?;
            link.SetDescription(w!("Liquid glass desktop"))?;
            link.SetIconLocation(&exe, 0)?;
            link.cast::<IPersistFile>()?.Save(&hstr(shortcut_path().to_string_lossy()), true)
        };
        run().map_err(|e| format!("Start menu shortcut: {}", e.message()))?;
    }
    let exe = to.to_string_lossy();
    set_string(w!("DisplayName"), "Meniscus")?;
    set_string(w!("DisplayVersion"), env!("CARGO_PKG_VERSION"))?;
    set_string(w!("Publisher"), "Meniscus")?;
    set_string(w!("DisplayIcon"), &exe)?;
    set_string(w!("InstallLocation"), &install_dir().to_string_lossy())?;
    set_string(w!("UninstallString"), &format!("\"{exe}\" --uninstall"))?;
    set_string(w!("QuietUninstallString"), &format!("\"{exe}\" --uninstall --quiet"))?;
    set_number(w!("NoModify"), 1)?;
    set_number(w!("NoRepair"), 1)?;
    set_number(w!("EstimatedSize"), std::fs::metadata(&to).map_or(0, |m| (m.len() / 1024) as u32))?;
    log::info(format!("installed to {}", to.display()));
    Ok(to)
}

/// Starts another copy that takes over as soon as this process has ended.
pub fn hand_over(exe: &std::path::Path, args: &[&str]) -> Result<(), String> {
    std::process::Command::new(exe)
        .args(["--after", &std::process::id().to_string()])
        .args(args)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("{}: {e}", exe.display()))
}

pub fn wait_for(pid: u32) {
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            WaitForSingleObject(h, 10_000);
            let _ = CloseHandle(h);
        }
    }
}

/// Removes everything `install` and normal use have created. Only files this program wrote are
/// deleted, and folders only once they are empty.
pub fn uninstall(quiet: bool) -> Result<(), String> {
    if !quiet {
        let text = w!(
            "Remove Meniscus and its settings?\n\nThe Windows taskbar and desktop stay exactly as they are without it."
        );
        if unsafe { MessageBoxW(None, text, w!("Uninstall Meniscus"), MB_YESNO | MB_ICONQUESTION | MB_SETFOREGROUND) }
            != IDYES
        {
            return Ok(());
        }
    }
    if !quit_running() {
        return Err("Meniscus is still running and did not react. Please end it and try again.".into());
    }
    restore();
    let mut problems = Vec::new();
    for r in [system::set_autostart(false), crate::shell_mode::disable()] {
        problems.extend(r.err());
    }
    if let Err(e) = identity::unregister() {
        log::warn(format!("package identity: {e}"));
    }
    let _ = std::fs::remove_file(shortcut_path());
    unsafe {
        let r = RegDeleteTreeW(HKEY_CURRENT_USER, UNINSTALL);
        if r != ERROR_SUCCESS && r != ERROR_FILE_NOT_FOUND {
            problems.push(r.to_hresult().message());
        }
    }
    let data = data_dir();
    for f in [
        "config.toml",
        "config.bak",
        "config.tmp",
        "config.before-reset.toml",
        "restore.toml",
        "starting",
        "quiet",
        "shell-trial",
        "workspaces.toml",
        "workspaces.new",
        "workspaces.broken.toml",
        "meniscus.log",
        "meniscus.old.log",
    ] {
        let _ = std::fs::remove_file(data.join(f));
    }
    // `dump.png`, and `dump-2.png` and so on for further displays.
    for e in std::fs::read_dir(&data).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with("dump") && name.ends_with(".png") {
            let _ = std::fs::remove_file(e.path());
        }
    }
    let _ = std::fs::remove_dir(&data);

    let exe = installed_exe();
    let _ = std::fs::remove_file(install_dir().join(LICENCE.0));
    if is_installed() {
        // A running program cannot delete its own file, so a short-lived command does it afterwards.
        use std::os::windows::process::CommandExt;
        let line = format!(
            "/d /c ping -n 3 127.0.0.1 >nul & del /q \"{}\" & rmdir \"{}\"",
            exe.display(),
            install_dir().display()
        );
        std::process::Command::new(system::windows_dir().join("System32\\cmd.exe"))
            .raw_arg(line)
            .current_dir(std::env::temp_dir())
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()
            .map_err(|e| e.to_string())?;
    } else {
        let _ = std::fs::remove_file(&exe);
        let _ = std::fs::remove_dir(install_dir());
    }
    if problems.is_empty() { Ok(()) } else { Err(problems.join("\n")) }
}
