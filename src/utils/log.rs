//! Small file logger: `%APPDATA%\Meniscus\meniscus.log`. Past 256 KB it becomes `meniscus.old.log` and a new one
//! begins, so the two never take more than about half a megabyte.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::sync::{Mutex, OnceLock};
use windows::Win32::System::SystemInformation::GetLocalTime;

static FILE: Mutex<Option<File>> = Mutex::new(None);
const LIMIT: u64 = 256 * 1024;

pub fn init() {
    let dir = crate::config::settings::data_dir();
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("meniscus.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > LIMIT) {
        let _ = std::fs::rename(&path, path.with_extension("old.log"));
    }
    *FILE.lock().unwrap_or_else(|e| e.into_inner()) = OpenOptions::new().create(true).append(true).open(path).ok();
}

fn write(level: &str, msg: &str) {
    let t = unsafe { GetLocalTime() };
    let line = format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} {level} {msg}\r\n",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
    );
    if cfg!(debug_assertions) {
        eprint!("{line}");
    }
    let full = match FILE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        Some(f) => f.write_all(line.as_bytes()).is_ok() && f.metadata().is_ok_and(|m| m.len() > LIMIT),
        None => false,
    };
    if full {
        init();
    }
}

/// What only helps while searching for a fault. Written when `MENISCUS_LOG` is set to `debug`.
pub fn debug(m: impl AsRef<str>) {
    static WANTED: OnceLock<bool> = OnceLock::new();
    if *WANTED.get_or_init(|| std::env::var("MENISCUS_LOG").is_ok_and(|v| v == "debug")) {
        write("debug", m.as_ref());
    }
}

pub fn info(m: impl AsRef<str>) {
    write("info ", m.as_ref());
}
pub fn warn(m: impl AsRef<str>) {
    write("warn ", m.as_ref());
}
pub fn error(m: impl AsRef<str>) {
    write("ERROR", m.as_ref());
}
