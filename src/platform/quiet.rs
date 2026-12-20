//! Focus sessions and Do Not Disturb of Windows.
//!
//! Whether a Focus session runs is documented and free for everybody to read. Starting one needs a
//! permit from Microsoft (a Limited Access Feature), so Meniscus opens the Clock app for that.
//!
//! Do Not Disturb has no documented switch at all. The object behind the one in the settings of Windows
//! can be reached through COM, without touching the registry. It is used only after the user asked
//! for it ("Silence Windows as well"), every change is read back, the state from before is written
//! down and restored when the mode ends, and everything else works without it.

use crate::config::settings::data_dir;
use crate::platform::worker::{Message, post};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;
use windows::Foundation::TypedEventHandler;
use windows::UI::Shell::FocusSessionManager;
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, PCWSTR, PWSTR, Result, interface};

// ------------------------------------------------------------------------------ focus sessions

static MANAGER: Mutex<Option<FocusSessionManager>> = Mutex::new(None);

/// Whether a Focus session of Windows runs. Orders the event on first use.
pub fn session_active() -> bool {
    let run = || -> Result<bool> {
        let mut m = MANAGER.lock().unwrap_or_else(|e| e.into_inner());
        if m.is_none() {
            if !FocusSessionManager::IsSupported()? {
                return Ok(false);
            }
            let new = FocusSessionManager::GetDefault()?;
            new.IsFocusActiveChanged(&TypedEventHandler::new(|_, _| {
                post(Message::QuietChanged);
                Ok(())
            }))?;
            *m = Some(new);
        }
        m.as_ref().unwrap().IsFocusActive()
    };
    run().unwrap_or(false)
}

pub fn shutdown() {
    *MANAGER.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

// ------------------------------------------------------------------------------ do not disturb

#[interface("6bff4732-81ec-4ffb-ae67-b6c1bc29631f")]
unsafe trait IQuietHoursSettings: IUnknown {
    unsafe fn get_profile(&self, p: *mut PWSTR) -> HRESULT;
    unsafe fn put_profile(&self, p: PCWSTR) -> HRESULT;
}

const QUIET_HOURS: GUID = GUID::from_u128(0xf53321fa_34f8_4b7f_b9a3_361877cb94cf);
const LOUD: &str = "Microsoft.QuietHoursProfile.Unrestricted";
const QUIET: &str = "Microsoft.QuietHoursProfile.PriorityOnly";

fn object() -> Result<IQuietHoursSettings> {
    unsafe { CoCreateInstance(&QUIET_HOURS, None, CLSCTX_LOCAL_SERVER) }
}

fn profile(q: &IQuietHoursSettings) -> Result<String> {
    unsafe {
        let mut p = PWSTR::null();
        q.get_profile(&mut p).ok()?;
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        Ok(s)
    }
}

/// Whether Windows keeps its banners back. `None` when this version cannot be asked.
pub fn silenced() -> Option<bool> {
    let p = object().and_then(|q| profile(&q)).ok()?;
    // Anything that is not one of the known profiles means that Windows has changed.
    p.starts_with("Microsoft.QuietHoursProfile.").then(|| p != LOUD)
}

/// Windows works through changes in the background. Two of them close together can end with the first
/// one some 30 ms later, although the second has been read back. So a change only counts when it stays.
fn set(wanted: &str) -> std::result::Result<(), String> {
    let q = object().map_err(|e| e.message())?;
    let wide: Vec<u16> = wanted.encode_utf16().chain([0]).collect();
    let mut now = String::new();
    for _ in 0..4 {
        unsafe { q.put_profile(PCWSTR(wide.as_ptr())) }.ok().map_err(|e| e.message())?;
        let mut stayed = 0;
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(15));
            now = profile(&q).map_err(|e| e.message())?;
            stayed = if now == wanted { stayed + 1 } else { 0 };
            if stayed == 10 {
                return Ok(());
            }
        }
    }
    Err(format!("Windows stayed with {now}"))
}

/// Holds the id of the process that silenced Windows.
fn note() -> PathBuf {
    data_dir().join("quiet")
}

/// Process that silenced Windows and has not taken it back.
pub fn silencer() -> Option<u32> {
    std::fs::read_to_string(note()).ok()?.trim().parse().ok()
}

/// Switches Do Not Disturb on, unless it is on already, and remembers that it was us.
pub fn silence() -> std::result::Result<(), String> {
    if silenced() == Some(true) {
        return Ok(());
    }
    std::fs::write(note(), std::process::id().to_string()).map_err(|e| e.to_string())?;
    set(QUIET).inspect_err(|_| {
        // It may still get through later.
        let _ = set(LOUD);
        let _ = std::fs::remove_file(note());
    })
}

/// Takes back what `silence` did. Does nothing when the user had switched it on alone.
pub fn unsilence() {
    if note().exists() {
        // Also called from the guard and from the panic hook, whose threads know nothing of COM.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        if let Err(e) = set(LOUD) {
            crate::utils::log::warn(format!("Do Not Disturb could not be switched off again: {e}"));
        }
        let _ = std::fs::remove_file(note());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Silences Windows for a blink and puts everything back. Skipped while the user wants silence.
    #[test]
    #[ignore]
    fn do_not_disturb_comes_and_goes() {
        unsafe {
            let _ =
                windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        println!("focus session {}, silenced {:?}", session_active(), silenced());
        if silenced() != Some(false) {
            return;
        }
        let dir = std::env::temp_dir().join("meniscus-quiet-test");
        std::fs::create_dir_all(&dir).unwrap();
        unsafe { std::env::set_var("MENISCUS_DATA", &dir) };
        assert_eq!(silence(), Ok(()));
        assert_eq!(silenced(), Some(true));
        unsilence();
        assert_eq!(silenced(), Some(false));
        // Changes that follow each other closely must not win later.
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(silenced(), Some(false));
        unsilence();
        assert!(!note().exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
