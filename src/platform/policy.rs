//! Choosing the default audio device. The only place in Meniscus that knows `IPolicyConfig`.
//!
//! Windows has no documented call for this. The COM class below is the one its own sound settings use.
//! Interface id and the order of the methods have been the same from Windows 7 to 11, but nothing
//! promises that. So nothing here is trusted:
//!
//! * the object has to answer for exactly this interface id, otherwise nothing is called,
//! * the result is read back through the documented API before anybody calls it a success,
//! * every failure ends in an error the caller answers with the sound settings of Windows.
//!
//! Should a future Windows drop it, this file is all that has to change.

use super::audio::{Flow, default_id};
use crate::utils::hstr;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, PCWSTR, interface};

// SAFETY of the declaration: only `set_default_endpoint` is ever called. The methods before it are here for
// their place in the table, which is why they carry no parameters.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    unsafe fn get_mix_format(&self) -> HRESULT;
    unsafe fn get_device_format(&self) -> HRESULT;
    unsafe fn reset_device_format(&self) -> HRESULT;
    unsafe fn set_device_format(&self) -> HRESULT;
    unsafe fn get_processing_period(&self) -> HRESULT;
    unsafe fn set_processing_period(&self) -> HRESULT;
    unsafe fn get_share_mode(&self) -> HRESULT;
    unsafe fn set_share_mode(&self) -> HRESULT;
    unsafe fn get_property_value(&self) -> HRESULT;
    unsafe fn set_property_value(&self) -> HRESULT;
    unsafe fn set_default_endpoint(&self, id: PCWSTR, role: i32) -> HRESULT;
    unsafe fn set_endpoint_visibility(&self) -> HRESULT;
}

const POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

#[derive(Debug, PartialEq)]
pub enum Refusal {
    /// This version of Windows does not have the object or the interface.
    Unavailable(String),
    /// The call failed.
    Failed(String),
    /// The call succeeded, but Windows still uses another device.
    Ignored(String),
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unavailable(e) => write!(f, "not available in this version of Windows ({e})"),
            Self::Failed(e) => write!(f, "Windows refused it ({e})"),
            Self::Ignored(now) => write!(f, "Windows stayed with {now}"),
        }
    }
}

fn object() -> Result<IPolicyConfig, Refusal> {
    unsafe { CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL) }.map_err(|e| Refusal::Unavailable(e.message()))
}

/// Makes a device the default one of its direction, for all three roles.
pub fn set_default(flow: Flow, id: &str) -> Result<(), Refusal> {
    let p = object()?;
    let wide = hstr(id);
    for role in [eConsole, eMultimedia, eCommunications] {
        unsafe { p.set_default_endpoint(PCWSTR(wide.as_ptr()), role.0) }
            .ok()
            .map_err(|e| Refusal::Failed(format!("role {}: {}", role.0, e.message())))?;
    }
    let now = default_id(flow).map_err(|e| Refusal::Failed(e.message()))?;
    if now == id { Ok(()) } else { Err(Refusal::Ignored(now)) }
}

#[cfg(test)]
mod tests {
    use super::super::audio::{devices_of, enumerator};
    use super::*;

    /// Talks to the real audio service, so it only runs on request. Selecting the device that is in use
    /// already changes nothing.
    #[test]
    #[ignore]
    fn the_default_device_can_be_selected() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        for flow in [Flow::Output, Flow::Input] {
            match default_id(flow) {
                Ok(id) => assert_eq!(set_default(flow, &id), Ok(()), "{flow:?}"),
                Err(_) => println!("{flow:?}: no device"),
            }
        }
        assert!(matches!(set_default(Flow::Output, "{0.0.0.00000000}.{nonsense}"), Err(Refusal::Failed(_))));
    }

    /// Moves only the communications role, only while no program records, and moves it back at once.
    #[test]
    #[ignore]
    fn another_device_can_be_selected() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let e = enumerator().unwrap();
            // Voice calls follow the communications role, so any program that records keeps its peace.
            let mic = e
                .GetDefaultAudioEndpoint(eCapture, eCommunications)
                .and_then(|d| d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None));
            let calls = mic.and_then(|m| m.GetSessionEnumerator()).map_or(0, |l| {
                let active = |i| l.GetSession(i).and_then(|s| s.GetState()).is_ok_and(|s| s == AudioSessionStateActive);
                (0..l.GetCount().unwrap_or(0)).filter(|i| active(*i)).count()
            });
            if calls > 0 {
                println!("{calls} programs record, nothing was tried");
                return;
            }
            let p = object().unwrap();
            for flow in [Flow::Output, Flow::Input] {
                let current = || super::super::audio::default_for(flow, eCommunications);
                let Ok(before) = current() else { continue };
                let set = |id: &str| p.set_default_endpoint(PCWSTR(hstr(id).as_ptr()), eCommunications.0).ok();
                let others: Vec<String> =
                    devices_of(&e, flow).unwrap().into_iter().map(|d| d.id).filter(|i| *i != before).collect();
                println!("{flow:?}: {} other devices", others.len());
                for id in others {
                    set(&id).unwrap();
                    let now = current();
                    set(&before).unwrap();
                    assert_eq!(now.unwrap(), id);
                    assert_eq!(current().unwrap(), before);
                }
            }
        }
    }
}
