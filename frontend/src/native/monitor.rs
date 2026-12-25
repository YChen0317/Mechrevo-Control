//! Display brightness is the sole WMI setter in the interactive process.
use super::kernel::err;
use crate::{protocol::Result, session::is_camera};
use windows::{
    Win32::System::{Com::*, Variant::*, Wmi::*},
    core::{BSTR, w},
};

fn connect(namespace: &str) -> Result<IWbemServices> {
    unsafe {
        let locator: IWbemLocator =
            CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).map_err(err)?;
        let empty = BSTR::new();
        let svc = locator
            .ConnectServer(
                &BSTR::from(namespace),
                &empty,
                &empty,
                &empty,
                0x80,
                &empty,
                None,
            )
            .map_err(err)?;
        CoSetProxyBlanket(
            &svc,
            10,
            0,
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )
        .map_err(err)?;
        Ok(svc)
    }
}
fn query(svc: &IWbemServices, query: &str) -> Result<Vec<IWbemClassObject>> {
    let rows = unsafe {
        svc.ExecQuery(
            &BSTR::from("WQL"),
            &BSTR::from(query),
            WBEM_FLAG_RETURN_IMMEDIATELY | WBEM_FLAG_FORWARD_ONLY,
            None,
        )
    }
    .map_err(err)?;
    let mut result = Vec::new();
    for _ in 0..64 {
        let mut row = [None];
        let mut count = 0;
        let hr = unsafe { rows.Next(1800, &mut row, &mut count) };
        hr.ok().map_err(err)?;
        if count == 0 {
            if hr.0 == WBEM_S_TIMEDOUT.0 {
                return Err("WMI 查询超时".into());
            }
            return Ok(result);
        }
        result.push(row[0].take().ok_or_else(unavailable)?);
    }
    Err(unavailable())
}
fn unavailable() -> String {
    "屏幕亮度或设备状态不可用".into()
}
fn property(row: &IWbemClassObject, name: windows::core::PCWSTR) -> Result<VARIANT> {
    let mut value = VARIANT::default();
    unsafe { row.Get(name, 0, &mut value, None, None) }.map_err(err)?;
    if matches!(unsafe { value.Anonymous.Anonymous.vt }, VT_EMPTY | VT_NULL) {
        return Err(unavailable());
    }
    Ok(value)
}
fn text(row: &IWbemClassObject, name: windows::core::PCWSTR) -> Result<String> {
    BSTR::try_from(&property(row, name)?)
        .map(|s| s.to_string())
        .map_err(err)
}
pub fn camera() -> Option<bool> {
    let svc = connect(r"ROOT\CIMV2").ok()?;
    let devices=query(&svc,"SELECT Name FROM Win32_PnPEntity WHERE (PNPClass='Camera' OR PNPClass='Image') AND Present=True AND Status='OK'").ok()?;
    let mut unknown = false;
    for item in devices {
        match text(&item, w!("Name")) {
            Ok(name) if is_camera(&name) => return Some(true),
            Err(_) => unknown = true,
            _ => (),
        }
    }
    (!unknown).then_some(false)
}
fn brightness(svc: &IWbemServices) -> Result<(String, u8)> {
    let rows = query(
        svc,
        "SELECT CurrentBrightness,InstanceName FROM WmiMonitorBrightness WHERE Active=True",
    )?;
    let [row] = &rows[..] else {
        return Err(unavailable());
    };
    let value = u32::try_from(&property(row, w!("CurrentBrightness"))?).map_err(err)?;
    if value > 100 {
        return Err(unavailable());
    }
    Ok((text(row, w!("InstanceName"))?, value as u8))
}
pub fn read() -> Option<u8> {
    brightness(&connect(r"ROOT\WMI").ok()?).ok().map(|(_, v)| v)
}
pub fn set(percent: u8, expected: Option<u8>, valid: &dyn Fn() -> bool) -> Result<()> {
    if percent > 100 {
        return Err(unavailable());
    }
    let svc = connect(r"ROOT\WMI")?;
    let (identity, before) = brightness(&svc)?;
    if Some(before) != expected || !valid() {
        return Err("亮度已改变，请刷新".into());
    }
    if percent == before {
        return Ok(());
    }
    let rows = query(
        &svc,
        "SELECT * FROM WmiMonitorBrightnessMethods WHERE Active=True",
    )?;
    let row = rows
        .iter()
        .find(|r| text(r, w!("InstanceName")).ok().as_ref() == Some(&identity))
        .ok_or_else(unavailable)?;
    let path = text(row, w!("__RELPATH"))?;
    let mut class = None;
    let mut input = None;
    let mut output = None;
    unsafe {
        svc.GetObject(
            &BSTR::from("WmiMonitorBrightnessMethods"),
            WBEM_GENERIC_FLAG_TYPE(0),
            None,
            Some(&mut class),
            None,
        )
        .map_err(err)?;
        class
            .ok_or_else(unavailable)?
            .GetMethod(w!("WmiSetBrightness"), 0, &mut input, std::ptr::null_mut())
            .map_err(err)?;
        let args = input
            .ok_or_else(unavailable)?
            .SpawnInstance(0)
            .map_err(err)?;
        args.Put(w!("Timeout"), 0, &VARIANT::from(0i32), 0)
            .map_err(err)?;
        args.Put(w!("Brightness"), 0, &VARIANT::from(percent), 0)
            .map_err(err)?;
        if brightness(&svc)? != (identity.clone(), before) || !valid() {
            return Err("设备或亮度已改变".into());
        }
        svc.ExecMethod(
            &BSTR::from(path),
            &BSTR::from("WmiSetBrightness"),
            WBEM_GENERIC_FLAG_TYPE(0),
            None,
            &args,
            Some(&mut output),
            None,
        )
        .map_err(err)?;
    }
    let value = property(&output.ok_or_else(unavailable)?, w!("ReturnValue"))?;
    if u32::try_from(&value).map_err(err)? != 0 || brightness(&svc)? != (identity, percent) {
        return Err("亮度读回不符".into());
    }
    Ok(())
}
