//! Wi-Fi and Bluetooth radios, and the current network connection.

use crate::platform::worker::{Message, post};
use std::sync::Mutex;
use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
use windows::Foundation::TypedEventHandler;
use windows::Networking::Connectivity::{
    NetworkConnectivityLevel, NetworkInformation, NetworkStatusChangedEventHandler,
};
use windows::core::Result;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Link {
    #[default]
    None,
    Wifi,
    Wired,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    /// `None` when the machine has no such radio.
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    pub link: Link,
    pub network: String,
    /// 0 to 4.
    pub bars: u8,
    pub online: bool,
}

static WATCHED: Mutex<Option<Vec<Radio>>> = Mutex::new(None);

fn radios() -> Result<Vec<Radio>> {
    let mut w = WATCHED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(v) = w.as_ref() {
        return Ok(v.clone());
    }
    let _ = Radio::RequestAccessAsync()?.join()?;
    let list: Vec<Radio> = Radio::GetRadiosAsync()?.join()?.into_iter().collect();
    for r in &list {
        r.StateChanged(&TypedEventHandler::new(|_, _| {
            post(Message::RadiosChanged);
            Ok(())
        }))?;
    }
    NetworkInformation::NetworkStatusChanged(&NetworkStatusChangedEventHandler::new(|_| {
        post(Message::RadiosChanged);
        Ok(())
    }))?;
    *w = Some(list.clone());
    Ok(list)
}

pub fn query() -> State {
    let mut st = State::default();
    for r in radios().unwrap_or_default() {
        let on = r.State().is_ok_and(|s| s == RadioState::On);
        match r.Kind() {
            Ok(RadioKind::WiFi) => st.wifi = Some(on),
            Ok(RadioKind::Bluetooth) => st.bluetooth = Some(on),
            _ => {}
        }
    }
    let _ = (|| -> Result<()> {
        let p = NetworkInformation::GetInternetConnectionProfile()?;
        st.network = p.ProfileName()?.to_string();
        st.online = p.GetNetworkConnectivityLevel()? == NetworkConnectivityLevel::InternetAccess;
        if p.IsWlanConnectionProfile()? {
            st.link = Link::Wifi;
            st.bars = p.GetSignalBars().and_then(|b| b.Value()).unwrap_or(4);
        } else {
            st.link = Link::Wired;
        }
        Ok(())
    })();
    st
}

/// Switches a radio. `wifi` selects which one.
pub fn set(wifi: bool, on: bool) -> std::result::Result<(), String> {
    let kind = if wifi { RadioKind::WiFi } else { RadioKind::Bluetooth };
    for r in radios().map_err(|e| e.message())? {
        if r.Kind().is_ok_and(|k| k == kind) {
            let want = if on { RadioState::On } else { RadioState::Off };
            let status = r.SetStateAsync(want).and_then(|a| a.join()).map_err(|e| e.message())?;
            return if status == RadioAccessStatus::Allowed {
                Ok(())
            } else {
                Err("Windows did not allow apps to switch this radio.".into())
            };
        }
    }
    Err("This computer has no such radio.".into())
}

pub fn shutdown() {
    *WATCHED.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Asks Windows to set each radio to the state it already has: proves the permission without
    /// cutting a connection.
    #[test]
    #[ignore]
    fn radios_may_be_switched() {
        let st = query();
        println!("{st:?}");
        for (wifi, on) in [(true, st.wifi), (false, st.bluetooth)] {
            if let Some(on) = on {
                assert_eq!(set(wifi, on), Ok(()));
            }
        }
    }
}
