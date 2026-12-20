//! Meniscus: a liquid glass dock, menu bar and panels for Windows 11.

#![windows_subsystem = "windows"]

mod app;
mod components;
mod config;
mod lifecycle;
mod platform;
mod renderer;
mod shell_mode;
mod themes;
#[cfg(feature = "tools")]
mod tools;
mod ui;
mod utils;

/// Where people get help. Opened in the default browser from the About page, the Meniscus menu and the
/// launcher.
pub const SUPPORT_DISCORD_URL: &str = "https://discord.gg/dhN5KAsaSe";

use config::settings::Config;
use platform::window;
use std::time::Instant;
use utils::{hstr, log};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

fn tell(text: &str, icon: MESSAGEBOX_STYLE) {
    unsafe {
        MessageBoxW(None, &hstr(text), w!("Meniscus"), MB_OK | icon | MB_SETFOREGROUND);
    }
}

fn main() {
    let started = Instant::now();
    platform::system::trust_only_windows();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1));

    if let Some(pid) = value("--guard").and_then(|p| p.parse().ok()) {
        lifecycle::guard(pid);
        return;
    }
    match args.first().map(String::as_str) {
        Some("--glass") => std::process::exit(platform::capture::helper::glass(&args[1..])),
        Some("--stills") => return platform::capture::helper::photograph(&args[1..]),
        _ => {}
    }
    if let Some(i) = args.iter().position(|a| a == "--move-to-desktop") {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        std::process::exit(platform::desks::helper(&args[i + 1..]));
    }
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    #[cfg(feature = "tools")]
    if tools::run(&args) {
        return;
    }
    let quiet = has("--quiet");
    let report = |r: Result<(), String>| {
        if let Err(e) = r {
            log::init();
            log::error(&e);
            if !quiet {
                tell(&e, MB_ICONWARNING);
            }
            std::process::exit(1);
        }
    };
    if has("--shell") {
        return shell_mode::supervise();
    }
    if has("--shell-mode") {
        let r = match value("--shell-mode").map(String::as_str) {
            Some("on") => shell_mode::enable(),
            Some("off") => shell_mode::disable(),
            _ => Ok(()),
        };
        return report(r.map(|_| println!("{:?}", shell_mode::status())));
    }
    if has("--restore") {
        let _ = shell_mode::disable();
        platform::quiet::unsilence();
        if !lifecycle::quit_running() {
            tell("Meniscus is still running and did not react. Please end it in Task Manager.", MB_ICONWARNING);
        }
        lifecycle::restore_by_hand();
        return;
    }
    if has("--quit") {
        if !lifecycle::quit_running() {
            std::process::exit(1);
        }
        return;
    }
    if has("--dump") {
        lifecycle::tell_running(3);
        return;
    }
    if has("--crash") {
        // Lets the recovery be tried out at any time: the taskbar has to come back by itself.
        lifecycle::tell_running(4);
        return;
    }
    if has("--uninstall") {
        return report(lifecycle::uninstall(quiet));
    }
    if has("--install") {
        return report(lifecycle::install().map(|_| ()));
    }
    if let Some(pid) = value("--after").and_then(|p| p.parse().ok()) {
        lifecycle::wait_for(pid);
    }

    window::UNSEEN.store(has("--unseen"), std::sync::atomic::Ordering::Relaxed);
    window::BYSTANDER.store(has("--bystander") || has("--unseen"), std::sync::atomic::Ordering::Relaxed);
    shell_mode::set_standalone(has("--standalone"));
    let Some(_instance) = lifecycle::Instance::acquire() else {
        // Starting Meniscus again is how people look for its settings.
        lifecycle::tell_running(1);
        return;
    };
    log::init();
    lifecycle::install_panic_hook();
    log::info(format!("Meniscus {} starts", env!("CARGO_PKG_VERSION")));
    if has("--autostart") {
        platform::shell::wait_for_desktop();
    }
    let safe = lifecycle::begin_start() || has("--safe");
    match app::App::new(Config::load(), safe, started) {
        Ok(mut app) => {
            if has("--settings") {
                app.show_settings(0);
            }
            app.run();
            app.shutdown();
        }
        Err(e) => {
            log::error(format!("start failed: {e}"));
            lifecycle::restore();
            // As the shell nobody may be able to see or close a message, and Explorer is waiting.
            if !shell_mode::standalone() {
                tell(&format!("Meniscus could not start.\n\n{e}\n\nYour desktop has not been changed."), MB_ICONERROR);
            }
            std::process::exit(1);
        }
    }
}
