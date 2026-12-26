//! Start consent on the Slint STA. Enumerate and settle devices on MTA workers.
use super::kernel::err;
use crate::{
    protocol::Result,
    session::{Held, RadioWait, Session, Switch, clean_ssid},
};
use std::{
    ptr::null_mut,
    sync::Arc,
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
fn bluetooth_present(state: Option<bool>, fallback: impl FnOnce() -> Option<bool>) -> Option<bool> {
    // Win32 can report ERROR_NO_MORE_ITEMS while a WinRT radio is off.
    state.map(|_| true).or_else(fallback)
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
// Keep the WinRT operation alive through registration, including a synchronous
// completion inside put_Completed. Neither the UI nor a waiter calls GetResults
// a second time. Only terminal completion releases the callback's gate.
macro_rules! observe {
    ($operation:expr, $permit:expr, $convert:expr) => {{
        let operation = $operation.map_err(err)?;
        let cancel = operation.clone();
        let permit: Option<Arc<Held>> = $permit;
        let (pending, complete) = RadioWait::new(permit.clone(), move || {
            let _ = cancel.Cancel();
        });
        if let Err(error) = operation.when(move |result| {
            complete(result.map_err(err).and_then($convert));
        }) {
            drop(pending);
            // A broken completion registration is not evidence the setter
            // stopped. Drain on an MTA worker while holding the same permit.
            if let Some(guard) = permit {
                thread::spawn(move || {
                    let _guard = guard;
                    let _apartment = super::Apartment::enter(false);
                    while operation.Status().is_ok_and(|status| status.0 == 0) {
                        thread::sleep(Duration::from_millis(250));
                    }
                    let _ = operation.Close();
                });
            }
            return Err(err(error));
        }
        pending
    }};
}
fn enumerate(valid: &dyn Fn() -> bool, permit: Option<Arc<Held>>) -> Result<Vec<Radio>> {
    if !valid() {
        return Err("无线电枚举已撤销".into());
    }
    let pending = observe!(Radio::GetRadiosAsync(), permit, |radios| {
        let count = radios.Size().map_err(err)?;
        if count > 128 {
            return Err("无线电设备列表过长".into());
        }
        (0..count).map(|i| radios.GetAt(i).map_err(err)).collect()
    });
    pending.wait(Duration::from_secs(5), valid)
}
fn unique(radios: &[Radio], kind: RadioKind) -> Option<&Radio> {
    let mut selected = None;
    for radio in radios {
        if radio.Kind().ok()? == kind && selected.replace(radio).is_some() {
            return None;
        }
    }
    selected
}
fn state(r: &Radio) -> Option<bool> {
    match r.State().ok()? {
        RadioState::On => Some(true),
        RadioState::Off => Some(false),
        _ => None,
    }
}
pub fn read(s: &mut Session, details: bool, valid: &dyn Fn() -> bool) {
    if let Ok(radios) = enumerate(valid, None) {
        s.wifi = unique(&radios, RadioKind::WiFi).and_then(state);
        s.bluetooth = unique(&radios, RadioKind::Bluetooth).and_then(state);
    }
    s.bluetooth_present = bluetooth_present(s.bluetooth, bluetooth);
    wlan(s, details);
}

pub struct Consent {
    pending: RadioWait<()>,
    permit: Arc<Held>,
}
fn allowed(status: RadioAccessStatus) -> Result<()> {
    if status == RadioAccessStatus::Allowed {
        Ok(())
    } else {
        Err("Windows 拒绝了无线电访问，请检查系统设置".into())
    }
}
pub fn request_access(held: Held) -> Result<Consent> {
    let permit = Arc::new(held);
    let pending = observe!(Radio::RequestAccessAsync(), Some(permit.clone()), allowed);
    Ok(Consent { pending, permit })
}
pub fn set(
    switch: Switch,
    target: bool,
    expected: Option<bool>,
    consent: Consent,
    valid: &dyn Fn() -> bool,
) -> Result<()> {
    let Consent { pending, permit } = consent;
    pending.wait(Duration::from_secs(10), valid)?;
    let kind = match switch {
        Switch::Wifi => RadioKind::WiFi,
        Switch::Bluetooth => RadioKind::Bluetooth,
        _ => return Err("无效无线电".into()),
    };
    let radios = enumerate(valid, Some(permit.clone()))?;
    let radio = unique(&radios, kind).ok_or("无法唯一确定无线电设备")?;
    let before = state(radio).ok_or("无线电状态未知或被硬件禁用")?;
    if Some(before) != expected || !valid() {
        return Err("无线电状态已改变，请刷新".into());
    }
    if before == target {
        return Ok(());
    }
    let state_requested = if target {
        RadioState::On
    } else {
        RadioState::Off
    };
    let pending = observe!(
        radio.SetStateAsync(state_requested),
        Some(permit.clone()),
        allowed
    );
    pending.wait(Duration::from_secs(10), valid)?;
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        if !valid() || Instant::now() >= deadline {
            return Err("无线电读回不符，未重试".into());
        }
        if state(radio) == Some(target) && valid() {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn disabled_radio_is_present_and_only_unknown_state_uses_win32() {
    for on in [false, true] {
        assert_eq!(
            bluetooth_present(Some(on), || panic!("unneeded fallback")),
            Some(true)
        );
    }
    for fallback in [None, Some(false), Some(true)] {
        assert_eq!(bluetooth_present(None, || fallback), fallback);
    }
}
