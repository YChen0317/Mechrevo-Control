//! Start consent on the Slint STA. Enumerate and settle devices on MTA workers.
use super::kernel::err;
use crate::{
    protocol::Result,
    session::{Session, Switch, clean_ssid},
};
use std::{
    ptr::null_mut,
    thread,
    time::{Duration, Instant},
};
use windows::{
    Devices::Radios::*,
    Win32::{Devices::Bluetooth::*, Foundation::*, NetworkManagement::WiFi::*},
};

fn wlan(s: &mut Session, details: bool) {
    let mut handle = HANDLE::default();
    let mut list = null_mut();
    unsafe {
        if WlanOpenHandle(2, None, &mut 0, &mut handle) != 0 {
            return;
        }
        if WlanEnumInterfaces(handle, None, &mut list) == 0 && !list.is_null() {
            let count = (*list).dwNumberOfItems as usize;
            if (1..=256).contains(&count) {
                s.wifi_connected = Some(false);
                let items = std::slice::from_raw_parts(
                    std::ptr::addr_of!((*list).InterfaceInfo).cast::<WLAN_INTERFACE_INFO>(),
                    count,
                );
                for item in items {
                    if item.isState != wlan_interface_state_connected
                        && item.isState != wlan_interface_state_ad_hoc_network_formed
                    {
                        continue;
                    }
                    s.wifi_connected = Some(true);
                    if !details {
                        break;
                    }
                    let mut data = null_mut();
                    let mut size = 0;
                    if WlanQueryInterface(
                        handle,
                        &item.InterfaceGuid,
                        wlan_intf_opcode_current_connection,
                        None,
                        &mut size,
                        &mut data,
                        None,
                    ) == 0
                        && !data.is_null()
                    {
                        if size as usize >= size_of::<WLAN_CONNECTION_ATTRIBUTES>() {
                            let ssid = (*data.cast::<WLAN_CONNECTION_ATTRIBUTES>())
                                .wlanAssociationAttributes
                                .dot11Ssid;
                            if (1..=32).contains(&ssid.uSSIDLength) {
                                s.ssid =
                                    Some(clean_ssid(&ssid.ucSSID[..ssid.uSSIDLength as usize]));
                            }
                        }
                        WlanFreeMemory(data);
                        if s.ssid.is_some() {
                            break;
                        }
                    }
                }
            }
            WlanFreeMemory(list.cast());
        }
        WlanCloseHandle(handle, None);
    }
}
fn bluetooth() -> Option<bool> {
    let params = BLUETOOTH_FIND_RADIO_PARAMS {
        dwSize: size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32,
    };
    let mut handle = HANDLE::default();
    unsafe {
        match BluetoothFindFirstRadio(&params, &mut handle) {
            Ok(find) => {
                let _ = CloseHandle(handle);
                let _ = BluetoothFindRadioClose(find);
                Some(true)
            }
            Err(e) if e.code() == ERROR_NO_MORE_ITEMS.to_hresult() => Some(false),
            _ => None,
        }
    }
}
macro_rules! await_op {
    ($op:expr,$valid:expr,$ms:expr) => {{
        let pending = $op;
        let deadline = Instant::now() + Duration::from_millis($ms);
        while pending.Status().map_err(err)?.0 == 0 {
            if !$valid() || Instant::now() >= deadline {
                let _ = pending.Cancel();
                return Err("无线电操作已取消或超时，结果未知".into());
            }
            thread::sleep(Duration::from_millis(30));
        }
        pending.GetResults().map_err(err)?
    }};
}
fn enumerate(valid: &dyn Fn() -> bool) -> Result<Vec<Radio>> {
    let radios = await_op!(Radio::GetRadiosAsync().map_err(err)?, valid, 5000);
    (0..radios.Size().map_err(err)?.min(128))
        .map(|i| radios.GetAt(i).map_err(err))
        .collect()
}
fn unique(radios: &[Radio], kind: RadioKind) -> Option<&Radio> {
    let mut matching = radios.iter().filter(|r| r.Kind().ok() == Some(kind));
    let first = matching.next()?;
    matching.next().is_none().then_some(first)
}
fn state(r: &Radio) -> Option<bool> {
    match r.State().ok()? {
        RadioState::On => Some(true),
        RadioState::Off => Some(false),
        _ => None,
    }
}
pub fn read(s: &mut Session, details: bool, valid: &dyn Fn() -> bool) {
    if let Ok(radios) = enumerate(valid) {
        s.wifi = unique(&radios, RadioKind::WiFi).and_then(state);
        s.bluetooth = unique(&radios, RadioKind::Bluetooth).and_then(state);
    }
    s.bluetooth_present = bluetooth().or(s.bluetooth.map(|_| true));
    wlan(s, details);
}

pub type Consent = Box<dyn FnOnce(&dyn Fn() -> bool) -> Result<()> + Send>;
fn allowed(status: RadioAccessStatus) -> Result<()> {
    if status == RadioAccessStatus::Allowed {
        Ok(())
    } else {
        Err("Windows 拒绝了无线电访问，请检查系统设置".into())
    }
}
pub fn request_access() -> Result<Consent> {
    let pending = Radio::RequestAccessAsync().map_err(err)?;
    Ok(Box::new(move |valid| {
        allowed(await_op!(pending, valid, 10000))
    }))
}
pub fn set(
    switch: Switch,
    target: bool,
    expected: Option<bool>,
    consent: Consent,
    valid: &dyn Fn() -> bool,
) -> Result<()> {
    consent(valid)?;
    let kind = match switch {
        Switch::Wifi => RadioKind::WiFi,
        Switch::Bluetooth => RadioKind::Bluetooth,
        _ => return Err("无效无线电".into()),
    };
    let radios = enumerate(valid)?;
    let radio = unique(&radios, kind).ok_or("无法唯一确定无线电设备")?;
    let before = state(radio).ok_or("无线电状态未知或被硬件禁用")?;
    if Some(before) != expected || !valid() {
        return Err("无线电状态已改变，请刷新".into());
    }
    if before == target {
        return Ok(());
    }
    let op = radio
        .SetStateAsync(if target {
            RadioState::On
        } else {
            RadioState::Off
        })
        .map_err(err)?;
    allowed(await_op!(op, valid, 10000))?;
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if state(radio) == Some(target) {
            return Ok(());
        }
        if !valid() || Instant::now() >= deadline {
            return Err("无线电读回不符，未重试".into());
        }
        thread::sleep(Duration::from_millis(100));
    }
}
