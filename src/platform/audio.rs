//! Audio outputs and inputs, their default device and its volume, through Core Audio.

use crate::platform::worker::{Message, post};
use std::sync::atomic::{AtomicU32, Ordering};
use windows::Win32::Devices::FunctionDiscovery::{
    PKEY_Device_EnumeratorName, PKEY_Device_FriendlyName, PKEY_DeviceInterface_FriendlyName,
};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::Endpoints::{
    IAudioEndpointVolume, IAudioEndpointVolumeCallback, IAudioEndpointVolumeCallback_Impl,
};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::core::{GUID, PCWSTR, Result, implement};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Flow {
    #[default]
    Output,
    Input,
}

impl Flow {
    fn data(self) -> EDataFlow {
        if self == Self::Output { eRender } else { eCapture }
    }
}

/// A place sound goes to or comes from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Endpoint {
    pub id: String,
    /// Short name, for example "Headphones".
    pub name: String,
    /// Name of the hardware behind it.
    pub device: String,
    /// `file,-resource` reference of the Windows device picture.
    pub picture: Option<String>,
    pub bluetooth: bool,
    pub headphones: bool,
    /// Windows uses it for everything that does not ask for another one.
    pub current: bool,
    /// Can be used right now. Headphones that are paired but away are listed as well.
    pub ready: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub outputs: Vec<Endpoint>,
    pub inputs: Vec<Endpoint>,
    /// Of the current output.
    pub volume: f32,
    pub muted: bool,
    /// Of the current input.
    pub gain: f32,
    pub mic_muted: bool,
}

impl State {
    pub fn current(&self) -> Option<&Endpoint> {
        self.outputs.iter().find(|o| o.current)
    }
    pub fn microphone(&self) -> Option<&Endpoint> {
        self.inputs.iter().find(|o| o.current)
    }
}

pub(super) fn enumerator() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_INPROC_SERVER) }
}

fn endpoint_volume(e: &IMMDeviceEnumerator, flow: Flow) -> Result<IAudioEndpointVolume> {
    unsafe { e.GetDefaultAudioEndpoint(flow.data(), eMultimedia)?.Activate(CLSCTX_INPROC_SERVER, None) }
}

fn device_id(d: &IMMDevice) -> Result<String> {
    unsafe {
        let p = d.GetId()?;
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as _));
        Ok(s)
    }
}

pub(super) fn default_for(flow: Flow, role: ERole) -> Result<String> {
    device_id(&unsafe { enumerator()?.GetDefaultAudioEndpoint(flow.data(), role)? })
}

/// The device Windows uses now.
pub fn default_id(flow: Flow) -> Result<String> {
    default_for(flow, eMultimedia)
}

const PKEY_DEVICE_DESC: PROPERTYKEY =
    PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 2 };
const PKEY_DEVICE_ICON: PROPERTYKEY =
    PROPERTYKEY { fmtid: GUID::from_u128(0x259abffc_50a7_47ce_af08_68c9a7d73366), pid: 12 };
const PKEY_FORM_FACTOR: PROPERTYKEY =
    PROPERTYKEY { fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e), pid: 0 };

pub fn query() -> State {
    let mut st = State::default();
    let Ok(e) = enumerator() else { return st };
    st.outputs = devices_of(&e, Flow::Output).unwrap_or_default();
    st.inputs = devices_of(&e, Flow::Input).unwrap_or_default();
    let level = |flow| -> Result<(f32, bool)> {
        let v = endpoint_volume(&e, flow)?;
        unsafe { Ok((v.GetMasterVolumeLevelScalar()?, v.GetMute()?.as_bool())) }
    };
    (st.volume, st.muted) = level(Flow::Output).unwrap_or_default();
    (st.gain, st.mic_muted) = level(Flow::Input).unwrap_or_default();
    st
}

pub(super) fn devices_of(e: &IMMDeviceEnumerator, flow: Flow) -> Result<Vec<Endpoint>> {
    unsafe {
        let current =
            e.GetDefaultAudioEndpoint(flow.data(), eMultimedia).and_then(|d| device_id(&d)).unwrap_or_default();
        let all = e.EnumAudioEndpoints(flow.data(), DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_UNPLUGGED.0))?;
        let mut out = Vec::new();
        for i in 0..all.GetCount()? {
            let d = all.Item(i)?;
            let ready = d.GetState()? == DEVICE_STATE_ACTIVE;
            let id = device_id(&d)?;
            let store = d.OpenPropertyStore(STGM_READ)?;
            let text = |k: &PROPERTYKEY| store.GetValue(k).map(|v| v.to_string()).unwrap_or_default();
            let bluetooth = text(&PKEY_Device_EnumeratorName).to_ascii_uppercase().starts_with("BTH");
            // An empty socket is of no interest, wireless headphones in their case are.
            if !ready && !bluetooth {
                continue;
            }
            let mut name = text(&PKEY_DEVICE_DESC);
            if name.is_empty() {
                name = text(&PKEY_Device_FriendlyName);
            }
            let form: i32 = text(&PKEY_FORM_FACTOR).parse().unwrap_or(-1);
            out.push(Endpoint {
                current: id == current,
                id,
                name,
                device: text(&PKEY_DeviceInterface_FriendlyName),
                picture: Some(text(&PKEY_DEVICE_ICON)).filter(|s| s.contains(',')),
                bluetooth,
                headphones: form == Headphones.0 || form == Headset.0,
                ready,
            });
        }
        out.sort_by_key(|o| !o.ready);
        Ok(out)
    }
}

/// Newest volume the user asked for, per direction. Dragging a slider produces more requests than the
/// driver needs to see, so only the last one is applied.
static WANTED: [AtomicU32; 2] = [AtomicU32::new(u32::MAX), AtomicU32::new(u32::MAX)];

pub fn request_volume(worker: &crate::platform::worker::Worker, flow: Flow, v: f32) {
    let wanted = &WANTED[flow as usize];
    if wanted.swap(v.clamp(0.0, 1.0).to_bits(), Ordering::AcqRel) == u32::MAX {
        worker.call(move || {
            let v = wanted.swap(u32::MAX, Ordering::AcqRel);
            let _ = enumerator().and_then(|e| endpoint_volume(&e, flow)).and_then(|e| unsafe {
                e.SetMasterVolumeLevelScalar(f32::from_bits(v), std::ptr::null())?;
                e.SetMute(v == 0, std::ptr::null())
            });
        });
    }
}

pub fn toggle_mute(flow: Flow) {
    let _ = enumerator().and_then(|e| endpoint_volume(&e, flow)).and_then(|e| unsafe {
        let m = e.GetMute()?.as_bool();
        e.SetMute(!m, std::ptr::null())
    });
}

#[implement(IAudioEndpointVolumeCallback)]
struct OnVolume;

impl IAudioEndpointVolumeCallback_Impl for OnVolume_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> Result<()> {
        post(Message::AudioChanged);
        Ok(())
    }
}

#[implement(IMMNotificationClient)]
struct OnDevice;

impl IMMNotificationClient_Impl for OnDevice_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> Result<()> {
        post(Message::AudioChanged);
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> Result<()> {
        post(Message::AudioChanged);
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> Result<()> {
        post(Message::AudioChanged);
        Ok(())
    }
    fn OnDefaultDeviceChanged(&self, _: EDataFlow, role: ERole, _: &PCWSTR) -> Result<()> {
        if role == eMultimedia {
            post(Message::AudioChanged);
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, _: &PROPERTYKEY) -> Result<()> {
        Ok(())
    }
}

/// Keeps the notifications alive. No polling anywhere.
pub struct Watcher {
    enumerator: IMMDeviceEnumerator,
    client: IMMNotificationClient,
    callback: IAudioEndpointVolumeCallback,
    volumes: [Option<(String, IAudioEndpointVolume)>; 2],
}

impl Watcher {
    pub fn new() -> Result<Self> {
        let enumerator = enumerator()?;
        let client: IMMNotificationClient = OnDevice.into();
        unsafe { enumerator.RegisterEndpointNotificationCallback(&client)? };
        Ok(Self { enumerator, client, callback: OnVolume.into(), volumes: [None, None] })
    }

    /// Follows the default device of a direction after it changed. An empty id stands for none.
    pub fn follow(&mut self, flow: Flow, id: &str) {
        let slot = &mut self.volumes[flow as usize];
        if slot.as_ref().map_or("", |(i, _)| i) == id {
            return;
        }
        unsafe {
            if let Some((_, v)) = slot.take() {
                let _ = v.UnregisterControlChangeNotify(&self.callback);
            }
            if !id.is_empty()
                && let Ok(v) = endpoint_volume(&self.enumerator, flow)
                && v.RegisterControlChangeNotify(&self.callback).is_ok()
            {
                *slot = Some((id.to_owned(), v));
            }
        }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        unsafe {
            for (_, v) in self.volumes.iter_mut().filter_map(|v| v.take()) {
                let _ = v.UnregisterControlChangeNotify(&self.callback);
            }
            let _ = self.enumerator.UnregisterEndpointNotificationCallback(&self.client);
        }
    }
}
