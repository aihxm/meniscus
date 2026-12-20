//! Wi-Fi networks through the documented Native Wi-Fi API: look, connect, disconnect, forget.
//!
//! Passwords travel one way. One that the user types goes into a profile that Windows encrypts and
//! keeps for this user alone, and is wiped here right afterwards. Stored ones are never read back.
//!
//! Since Windows 11 24H2 the list of networks counts as a hint at the location of the computer, so
//! Windows answers "access denied" until the user allows location for desktop programs.

use crate::platform::worker::{Message, post};
use crate::utils::{hstr, log};
use std::sync::Mutex;
use std::sync::atomic::{AtomicIsize, Ordering};
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::WiFi::*;
use windows::Win32::System::LibraryLoader::LoadLibraryW;
use windows::core::{GUID, PCWSTR, w};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Security {
    #[default]
    Open,
    /// Encrypted without a password ("Enhanced Open").
    Owe,
    Wep,
    Wpa,
    Wpa2,
    Wpa3,
    /// Signs in with an account or certificate. Windows has its own dialogue for that.
    Enterprise,
    Unknown,
}

impl Security {
    fn of(secured: bool, auth: DOT11_AUTH_ALGORITHM) -> Self {
        match auth {
            DOT11_AUTH_ALGO_WPA_PSK => Self::Wpa,
            DOT11_AUTH_ALGO_RSNA_PSK => Self::Wpa2,
            DOT11_AUTH_ALGO_WPA3_SAE => Self::Wpa3,
            DOT11_AUTH_ALGO_OWE => Self::Owe,
            DOT11_AUTH_ALGO_WPA | DOT11_AUTH_ALGO_RSNA | DOT11_AUTH_ALGO_WPA3 | DOT11_AUTH_ALGO_WPA3_ENT => {
                Self::Enterprise
            }
            _ if !secured => Self::Open,
            DOT11_AUTH_ALGO_80211_OPEN | DOT11_AUTH_ALGO_80211_SHARED_KEY => Self::Wep,
            _ => Self::Unknown,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::Owe => "Enhanced Open",
            Self::Wep => "WEP",
            Self::Wpa => "WPA",
            Self::Wpa2 => "WPA2",
            Self::Wpa3 => "WPA3",
            Self::Enterprise => "Enterprise",
            Self::Unknown => "Secured",
        }
    }

    pub fn encrypted(self) -> bool {
        !matches!(self, Self::Open | Self::Owe)
    }

    /// Meniscus can make a profile for it. The others are left to Windows.
    pub fn supported(self) -> bool {
        !matches!(self, Self::Wep | Self::Enterprise | Self::Unknown)
    }

    pub fn wants_password(self) -> bool {
        matches!(self, Self::Wpa | Self::Wpa2 | Self::Wpa3)
    }

    /// Why a password cannot be right, before anything is sent.
    pub fn refuses(self, password: &str) -> Option<&'static str> {
        let hex = password.len() == 64 && password.bytes().all(|b| b.is_ascii_hexdigit());
        match self {
            Self::Wpa | Self::Wpa2 if hex => None,
            Self::Wpa | Self::Wpa2 if !(8..=63).contains(&password.len()) => {
                Some("This password has 8 to 63 characters")
            }
            Self::Wpa3 if password.is_empty() => Some("Type the password"),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Network {
    /// The name as the access point sends it. Not always text.
    pub ssid: Vec<u8>,
    pub name: String,
    /// 0 to 100.
    pub signal: u8,
    pub security: Security,
    /// Profile Windows keeps for it. Empty when there is none.
    pub profile: String,
    pub connected: bool,
    /// Why Windows would refuse it.
    pub refused: Option<String>,
}

impl Network {
    /// 1 to 4.
    pub fn bars(&self) -> u8 {
        (self.signal as u32 * 4 / 100 + 1).min(4) as u8
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Access {
    /// No adapter, or the service is off as on many desktop computers.
    #[default]
    Missing,
    RadioOff,
    /// Windows hides the list until location access is on.
    Denied,
    Ready,
    Failed(String),
}

/// What a request came to.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Connected(String),
    /// Name, reason in words, and whether the password seems to be wrong.
    Failed(String, String, bool),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub access: Access,
    pub adapter: String,
    /// The connected one first, then known ones, then by signal.
    pub networks: Vec<Network>,
    /// Mbit/s down and up.
    pub speed: Option<(u32, u32)>,
    pub scanning: bool,
    /// Network that is being connected right now.
    pub joining: Option<String>,
    pub failed: Option<(String, String)>,
}

/// Text that is wiped from memory when it is no longer needed.
#[derive(Default)]
pub struct Secret(String);

impl Secret {
    pub fn push(&mut self, c: char) {
        // Growing would leave a copy behind at the old place.
        if self.0.capacity() < 256 {
            self.0.reserve_exact(256);
        }
        if self.0.len() + c.len_utf8() <= 256 {
            self.0.push(c);
        }
    }
    pub fn pop(&mut self) {
        self.0.pop();
    }
    pub fn text(&self) -> &str {
        &self.0
    }
    pub fn count(&self) -> usize {
        self.0.chars().count()
    }
    pub fn clear(&mut self) {
        wipe(&mut self.0);
    }
    pub fn take(&mut self) -> Self {
        std::mem::take(self)
    }
}

impl Clone for Secret {
    fn clone(&self) -> Self {
        let mut s = Self::default();
        self.0.chars().for_each(|c| s.push(c));
        s
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("(hidden)")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.clear();
    }
}

fn wipe(s: &mut String) {
    unsafe {
        let v = s.as_mut_vec();
        for i in 0..v.capacity() {
            std::ptr::write_volatile(v.as_mut_ptr().add(i), 0);
        }
    }
    s.clear();
}

fn wide(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())])
}

fn ssid_bytes(s: &DOT11_SSID) -> Vec<u8> {
    s.ucSSID[..(s.uSSIDLength as usize).min(32)].to_vec()
}

// The `windows` crate declares the buffer as read-only, but this function fills it.
windows::core::link!("wlanapi.dll" "system" fn WlanReasonCodeToString(code: u32, size: u32, text: *mut u16, reserved: *const std::ffi::c_void) -> u32);

fn reason(code: u32) -> String {
    let mut b = [0u16; 512];
    unsafe { WlanReasonCodeToString(code, b.len() as u32, b.as_mut_ptr(), std::ptr::null()) };
    let text = wide(&b);
    if text.is_empty() { format!("Windows gave the reason {code:#x}") } else { text }
}

fn message(code: u32) -> String {
    windows::core::Error::from(WIN32_ERROR(code)).message()
}

// ------------------------------------------------------------------------------- connection

/// Handle of the Wi-Fi service, opened on first use and kept for its notifications.
static HANDLE_: AtomicIsize = AtomicIsize::new(0);
/// Profile that was made for the attempt under way. A wrong password must not stay behind.
static FRESH: Mutex<Option<(GUID, String)>> = Mutex::new(None);

fn handle() -> Result<HANDLE, Access> {
    let h = HANDLE_.load(Ordering::Acquire);
    if h != 0 {
        return Ok(HANDLE(h as _));
    }
    unsafe {
        // The library is loaded late, so that computers without Wi-Fi never pay for it.
        if LoadLibraryW(w!("wlanapi.dll")).is_err() {
            return Err(Access::Missing);
        }
        let (mut version, mut h) = (0, HANDLE::default());
        match WIN32_ERROR(WlanOpenHandle(2, None, &mut version, &mut h)) {
            ERROR_SUCCESS => {}
            ERROR_SERVICE_NOT_ACTIVE => return Err(Access::Missing),
            e => return Err(Access::Failed(message(e.0))),
        }
        WlanRegisterNotification(
            h,
            WLAN_NOTIFICATION_SOURCE_ACM | WLAN_NOTIFICATION_SOURCE_MSM,
            true,
            Some(notified),
            None,
            None,
            None,
        );
        HANDLE_.store(h.0 as isize, Ordering::Release);
        Ok(h)
    }
}

pub fn shutdown() {
    let h = HANDLE_.swap(0, Ordering::AcqRel);
    if h != 0 {
        unsafe { WlanCloseHandle(HANDLE(h as _), None) };
    }
}

/// Runs on a thread of the service.
unsafe extern "system" fn notified(d: *mut L2_NOTIFICATION_DATA, _: *mut std::ffi::c_void) {
    unsafe {
        let Some(d) = d.as_ref() else { return };
        if d.NotificationSource == WLAN_NOTIFICATION_SOURCE_MSM {
            const SIGNAL: i32 = wlan_notification_msm_signal_quality_change.0;
            if d.NotificationCode as i32 == SIGNAL {
                post(Message::WifiSignal);
            }
            return;
        }
        let code = WLAN_NOTIFICATION_ACM(d.NotificationCode as i32);
        let data =
            || (d.pData as *const WLAN_CONNECTION_NOTIFICATION_DATA).as_ref().filter(|_| d.dwDataSize as usize >= 532);
        if code == wlan_notification_acm_connection_complete {
            if let Some(c) = data() {
                let name = String::from_utf8_lossy(&ssid_bytes(&c.dot11Ssid)).into_owned();
                settle(c.wlanReasonCode != 0);
                post(Message::WifiOutcome(if c.wlanReasonCode == 0 {
                    Outcome::Connected(name)
                } else {
                    failure(name, c.wlanReasonCode)
                }));
            }
        } else if code == wlan_notification_acm_connection_attempt_fail {
            if let Some(c) = data() {
                let name = String::from_utf8_lossy(&ssid_bytes(&c.dot11Ssid)).into_owned();
                post(Message::WifiOutcome(failure(name, c.wlanReasonCode)));
            }
        } else if code == wlan_notification_acm_scan_complete || code == wlan_notification_acm_scan_fail {
            post(Message::WifiScanned);
        } else if [
            wlan_notification_acm_disconnected,
            wlan_notification_acm_interface_arrival,
            wlan_notification_acm_interface_removal,
            wlan_notification_acm_profile_change,
            wlan_notification_acm_scan_list_refresh,
        ]
        .contains(&code)
        {
            post(Message::WifiChanged);
        }
    }
}

fn failure(name: String, code: u32) -> Outcome {
    const KEY: [u32; 4] = [
        WLAN_REASON_CODE_MSMSEC_PSK_MISMATCH_SUSPECTED,
        WLAN_REASON_CODE_KEY_MISMATCH,
        WLAN_REASON_CODE_MSMSEC_KEY_SUCCESS_TIMEOUT,
        WLAN_REASON_CODE_MSMSEC_KEY_START_TIMEOUT,
    ];
    Outcome::Failed(name, reason(code), KEY.contains(&code))
}

/// The attempt is over. A profile that did not work is taken back.
fn settle(failed: bool) {
    let fresh = FRESH.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let (Some((adapter, profile)), true, Ok(h)) = (fresh, failed, handle()) {
        unsafe { WlanDeleteProfile(h, &adapter, &hstr(&profile), None) };
    }
}

/// The first adapter that is there. A second one is rare and stays with the settings of Windows.
fn adapter(h: HANDLE) -> Option<(GUID, String, WLAN_INTERFACE_STATE)> {
    unsafe {
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if WlanEnumInterfaces(h, None, &mut list) != 0 {
            return None;
        }
        // SAFETY: the list ends with that many items. Nothing borrowed from it is left when it is freed.
        let all = std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), (*list).dwNumberOfItems as usize);
        let best = all.iter().find(|i| i.isState == wlan_interface_state_connected).or(all.first());
        let out = best.map(|i| (i.InterfaceGuid, wide(&i.strInterfaceDescription), i.isState));
        WlanFreeMemory(list as _);
        out
    }
}

fn radio_on(h: HANDLE, adapter: &GUID) -> bool {
    unsafe {
        let (mut size, mut data) = (0, std::ptr::null_mut());
        if WlanQueryInterface(h, adapter, wlan_intf_opcode_radio_state, None, &mut size, &mut data, None) != 0 {
            return true;
        }
        // SAFETY: this is the type documented for the opcode.
        let r = &*(data as *const WLAN_RADIO_STATE);
        let n = (r.dwNumberOfPhys as usize).min(r.PhyRadioState.len());
        let on = n == 0
            || r.PhyRadioState[..n].iter().any(|p| {
                p.dot11SoftwareRadioState == dot11_radio_state_on && p.dot11HardwareRadioState == dot11_radio_state_on
            });
        WlanFreeMemory(data);
        on
    }
}

/// Mbit/s of the connection.
fn speed(h: HANDLE, adapter: &GUID) -> Option<(u32, u32)> {
    unsafe {
        let (mut size, mut data) = (0, std::ptr::null_mut());
        if WlanQueryInterface(h, adapter, wlan_intf_opcode_current_connection, None, &mut size, &mut data, None) != 0 {
            return None;
        }
        let a = &(*(data as *const WLAN_CONNECTION_ATTRIBUTES)).wlanAssociationAttributes;
        let out = (a.ulRxRate / 1000, a.ulTxRate / 1000);
        WlanFreeMemory(data);
        Some(out)
    }
}

/// Everything Windows knows right now. Does not start a search of its own.
pub fn query() -> State {
    let mut st = State::default();
    let h = match handle() {
        Ok(h) => h,
        Err(a) => {
            st.access = a;
            return st;
        }
    };
    let Some((guid, name, _)) = adapter(h) else { return st };
    st.adapter = name;
    if !radio_on(h, &guid) {
        st.access = Access::RadioOff;
        return st;
    }
    match networks(h, &guid) {
        Ok(l) => {
            st.networks = l;
            st.access = Access::Ready;
            st.speed = st.networks.iter().any(|n| n.connected).then(|| speed(h, &guid)).flatten();
        }
        Err(ERROR_ACCESS_DENIED) => st.access = Access::Denied,
        Err(e) => st.access = Access::Failed(message(e.0)),
    }
    st
}

fn networks(h: HANDLE, adapter: &GUID) -> Result<Vec<Network>, WIN32_ERROR> {
    unsafe {
        let mut list: *mut WLAN_AVAILABLE_NETWORK_LIST = std::ptr::null_mut();
        let e = WIN32_ERROR(WlanGetAvailableNetworkList(h, adapter, 0, None, &mut list));
        if e != ERROR_SUCCESS {
            return Err(e);
        }
        // SAFETY: as in `adapter`.
        let all = std::slice::from_raw_parts((*list).Network.as_ptr(), (*list).dwNumberOfItems as usize);
        let found = all.iter().map(|n| Network {
            ssid: ssid_bytes(&n.dot11Ssid),
            name: String::from_utf8_lossy(&ssid_bytes(&n.dot11Ssid)).into_owned(),
            signal: n.wlanSignalQuality.min(100) as u8,
            security: Security::of(n.bSecurityEnabled.as_bool(), n.dot11DefaultAuthAlgorithm),
            profile: wide(&n.strProfileName),
            connected: n.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
            refused: (!n.bNetworkConnectable.as_bool()).then(|| reason(n.wlanNotConnectableReason)),
        });
        let out = tidy(found.collect());
        WlanFreeMemory(list as _);
        Ok(out)
    }
}

/// One entry per network: Windows lists a network with a profile twice. Hidden ones have no name.
fn tidy(found: Vec<Network>) -> Vec<Network> {
    let mut out: Vec<Network> = Vec::new();
    for n in found.into_iter().filter(|n| !n.name.trim_matches('\0').is_empty()) {
        match out.iter_mut().find(|o| o.ssid == n.ssid && o.security == n.security) {
            Some(o) => {
                o.connected |= n.connected;
                o.signal = o.signal.max(n.signal);
                if o.profile.is_empty() {
                    o.profile = n.profile;
                }
                if n.refused.is_none() {
                    o.refused = None;
                }
            }
            None => out.push(n),
        }
    }
    out.sort_by_key(|n| (!n.connected, n.profile.is_empty(), std::cmp::Reverse(n.signal), n.name.to_lowercase()));
    out.truncate(40);
    out
}

/// Asks the adapter to look around. `WifiScanned` follows within about four seconds.
pub fn scan() {
    if let Ok(h) = handle()
        && let Some((guid, ..)) = adapter(h)
        && unsafe { WlanScan(h, &guid, None, None, None) } == 0
    {
        return;
    }
    post(Message::WifiScanned);
}

pub fn disconnect() -> Result<(), String> {
    let h = handle().map_err(|a| format!("{a:?}"))?;
    let (guid, ..) = adapter(h).ok_or("There is no Wi-Fi adapter")?;
    match unsafe { WlanDisconnect(h, &guid, None) } {
        0 => Ok(()),
        e => Err(message(e)),
    }
}

/// Removes the profile with its password from Windows.
pub fn forget(profile: &str) -> Result<(), String> {
    let h = handle().map_err(|a| format!("{a:?}"))?;
    let (guid, ..) = adapter(h).ok_or("There is no Wi-Fi adapter")?;
    match unsafe { WlanDeleteProfile(h, &guid, &hstr(profile), None) } {
        0 => Ok(()),
        // Profiles for all users belong to the administrator.
        e if WIN32_ERROR(e) == ERROR_ACCESS_DENIED => {
            Err("This network was set up for everybody on this computer. The Windows settings can forget it.".into())
        }
        e => Err(message(e)),
    }
}

/// Connects. The outcome arrives as `WifiOutcome`. Without a profile a new one is made for this user.
pub fn connect(n: &Network, password: &Secret) -> Result<(), String> {
    let h = handle().map_err(|a| format!("{a:?}"))?;
    let (guid, ..) = adapter(h).ok_or("There is no Wi-Fi adapter")?;
    let mut profile = n.profile.clone();
    if profile.is_empty() || password.count() > 0 {
        if let Some(e) = n.security.refuses(password.text()) {
            return Err(e.into());
        }
        profile = n.name.clone();
        let mut xml = profile_xml(&n.ssid, &n.name, n.security, password.text());
        let mut text: Vec<u16> = xml.encode_utf16().chain([0]).collect();
        wipe(&mut xml);
        let mut why = 0;
        let e = unsafe {
            WlanSetProfile(h, &guid, WLAN_PROFILE_USER, PCWSTR(text.as_ptr()), PCWSTR::null(), true, None, &mut why)
        };
        for c in &mut text {
            unsafe { std::ptr::write_volatile(c, 0) };
        }
        if e != 0 {
            return Err(if why != 0 { reason(why) } else { message(e) });
        }
        if n.profile.is_empty() {
            *FRESH.lock().unwrap_or_else(|e| e.into_inner()) = Some((guid, profile.clone()));
        }
    }
    let name = hstr(&profile);
    let p = WLAN_CONNECTION_PARAMETERS {
        wlanConnectionMode: wlan_connection_mode_profile,
        strProfile: PCWSTR(name.as_ptr()),
        dot11BssType: dot11_BSS_type_infrastructure,
        ..Default::default()
    };
    match unsafe { WlanConnect(h, &guid, &p, None) } {
        0 => Ok(()),
        e => {
            settle(true);
            log::warn(format!("Wi-Fi: connecting failed with {e}"));
            Err(message(e))
        }
    }
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 6);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

/// The documented profile format. The name of the network is also given as bytes, because it does not
/// have to be text.
fn profile_xml(ssid: &[u8], name: &str, security: Security, password: &str) -> String {
    let (auth, cipher) = match security {
        Security::Wpa => ("WPAPSK", "TKIP"),
        Security::Wpa2 => ("WPA2PSK", "AES"),
        Security::Wpa3 => ("WPA3SAE", "AES"),
        Security::Owe => ("OWE", "AES"),
        _ => ("open", "none"),
    };
    let hex: String = ssid.iter().map(|b| format!("{b:02X}")).collect();
    let name = escape(name);
    // One allocation that is large enough, so that no shorter copy of the password stays behind.
    let mut xml = String::with_capacity(2048);
    xml.push_str(
        "<?xml version=\"1.0\"?><WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\"><name>",
    );
    xml.push_str(&name);
    xml.push_str("</name><SSIDConfig><SSID><hex>");
    xml.push_str(&hex);
    xml.push_str("</hex><name>");
    xml.push_str(&name);
    xml.push_str("</name></SSID></SSIDConfig><connectionType>ESS</connectionType><connectionMode>auto</connectionMode><MSM><security><authEncryption><authentication>");
    xml.push_str(auth);
    xml.push_str("</authentication><encryption>");
    xml.push_str(cipher);
    xml.push_str("</encryption><useOneX>false</useOneX></authEncryption>");
    if security.wants_password() {
        let key = if password.len() == 64 { "networkKey" } else { "passPhrase" };
        xml.push_str("<sharedKey><keyType>");
        xml.push_str(key);
        xml.push_str("</keyType><protected>false</protected><keyMaterial>");
        let mut p = escape(password);
        xml.push_str(&p);
        wipe(&mut p);
        xml.push_str("</keyMaterial></sharedKey>");
    }
    xml.push_str("</security></MSM></WLANProfile>");
    xml
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(name: &str, signal: u8, profile: &str, connected: bool) -> Network {
        Network {
            ssid: name.into(),
            name: name.into(),
            signal,
            security: Security::Wpa2,
            profile: profile.into(),
            connected,
            refused: None,
        }
    }

    #[test]
    fn networks_are_listed_once_and_in_a_useful_order() {
        let l = tidy(vec![
            net("Cafe", 90, "", false),
            net("", 99, "", false),
            net("Home", 40, "", false),
            net("Home", 38, "Home", true),
            net("Office", 20, "Office", false),
        ]);
        assert_eq!(l.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["Home", "Office", "Cafe"]);
        assert!(l[0].connected && l[0].profile == "Home" && l[0].signal == 40);
        assert_eq!((l[0].bars(), l[1].bars(), l[2].bars()), (2, 1, 4));
    }

    #[test]
    fn passwords_are_checked_before_they_are_used() {
        assert!(Security::Wpa2.refuses("short").is_some());
        assert!(Security::Wpa2.refuses("long enough").is_none());
        assert!(Security::Wpa2.refuses(&"a".repeat(64)).is_none());
        assert!(Security::Wpa2.refuses(&"z".repeat(64)).is_some());
        assert!(Security::Wpa3.refuses("x").is_none());
        assert!(Security::Open.refuses("").is_none());
    }

    #[test]
    fn profiles_escape_what_the_user_types() {
        let x = profile_xml(b"A&B", "A&B", Security::Wpa2, "<\"pass\">&word");
        assert!(x.contains("<hex>412642</hex>") && x.contains("<name>A&amp;B</name>"));
        assert!(x.contains("<keyMaterial>&lt;&quot;pass&quot;&gt;&amp;word</keyMaterial>"));
        assert!(!profile_xml(b"Open", "Open", Security::Open, "ignored").contains("ignored"));
        // Windows itself has to find the document well formed.
        let doc = windows::Data::Xml::Dom::XmlDocument::new().unwrap();
        doc.LoadXml(&windows::core::HSTRING::from(x)).unwrap();
        let key = doc.GetElementsByTagName(windows::core::h!("keyMaterial")).unwrap().Item(0).unwrap();
        assert_eq!(key.InnerText().unwrap().to_string(), "<\"pass\">&word");
    }

    #[test]
    fn secrets_leave_no_trace() {
        let mut s = Secret::default();
        "hunter2".chars().for_each(|c| s.push(c));
        let at = s.0.as_ptr();
        assert_eq!((s.count(), format!("{s:?}")), (7, "(hidden)".into()));
        s.clear();
        assert_eq!(unsafe { std::slice::from_raw_parts(at, 7) }, [0; 7]);
    }

    /// Reads what this computer has. Says so when there is no adapter.
    #[test]
    #[ignore]
    fn the_service_answers() {
        let s = query();
        println!("{:?}, adapter there: {}, {} networks", s.access, !s.adapter.is_empty(), s.networks.len());
    }
}
