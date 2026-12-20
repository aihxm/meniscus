//! Paired Bluetooth devices, classic and Low Energy: kind, connection and, where the device reports it,
//! battery.
//!
//! Battery levels come from two documented places. Windows keeps one value per device, gathered from the
//! hands-free protocol of headsets and from Low Energy devices it has drivers for. Devices that offer
//! the standard battery service are asked directly, which also gives separate values for two earbuds
//! when they are labelled. A device that says nothing has no level here, never a guess.
//!
//! The broadcasts in which some manufacturers hide levels are left alone on purpose: they carry a
//! changing address, so the earbuds of somebody across the room look exactly like your own.

use crate::platform::worker::{Message, post};
use std::sync::Mutex;
use windows::Devices::Bluetooth::GenericAttributeProfile::{
    GattCharacteristicUuids, GattCommunicationStatus, GattServiceUuids,
};
use windows::Devices::Bluetooth::{
    BluetoothConnectionStatus, BluetoothDevice, BluetoothLEAppearanceCategories, BluetoothLEDevice,
    BluetoothMajorClass, BluetoothMinorClass,
};
use windows::Devices::Enumeration::{
    DeviceInformation, DeviceInformationKind, DeviceInformationUpdate, DeviceWatcher, DeviceWatcherStatus,
};
use windows::Foundation::TypedEventHandler;
use windows::Storage::Streams::DataReader;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::Properties::{DEVPROP_TYPE_BYTE, DEVPROPTYPE};
use windows::Win32::Foundation::DEVPROPKEY;
use windows::core::{GUID, HSTRING, PCWSTR, Result};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    Headphones,
    Speaker,
    Mouse,
    Keyboard,
    Controller,
    Pen,
    Phone,
    Computer,
    Watch,
    #[default]
    Other,
}

impl Sort {
    pub fn name(self) -> &'static str {
        match self {
            Sort::Headphones => "Headphones",
            Sort::Speaker => "Speaker",
            Sort::Mouse => "Mouse",
            Sort::Keyboard => "Keyboard",
            Sort::Controller => "Controller",
            Sort::Pen => "Pen",
            Sort::Phone => "Phone",
            Sort::Computer => "Computer",
            Sort::Watch => "Watch",
            Sort::Other => "Device",
        }
    }
}

/// Levels of single parts, for earbuds that report them one by one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    pub left: Option<u8>,
    pub right: Option<u8>,
    pub case: Option<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub connected: bool,
    pub audio: bool,
    pub sort: Sort,
    /// 0 to 100. `None` when the device does not report it.
    pub battery: Option<u8>,
    pub parts: Option<Parts>,
    pub low_energy: bool,
}

/// Property behind the battery value in the Windows Bluetooth settings.
const BATTERY: DEVPROPKEY = DEVPROPKEY { fmtid: GUID::from_u128(0x104ea319_6ee2_4701_bd47_8ddbf425bbe5), pid: 2 };

/// Battery levels by Bluetooth address, read from the device nodes.
fn batteries() -> Vec<(String, u8)> {
    let mut out = Vec::new();
    for bus in ["BTHENUM", "BTHLE", "BTHLEDEVICE"] {
        unsafe {
            let filter = HSTRING::from(bus);
            let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
            let mut len = 0;
            if CM_Get_Device_ID_List_SizeW(&mut len, PCWSTR(filter.as_ptr()), flags) != CR_SUCCESS || len < 2 {
                continue;
            }
            let mut buf = vec![0u16; len as usize];
            if CM_Get_Device_ID_ListW(PCWSTR(filter.as_ptr()), &mut buf, flags) != CR_SUCCESS {
                continue;
            }
            for id in buf.split(|c| *c == 0).filter(|s| !s.is_empty()) {
                let text = String::from_utf16_lossy(id);
                let wide = HSTRING::from(text.as_str());
                let mut node = 0;
                if CM_Locate_DevNodeW(&mut node, PCWSTR(wide.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
                    continue;
                }
                let mut ty = DEVPROPTYPE::default();
                let mut v = [0u8; 4];
                let mut n = v.len() as u32;
                if CM_Get_DevNode_PropertyW(node, &BATTERY, &mut ty, Some(v.as_mut_ptr()), &mut n, 0) == CR_SUCCESS
                    && ty == DEVPROP_TYPE_BYTE
                    && v[0] <= 100
                {
                    out.push((text.to_uppercase(), v[0]));
                }
            }
        }
    }
    out
}

pub fn query() -> Vec<Device> {
    let mut out = classic().unwrap_or_default();
    for d in low_energy().unwrap_or_default() {
        // Many headsets are paired both ways under the same name.
        match out.iter_mut().find(|o| o.name == d.name) {
            Some(o) => {
                o.connected |= d.connected;
                o.battery = o.battery.or(d.battery);
                o.parts = o.parts.or(d.parts);
            }
            None => out.push(d),
        }
    }
    out.sort_by_key(|d| (!d.connected, d.name.to_lowercase()));
    out
}

fn paired(selector: &HSTRING) -> Result<Vec<DeviceInformation>> {
    Ok(DeviceInformation::FindAllAsyncAqsFilter(selector)?.join()?.into_iter().collect())
}

fn level_of(levels: &[(String, u8)], address: u64) -> Option<u8> {
    let a = format!("{address:012X}");
    levels.iter().find(|(i, _)| i.contains(&a)).map(|(_, b)| *b)
}

fn classic() -> Result<Vec<Device>> {
    let found = paired(&BluetoothDevice::GetDeviceSelectorFromPairingState(true)?)?;
    let levels = if found.is_empty() { Vec::new() } else { batteries() };
    let mut out = Vec::new();
    for info in found {
        let id = info.Id()?;
        let Ok(d) = BluetoothDevice::FromIdAsync(&id).and_then(|a| a.join()) else { continue };
        let (major, minor) = d
            .ClassOfDevice()
            .and_then(|c| Ok((c.MajorClass()?, c.MinorClass()?)))
            .unwrap_or((BluetoothMajorClass::Miscellaneous, BluetoothMinorClass::Uncategorized));
        out.push(Device {
            id: id.to_string(),
            name: info.Name()?.to_string(),
            connected: d.ConnectionStatus()? == BluetoothConnectionStatus::Connected,
            audio: major == BluetoothMajorClass::AudioVideo,
            sort: sort_of(major, minor),
            battery: level_of(&levels, d.BluetoothAddress()?),
            parts: None,
            low_energy: false,
        });
        let _ = d.Close();
    }
    Ok(out)
}

fn sort_of(major: BluetoothMajorClass, minor: BluetoothMinorClass) -> Sort {
    use BluetoothMinorClass as Minor;
    match major {
        BluetoothMajorClass::AudioVideo => match minor {
            Minor::AudioVideoLoudspeaker
            | Minor::AudioVideoHifiAudioDevice
            | Minor::AudioVideoPortableAudio
            | Minor::AudioVideoCarAudio => Sort::Speaker,
            _ => Sort::Headphones,
        },
        BluetoothMajorClass::Phone => Sort::Phone,
        BluetoothMajorClass::Computer => Sort::Computer,
        BluetoothMajorClass::Wearable => Sort::Watch,
        BluetoothMajorClass::Peripheral => match minor {
            Minor::PeripheralGamepad | Minor::PeripheralJoystick => Sort::Controller,
            Minor::PeripheralDigitizerTablet | Minor::PeripheralDigitalPen => Sort::Pen,
            // The upper two bits of the class tell keyboards (01) and pointers (10) apart.
            m if m.0 >> 4 == 1 => Sort::Keyboard,
            m if m.0 >> 4 == 2 => Sort::Mouse,
            _ => Sort::Other,
        },
        _ => Sort::Other,
    }
}

fn low_energy() -> Result<Vec<Device>> {
    let found = paired(&BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)?)?;
    let levels = if found.is_empty() { Vec::new() } else { batteries() };
    let mut out = Vec::new();
    for info in found {
        let id = info.Id()?;
        let Ok(d) = BluetoothLEDevice::FromIdAsync(&id).and_then(|a| a.join()) else { continue };
        let connected = d.ConnectionStatus()? == BluetoothConnectionStatus::Connected;
        let sort = d
            .Appearance()
            .map(|a| appearance(a.Category().unwrap_or(0), a.SubCategory().unwrap_or(0)))
            .unwrap_or_default();
        let mut battery = level_of(&levels, d.BluetoothAddress()?);
        // Asking a device that is away would wake the radio for nothing.
        let parts = if connected { service(&d).unwrap_or_default() } else { Vec::new() };
        let (one, split) = summary(&parts);
        battery = battery.or(one);
        out.push(Device {
            id: id.to_string(),
            name: info.Name()?.to_string(),
            connected,
            audio: matches!(sort, Sort::Headphones | Sort::Speaker),
            sort,
            battery,
            parts: split,
            low_energy: true,
        });
        let _ = d.Close();
    }
    Ok(out)
}

/// Categories of the Bluetooth assigned numbers.
fn appearance(category: u16, sub: u16) -> Sort {
    const HID: u16 = 0x0F;
    match category {
        HID => match sub {
            1 => Sort::Keyboard,
            2 => Sort::Mouse,
            3 | 4 => Sort::Controller,
            5 | 7 => Sort::Pen,
            _ => Sort::Other,
        },
        0x21 => Sort::Speaker,
        0x22 | 0x25 | 0x29 => Sort::Headphones,
        c if BluetoothLEAppearanceCategories::Phone().is_ok_and(|p| p == c) => Sort::Phone,
        c if BluetoothLEAppearanceCategories::Computer().is_ok_and(|p| p == c) => Sort::Computer,
        c if BluetoothLEAppearanceCategories::Watch().is_ok_and(|p| p == c) => Sort::Watch,
        _ => Sort::Other,
    }
}

/// Every level of the standard battery service with the part it is labelled for. Fails when Windows
/// keeps the service to itself, as it does for keyboards and mice, whose level it publishes anyway.
fn service(d: &BluetoothLEDevice) -> Result<Vec<(u16, u8)>> {
    let mut out = Vec::new();
    let found = d.GetGattServicesForUuidAsync(GattServiceUuids::Battery()?)?.join()?;
    for s in found.Services()? {
        let all = s.GetCharacteristicsForUuidAsync(GattCharacteristicUuids::BatteryLevel()?)?.join()?;
        for c in all.Characteristics()? {
            let r = c.ReadValueAsync()?.join()?;
            if r.Status()? != GattCommunicationStatus::Success {
                continue;
            }
            let b = DataReader::FromBuffer(&r.Value()?)?;
            if b.UnconsumedBufferLength()? == 0 {
                continue;
            }
            let label = c
                .PresentationFormats()
                .ok()
                .and_then(|f| f.GetAt(0).ok())
                .and_then(|f| f.Description().ok())
                .unwrap_or(0);
            out.push((label, b.ReadByte()?));
        }
        let _ = s.Close();
    }
    Ok(out)
}

/// One number for the whole device, and the parts when they are labelled.
fn summary(levels: &[(u16, u8)]) -> (Option<u8>, Option<Parts>) {
    // Labels of the Bluetooth assigned numbers.
    const LEFT: u16 = 0x010D;
    const RIGHT: u16 = 0x010E;
    let valid: Vec<(u16, u8)> = levels.iter().copied().filter(|l| l.1 <= 100).collect();
    let of = |label| valid.iter().find(|l| l.0 == label).map(|l| l.1);
    let parts = Parts { left: of(LEFT), right: of(RIGHT), case: None };
    // The weaker earbud decides how long there will be music.
    (valid.iter().map(|l| l.1).min(), (parts != Parts::default()).then_some(parts))
}

// ------------------------------------------------------------------------------------- events

static WATCHERS: Mutex<Vec<DeviceWatcher>> = Mutex::new(Vec::new());

/// Reports devices that come, go, connect or disconnect. Costs nothing between two events.
pub fn watch() {
    let mut w = WATCHERS.lock().unwrap_or_else(|e| e.into_inner());
    if !w.is_empty() {
        return;
    }
    let start = |selector: HSTRING| -> Result<DeviceWatcher> {
        let extra =
            windows_collections::IIterable::<HSTRING>::from(vec![HSTRING::from("System.Devices.Aep.IsConnected")]);
        let w = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
            &selector,
            &extra,
            DeviceInformationKind::AssociationEndpoint,
        )?;
        w.Updated(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(|_, _| {
            post(Message::DevicesChanged);
            Ok(())
        }))?;
        w.Removed(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(|_, _| {
            post(Message::DevicesChanged);
            Ok(())
        }))?;
        // Those that were there before are reported one by one first.
        w.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(|w, _| {
            if w.as_ref().and_then(|w| w.Status().ok()) == Some(DeviceWatcherStatus::EnumerationCompleted) {
                post(Message::DevicesChanged);
            }
            Ok(())
        }))?;
        w.Start()?;
        Ok(w)
    };
    for selector in [
        BluetoothDevice::GetDeviceSelectorFromPairingState(true),
        BluetoothLEDevice::GetDeviceSelectorFromPairingState(true),
    ] {
        match selector.and_then(start) {
            Ok(new) => w.push(new),
            Err(e) => crate::utils::log::warn(format!("Bluetooth events: {}", e.message())),
        }
    }
}

pub fn shutdown() {
    for w in WATCHERS.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
        let _ = w.Stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earbuds_are_told_apart_only_when_they_are_labelled() {
        assert_eq!(summary(&[]), (None, None));
        assert_eq!(summary(&[(0, 80)]), (Some(80), None));
        let two = Parts { left: Some(70), right: Some(64), case: None };
        assert_eq!(summary(&[(0x010D, 70), (0x010E, 64)]), (Some(64), Some(two)));
        // Two unlabelled values: nobody knows which side is which. 255 means "unknown".
        assert_eq!(summary(&[(0, 70), (0, 64), (0, 255)]), (Some(64), None));
    }

    #[test]
    fn kinds_follow_the_assigned_numbers() {
        let peripheral = |m| sort_of(BluetoothMajorClass::Peripheral, BluetoothMinorClass(m));
        assert_eq!(
            (peripheral(0x10), peripheral(0x20), peripheral(2)),
            (Sort::Keyboard, Sort::Mouse, Sort::Controller)
        );
        assert_eq!(
            sort_of(BluetoothMajorClass::AudioVideo, BluetoothMinorClass::AudioVideoHeadphones),
            Sort::Headphones
        );
        assert_eq!(
            (appearance(0x0F, 1), appearance(0x0F, 2), appearance(0x25, 1)),
            (Sort::Keyboard, Sort::Mouse, Sort::Headphones)
        );
    }

    /// Counts what is paired here and makes sure that the events can be ordered.
    #[test]
    #[ignore]
    fn bluetooth_answers() {
        println!(
            "{} paired devices, {} with a level",
            query().len(),
            query().iter().filter(|d| d.battery.is_some()).count()
        );
        watch();
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let w = WATCHERS.lock().unwrap();
        println!("watchers {:?}", w.iter().map(|w| w.Status().map(|s| s.0)).collect::<Vec<_>>());
        assert!(
            w.len() == 2 && w.iter().all(|w| w.Status().is_ok_and(|s| s == DeviceWatcherStatus::EnumerationCompleted))
        );
    }
}
