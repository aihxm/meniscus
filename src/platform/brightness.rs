//! Brightness of every display that lets itself be dimmed.
//!
//! * External monitors answer over the video cable (DDC/CI). The high-level monitor configuration of
//!   Windows is asked first, then the plain control code 10h, which some monitors understand although
//!   they describe themselves badly.
//! * Built-in panels belong to the graphics driver: WMI first, then the older device interface that
//!   does not depend on the WMI service.
//!
//! A value counts as set when the display confirms it. Displays without any of these are listed with
//! the reason, so that nobody has to guess why there is no slider.

use crate::platform::window::monitors;
use crate::platform::worker::{Message, Worker, post};
use std::sync::Mutex;
use std::time::Duration;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoSetProxyBlanket, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
    RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::System::Wmi::*;
use windows::core::{BSTR, HSTRING, PCWSTR, Result, h, w};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// High-level monitor configuration over DDC/CI.
    Monitor,
    /// Control code 10h over DDC/CI.
    Vcp,
    Wmi,
    Panel,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Display {
    /// Handle of the monitor, valid until the next change of displays.
    pub monitor: isize,
    pub name: String,
    pub built_in: bool,
    /// 0 to 1, or `None` when it cannot be controlled.
    pub level: Option<f32>,
    pub method: Option<Method>,
}

// ------------------------------------------------------------------------------- who is there

/// Name, path and kind of the monitor behind a GDI device such as `\\.\DISPLAY1`.
fn described() -> Vec<(String, String, String, bool)> {
    let mut out = Vec::new();
    unsafe {
        let (mut np, mut nm) = (0, 0);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm) != ERROR_SUCCESS {
            return out;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None)
            != ERROR_SUCCESS
        {
            return out;
        }
        let text = |s: &[u16]| String::from_utf16_lossy(&s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())]);
        for p in paths.iter().take(np as usize) {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            source.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of_val(&source) as u32,
                adapterId: p.sourceInfo.adapterId,
                id: p.sourceInfo.id,
            };
            let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            target.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                size: size_of_val(&target) as u32,
                adapterId: p.targetInfo.adapterId,
                id: p.targetInfo.id,
            };
            if DisplayConfigGetDeviceInfo(&mut source.header) != 0
                || DisplayConfigGetDeviceInfo(&mut target.header) != 0
            {
                continue;
            }
            let inside = [
                DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
                DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS,
                DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED,
                DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED,
            ]
            .contains(&target.outputTechnology);
            out.push((
                text(&source.viewGdiDeviceName),
                text(&target.monitorFriendlyDeviceName),
                text(&target.monitorDevicePath),
                inside,
            ));
        }
    }
    out
}

/// All displays, the primary one first. Asks each of them, which takes some ten milliseconds.
pub fn query() -> Vec<Display> {
    let known = described();
    let monitors = monitors();
    let many = monitors.len() > 1;
    let mut out = Vec::new();
    for (i, m) in monitors.iter().enumerate() {
        let info = known.iter().find(|k| k.0 == m.name);
        let built_in = info.is_some_and(|k| k.3);
        let mut name = info.map(|k| k.1.clone()).unwrap_or_default();
        if name.is_empty() {
            name = if built_in {
                "Built-in display".into()
            } else if many {
                format!("Display {}", i + 1)
            } else {
                "Display".into()
            };
        }
        let path = info.map(|k| k.2.clone()).unwrap_or_default();
        let found = read(m.handle, built_in, &path);
        out.push(Display { monitor: m.handle, name, built_in, level: found.map(|f| f.1), method: found.map(|f| f.0) });
    }
    out
}

fn read(monitor: isize, built_in: bool, path: &str) -> Option<(Method, f32)> {
    if built_in {
        return wmi(path, None).map(|v| (Method::Wmi, v)).or_else(|| panel(None).map(|v| (Method::Panel, v)));
    }
    let p = Physical::open(monitor)?;
    [Method::Monitor, Method::Vcp].into_iter().find_map(|m| p.get(m).map(|(v, _, _)| (m, v)))
}

// ------------------------------------------------------------------------------------ setting

/// Newest wish per monitor. DDC/CI needs tens of milliseconds per write, so only the last one counts.
static WANTED: Mutex<Vec<(isize, f32)>> = Mutex::new(Vec::new());

pub fn request(worker: &Worker, monitor: isize, level: f32) {
    let mut w = WANTED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(e) = w.iter_mut().find(|e| e.0 == monitor) {
        e.1 = level;
        return;
    }
    w.push((monitor, level));
    drop(w);
    worker.call(move || {
        let wish = || {
            let mut w = WANTED.lock().unwrap_or_else(|e| e.into_inner());
            w.iter().position(|e| e.0 == monitor).map(|i| w.remove(i).1)
        };
        let Some(level) = wish() else { return };
        let result = set(monitor, level.clamp(0.0, 1.0));
        // While the slider still moves the next wish follows at once.
        if WANTED.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|e| e.0 == monitor) {
            return;
        }
        match result {
            Ok(now) => post(Message::BrightnessSet(monitor, now)),
            Err(e) => {
                crate::utils::log::warn(format!("brightness: {e}"));
                post(Message::Failed("The brightness could not be changed".into(), e));
                post(Message::Displays(query()));
            }
        }
    });
}

/// Sets and reads back. Returns what the display really shows now.
pub fn set(monitor: isize, level: f32) -> std::result::Result<f32, String> {
    let name = monitors().into_iter().find(|m| m.handle == monitor).ok_or("This display is no longer connected.")?.name;
    let known = described();
    if let Some(k) = known.iter().find(|k| k.0 == name && k.3) {
        return wmi(&k.2, Some(level))
            .or_else(|| panel(Some(level)))
            .ok_or("The built-in display did not accept the value.".into());
    }
    let p = Physical::open(monitor).ok_or("The display does not answer.")?;
    for m in [Method::Monitor, Method::Vcp] {
        if let Some((_, lo, hi)) = p.get(m) {
            let step = lo + (level * (hi - lo) as f32).round() as u32;
            p.put(m, step);
            // The monitor needs a moment before it tells the truth about itself.
            for wait in [40, 60, 120] {
                std::thread::sleep(Duration::from_millis(wait));
                if let Some((now, ..)) = p.get(m)
                    && (now - level).abs() <= 1.5 / (hi - lo) as f32
                {
                    return Ok(now);
                }
            }
            return p.get(m).map(|g| g.0).ok_or("The display stopped answering.".into());
        }
    }
    Err("The display has switched its remote control (DDC/CI) off.".into())
}

// ------------------------------------------------------------------------------------- DDC/CI

struct Physical(Vec<PHYSICAL_MONITOR>);

impl Physical {
    fn open(monitor: isize) -> Option<Self> {
        unsafe {
            let h = HMONITOR(monitor as _);
            let mut n = 0;
            GetNumberOfPhysicalMonitorsFromHMONITOR(h, &mut n).ok()?;
            let mut v = vec![PHYSICAL_MONITOR::default(); n as usize];
            GetPhysicalMonitorsFromHMONITOR(h, &mut v).ok()?;
            Some(Self(v))
        }
    }

    fn handles(&self) -> impl Iterator<Item = HANDLE> {
        self.0.iter().map(|m| unsafe { std::ptr::addr_of!(m.hPhysicalMonitor).read_unaligned() })
    }

    /// Share, lowest and highest value.
    fn get(&self, method: Method) -> Option<(f32, u32, u32)> {
        self.handles().find_map(|h| unsafe {
            let (mut lo, mut now, mut hi) = (0, 0, 0);
            let read = match method {
                Method::Monitor => GetMonitorBrightness(h, &mut lo, &mut now, &mut hi),
                _ => GetVCPFeatureAndVCPFeatureReply(h, 0x10, None, &mut now, Some(&mut hi)),
            };
            (read != 0 && hi > lo).then(|| (now.clamp(lo, hi).saturating_sub(lo) as f32 / (hi - lo) as f32, lo, hi))
        })
    }

    fn put(&self, method: Method, value: u32) {
        for h in self.handles() {
            unsafe {
                match method {
                    Method::Monitor => SetMonitorBrightness(h, value),
                    _ => SetVCPFeature(h, 0x10, value),
                };
            }
        }
    }
}

impl Drop for Physical {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyPhysicalMonitors(&self.0);
        }
    }
}

// ----------------------------------------------------------------------------- built-in panel

/// Sets the panel when a level is given, and returns what it shows.
fn panel(set: Option<f32>) -> Option<f32> {
    const QUERY: u32 = 0x0023_0498;
    const SET: u32 = 0x0023_049C;
    unsafe {
        let access = GENERIC_READ.0 | GENERIC_WRITE.0;
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        let h = CreateFileW(w!("\\\\.\\LCD"), access, share, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None)
            .ok()?;
        let mut ok = true;
        if let Some(v) = set {
            let pct = (v * 100.0).round() as u8;
            // Policy 3 means on mains and on battery.
            ok = DeviceIoControl(h, SET, Some([3u8, pct, pct].as_ptr() as _), 3, None, 0, None, None).is_ok();
        }
        let (mut v, mut n) = ([0u8; 3], 0);
        ok &= DeviceIoControl(h, QUERY, None, 0, Some(v.as_mut_ptr() as _), 3, Some(&mut n), None).is_ok();
        let _ = CloseHandle(h);
        (ok && n == 3).then_some(v[1] as f32 / 100.0)
    }
}

fn service() -> Result<IWbemServices> {
    unsafe {
        let l: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
        let s =
            l.ConnectServer(&BSTR::from("root\\wmi"), &BSTR::new(), &BSTR::new(), &BSTR::new(), 0, &BSTR::new(), None)?;
        CoSetProxyBlanket(
            &s,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )?;
        Ok(s)
    }
}

/// The instance of a monitor class that belongs to a device path.
fn instance(s: &IWbemServices, class: &str, path: &str) -> Result<Option<IWbemClassObject>> {
    unsafe {
        let flags = WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY;
        let all = s.ExecQuery(&BSTR::from("WQL"), &BSTR::from(format!("SELECT * FROM {class}")), flags, None)?;
        let wanted = plain(path);
        loop {
            let (mut one, mut n) = ([None], 0);
            all.Next(3000, &mut one, &mut n).ok()?;
            let Some(o) = one[0].take().filter(|_| n == 1) else { return Ok(None) };
            let mut v = VARIANT::default();
            o.Get(w!("InstanceName"), 0, &mut v, None, None)?;
            let name = BSTR::try_from(&v).map(|b| b.to_string()).unwrap_or_default();
            if plain(&name).starts_with(&wanted) {
                return Ok(Some(o));
            }
        }
    }
}

/// `\\?\DISPLAY#ABC1234#5&1&0&UID1#{…}` and `DISPLAY\ABC1234\5&1&0&UID1_0` mean the same monitor.
fn plain(path: &str) -> String {
    let s = path.trim_start_matches("\\\\?\\").replace('#', "\\").to_ascii_uppercase();
    s.split("\\{").next().unwrap_or_default().to_owned()
}

/// The documented classes `WmiMonitorBrightness` and `WmiMonitorBrightnessMethods`.
fn wmi(path: &str, set: Option<f32>) -> Option<f32> {
    let run = || -> Result<Option<f32>> {
        let s = service()?;
        if let Some(v) = set {
            let Some(o) = instance(&s, "WmiMonitorBrightnessMethods", path)? else { return Ok(None) };
            unsafe {
                let mut place = VARIANT::default();
                o.Get(w!("__PATH"), 0, &mut place, None, None)?;
                let mut class = None;
                s.GetObject(
                    &BSTR::from("WmiMonitorBrightnessMethods"),
                    WBEM_GENERIC_FLAG_TYPE(0),
                    None,
                    Some(&mut class),
                    None,
                )?;
                let (mut input, mut output) = (None, None);
                let name: &HSTRING = h!("WmiSetBrightness");
                if let Some(c) = &class {
                    c.GetMethod(PCWSTR(name.as_ptr()), 0, &mut input, &mut output)?;
                }
                let Some(args) = input.map(|i| i.SpawnInstance(0)).transpose()? else { return Ok(None) };
                args.Put(w!("Timeout"), 0, &VARIANT::from(0i32), 0)?;
                args.Put(w!("Brightness"), 0, &VARIANT::from((v * 100.0).round() as i32), 0)?;
                s.ExecMethod(
                    &BSTR::try_from(&place)?,
                    &BSTR::from("WmiSetBrightness"),
                    WBEM_GENERIC_FLAG_TYPE(0),
                    None,
                    &args,
                    None,
                    None,
                )?;
            }
        }
        let Some(o) = instance(&s, "WmiMonitorBrightness", path)? else { return Ok(None) };
        let mut v = VARIANT::default();
        unsafe { o.Get(w!("CurrentBrightness"), 0, &mut v, None, None)? };
        Ok(i32::try_from(&v).ok().map(|v| v as f32 / 100.0))
    };
    run().ok().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

    #[test]
    fn both_spellings_of_a_monitor_match() {
        let path = "\\\\?\\DISPLAY#LGD0555#4&2f7ad0c&0&UID8388688#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}";
        assert!(plain("DISPLAY\\LGD0555\\4&2f7ad0c&0&UID8388688_0").starts_with(&plain(path)));
        assert!(!plain("DISPLAY\\LGD0556\\4&2f7ad0c&0&UID8388688_0").starts_with(&plain(path)));
    }

    /// Dims every display by five steps of a hundred for a blink, through each way it understands.
    #[test]
    #[ignore]
    fn displays_confirm_what_they_are_told() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        for d in query() {
            println!("{} built in {} level {:?} by {:?}", d.name, d.built_in, d.level, d.method);
            let Some(before) = d.level else { continue };
            let other = if before > 0.5 { before - 0.05 } else { before + 0.05 };
            let t = std::time::Instant::now();
            let now = set(d.monitor, other);
            println!("  asked for {other:.2}, confirmed {now:?} after {:?}", t.elapsed());
            let back = set(d.monitor, before);
            assert!((now.unwrap() - other).abs() < 0.02 && (back.unwrap() - before).abs() < 0.02);
            if let Some(p) = Physical::open(d.monitor) {
                println!("  by control code: {:?}", p.get(Method::Vcp));
            }
        }
        assert!(set(1, 0.5).is_err());
    }

    /// The way to a built-in panel can only be checked as far as the search on a desktop computer.
    #[test]
    #[ignore]
    fn wmi_finds_the_monitor() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let s = service().unwrap();
        for k in described() {
            println!(
                "{}: in WMI {:?}, brightness {:?}",
                k.1,
                instance(&s, "WmiMonitorID", &k.2).map(|o| o.is_some()),
                wmi(&k.2, None)
            );
            assert!(instance(&s, "WmiMonitorID", &k.2).unwrap().is_some());
        }
    }
}
