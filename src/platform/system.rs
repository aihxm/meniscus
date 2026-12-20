//! Light or dark mode, battery, load, clock, and power actions.

use crate::utils::hstr;
use std::path::PathBuf;
use windows::Win32::Foundation::*;
use windows::Win32::Globalization::{DATE_USE_ALT_CALENDAR, GetDateFormatEx, GetTimeFormatEx, TIME_NOSECONDS};
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_SEARCH_SYSTEM32, LOAD_LIBRARY_SEARCH_USER_DIRS, SetDefaultDllDirectories,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS, SetSuspendState};
use windows::Win32::System::Registry::*;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::SystemInformation::{GetLocalTime, GetSystemWindowsDirectoryW};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

/// The folder of Windows. Its programs are started by their full path, so that nothing that happens to lie
/// next to Meniscus or in `PATH` can take their place.
pub fn windows_dir() -> PathBuf {
    let mut b = [0u16; MAX_PATH as usize];
    let n = unsafe { GetSystemWindowsDirectoryW(Some(&mut b)) } as usize;
    PathBuf::from(String::from_utf16_lossy(&b[..n.min(b.len())]))
}

/// Libraries loaded from here on come from Windows itself, not from the folder Meniscus was started in. That
/// is often the downloads folder.
pub fn trust_only_windows() {
    unsafe {
        let _ = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32 | LOAD_LIBRARY_SEARCH_USER_DIRS);
    }
}

// ------------------------------------------------------------------------- light / dark mode

const PERSONALIZE: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");

pub fn windows_is_light() -> bool {
    unsafe {
        let mut v = 0u32;
        let mut n = 4;
        let r = RegGetValueW(
            HKEY_CURRENT_USER,
            PERSONALIZE,
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut _ as _),
            Some(&mut n),
        );
        r == ERROR_SUCCESS && v != 0
    }
}

/// Switches the app mode, the value behind "Choose your default app mode" in the Windows settings.
/// The mode of Windows itself is left alone, so switching back restores exactly what was there.
pub fn set_windows_light(light: bool) -> Result<(), String> {
    unsafe {
        let v = light as u32;
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            PERSONALIZE,
            w!("AppsUseLightTheme"),
            REG_DWORD.0,
            Some(&v as *const _ as _),
            4,
        )
        .ok()
        .map_err(|e| e.message())?;
        let s = w!("ImmersiveColorSet");
        let mut r = 0;
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(s.0 as isize),
            SMTO_ABORTIFHUNG,
            200,
            Some(&mut r),
        );
        Ok(())
    }
}

// ----------------------------------------------------------------------------------- battery

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
}

pub fn battery() -> Option<Battery> {
    unsafe {
        let mut s = SYSTEM_POWER_STATUS::default();
        GetSystemPowerStatus(&mut s).ok()?;
        // 128 = no battery, 255 = unknown.
        if s.BatteryFlag & 128 != 0 || s.BatteryLifePercent > 100 {
            return None;
        }
        Some(Battery { percent: s.BatteryLifePercent, charging: s.ACLineStatus == 1 })
    }
}

// -------------------------------------------------------------------------------------- load

/// How busy the computer is. Read only while somebody looks at it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Load {
    /// 0 to 1.
    pub cpu: f32,
    pub memory: f32,
    pub memory_used: f32,
    pub memory_total: f32,
    /// System drive, gigabytes.
    pub disk_free: f32,
    pub disk_total: f32,
    pub times: (u64, u64),
}

impl Load {
    /// Processor time counts since the sample before, so the first one says nothing about it.
    pub fn next(&self) -> Self {
        use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
        use windows::Win32::System::Threading::GetSystemTimes;
        let mut out = Self { cpu: self.cpu, ..Default::default() };
        unsafe {
            let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
            if GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).is_ok() {
                let n = |f: FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
                // Kernel time includes the idle time.
                let now = (n(idle), n(kernel) + n(user));
                let (i, all) = (now.0.saturating_sub(self.times.0), now.1.saturating_sub(self.times.1));
                if self.times.1 > 0 && all > 0 {
                    out.cpu = (1.0 - i as f32 / all as f32).clamp(0.0, 1.0);
                }
                out.times = now;
            }
            let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
            const GB: f32 = 1_073_741_824.0;
            if GlobalMemoryStatusEx(&mut m).is_ok() {
                out.memory_total = m.ullTotalPhys as f32 / GB;
                out.memory_used = (m.ullTotalPhys - m.ullAvailPhys) as f32 / GB;
                out.memory = out.memory_used / out.memory_total.max(0.001);
            }
            let (mut free, mut total) = (0, 0);
            let drive = hstr(std::env::var("SystemDrive").unwrap_or("C:".into()) + "\\");
            if GetDiskFreeSpaceExW(&drive, Some(&mut free), Some(&mut total), None).is_ok() {
                out.disk_free = free as f32 / GB;
                out.disk_total = total as f32 / GB;
            }
        }
        out
    }
}

// ------------------------------------------------------------------------------------- clock

/// Date and time in the user's own regional format.
pub fn clock() -> (String, String) {
    unsafe {
        let mut b = [0u16; 64];
        let n = GetDateFormatEx(PCWSTR::null(), DATE_USE_ALT_CALENDAR, None, w!("ddd d MMM"), Some(&mut b), None);
        let date = String::from_utf16_lossy(&b[..(n.max(1) - 1) as usize]);
        let n = GetTimeFormatEx(PCWSTR::null(), TIME_NOSECONDS, None, PCWSTR::null(), Some(&mut b));
        let time = String::from_utf16_lossy(&b[..(n.max(1) - 1) as usize]);
        (date, time)
    }
}

pub fn milliseconds_to_next_minute() -> u32 {
    let t = unsafe { GetLocalTime() };
    60_000 - (t.wSecond as u32 * 1000 + t.wMilliseconds as u32) + 30
}

/// Two-letter code of the active keyboard layout of a window.
pub fn keyboard_language(hwnd: HWND) -> String {
    use windows::Win32::Globalization::{GetLocaleInfoW, LOCALE_SISO639LANGNAME};
    use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayout;
    unsafe {
        let layout = GetKeyboardLayout(GetWindowThreadProcessId(hwnd, None));
        let lang = layout.0 as usize as u32 & 0xFFFF;
        let mut b = [0u16; 16];
        GetLocaleInfoW(lang, LOCALE_SISO639LANGNAME, Some(&mut b));
        crate::utils::from_wide(&b).to_uppercase()
    }
}

// ------------------------------------------------------------------------------------- power

pub fn lock() {
    unsafe {
        let _ = LockWorkStation();
    }
}

pub fn sleep() {
    unsafe {
        let _ = SetSuspendState(false, false, false);
    }
}

// ------------------------------------------------------------------------------------ memory

/// Private working set, total working set and private bytes of this process.
pub fn memory() -> (u64, u64, u64) {
    use windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
    };
    use windows::Win32::System::Threading::GetCurrentProcess;
    unsafe {
        let mut m =
            PROCESS_MEMORY_COUNTERS_EX2 { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
        let _ = GetProcessMemoryInfo(GetCurrentProcess(), &mut m as *mut _ as *mut PROCESS_MEMORY_COUNTERS, m.cb);
        (m.PrivateWorkingSetSize as u64, m.WorkingSetSize as u64, m.PrivateUsage as u64)
    }
}

// --------------------------------------------------------------------------------- autostart

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

pub fn set_autostart(on: bool) -> Result<(), String> {
    unsafe {
        if on {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let cmd = hstr(format!("\"{}\" --autostart", exe.display()));
            let bytes = (cmd.len() as u32 + 1) * 2;
            RegSetKeyValueW(HKEY_CURRENT_USER, RUN, w!("Meniscus"), REG_SZ.0, Some(cmd.as_ptr() as _), bytes)
                .ok()
                .map_err(|e| e.message())
        } else {
            let r = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("Meniscus"));
            if r == ERROR_SUCCESS || r == ERROR_FILE_NOT_FOUND { Ok(()) } else { Err(r.to_hresult().message()) }
        }
    }
}

// ---------------------------------------------------------------------------- end of the session

/// Edition the way people call it: Home, Pro, Enterprise…
pub fn edition() -> String {
    unsafe {
        let mut b = [0u16; 64];
        let mut n = size_of_val(&b) as u32;
        let key = w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
        let _ = RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key,
            w!("EditionID"),
            RRF_RT_REG_SZ,
            None,
            Some(b.as_mut_ptr() as _),
            Some(&mut n),
        );
        match crate::utils::from_wide(&b).as_str() {
            "Core" | "CoreSingleLanguage" | "CoreCountrySpecific" => "Home".into(),
            "Professional" => "Pro".into(),
            s => s.to_owned(),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub enum End {
    SignOut,
    Restart,
    ShutDown,
}

/// Ends the session the documented way. Programs with unsaved work may still object.
pub fn end_session(how: End) -> Result<(), String> {
    use windows::Win32::Security::*;
    use windows::Win32::System::Shutdown::*;
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        if !matches!(how, End::SignOut) {
            let mut t = HANDLE::default();
            OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut t)
                .map_err(|e| e.message())?;
            let mut p = TOKEN_PRIVILEGES { PrivilegeCount: 1, ..Default::default() };
            p.Privileges[0].Attributes = SE_PRIVILEGE_ENABLED;
            let _ = LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut p.Privileges[0].Luid);
            let _ = AdjustTokenPrivileges(t, false, Some(&p), 0, None, None);
            let _ = CloseHandle(t);
        }
        let flags = match how {
            End::SignOut => EWX_LOGOFF,
            End::Restart => EWX_REBOOT,
            End::ShutDown => EWX_POWEROFF | EWX_HYBRID_SHUTDOWN,
        };
        ExitWindowsEx(flags, SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_FLAG_PLANNED).map_err(|e| e.message())
    }
}
