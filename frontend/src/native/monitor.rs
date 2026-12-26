//! Display brightness is the sole WMI setter in the interactive process.
use super::kernel::err;
use crate::{protocol::Result, session::is_camera};
use std::{
    ptr::null_mut,
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::System::{Com::*, Ole::*, Variant::*, Wmi::*},
    core::{BSTR, Interface, w},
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
    query_until(svc, query, None)
}
fn query_until(
    svc: &IWbemServices,
    query: &str,
    deadline: Option<Instant>,
) -> Result<Vec<IWbemClassObject>> {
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
        let timeout = deadline.map_or(1800, |end| {
            end.saturating_duration_since(Instant::now())
                .as_millis()
                .min(1800) as i32
        });
        if timeout == 0 {
            return Err("亮度确认超时".into());
        }
        let hr = unsafe { rows.Next(timeout, &mut row, &mut count) };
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
// A WDM void method can return no object, or an object without ReturnValue.
// A declared but null property on the signature still counts as declared.
fn return_value(row: Option<&IWbemClassObject>) -> Result<Option<VARIANT>> {
    let Some(row) = row else { return Ok(None) };
    let mut value = VARIANT::default();
    match unsafe { row.Get(w!("ReturnValue"), 0, &mut value, None, None) } {
        Ok(()) => Ok(Some(value)),
        Err(e) if e.code().0 == WBEM_E_NOT_FOUND.0 => Ok(None),
        Err(e) => Err(err(e)),
    }
}

fn accepted(declared: bool, result: Option<&VARIANT>) -> bool {
    let Some(result) = result else {
        return !declared;
    };
    unsafe {
        let v = &result.Anonymous.Anonymous;
        match v.vt {
            VT_NULL | VT_EMPTY => !declared,
            VT_BOOL => v.Anonymous.boolVal.0 != 0,
            VT_I2 => v.Anonymous.iVal == 0,
            VT_UI2 => v.Anonymous.uiVal == 0,
            VT_I4 => v.Anonymous.lVal == 0,
            VT_UI4 => v.Anonymous.ulVal == 0,
            VT_UI1 => v.Anonymous.bVal == 0,
            VT_I8 => v.Anonymous.llVal == 0,
            VT_UI8 => v.Anonymous.ullVal == 0,
            _ => false,
        }
    }
}

// Do not infer rounding from a malformed or missing Level array. The owning
// VARIANT keeps the SAFEARRAY alive for the entire copy.
fn levels(value: &VARIANT) -> Option<Vec<u8>> {
    unsafe {
        let v = &value.Anonymous.Anonymous;
        if v.vt != (VT_ARRAY | VT_UI1) {
            return None;
        }
        let array = v.Anonymous.parray;
        if array.is_null() || SafeArrayGetDim(array) != 1 || SafeArrayGetElemsize(array) != 1 {
            return None;
        }
        let first = SafeArrayGetLBound(array, 1).ok()?;
        let last = SafeArrayGetUBound(array, 1).ok()?;
        if !(0..=255).contains(&last.checked_sub(first)?) {
            return None;
        }
        (first..=last)
            .map(|i| {
                let mut level = 0u8;
                SafeArrayGetElement(array, &i, (&raw mut level).cast()).ok()?;
                (level <= 100).then_some(level)
            })
            .collect()
    }
}

fn confirmed(target: u8, observed: u8, levels: &[u8]) -> bool {
    observed == target
        || (levels.contains(&observed)
            && levels
                .iter()
                .all(|l| l.abs_diff(target) >= observed.abs_diff(target)))
}

#[derive(PartialEq)]
struct Brightness {
    identity: String,
    current: u8,
    levels: Vec<u8>,
}
fn brightness(svc: &IWbemServices, deadline: Option<Instant>) -> Result<Brightness> {
    let rows = query_until(
        svc,
        "SELECT CurrentBrightness,InstanceName,Level FROM WmiMonitorBrightness WHERE Active=True",
        deadline,
    )?;
    let [row] = &rows[..] else {
        return Err(unavailable());
    };
    let value = u32::try_from(&property(row, w!("CurrentBrightness"))?).map_err(err)?;
    if value > 100 {
        return Err(unavailable());
    }
    Ok(Brightness {
        identity: text(row, w!("InstanceName"))?,
        current: value as u8,
        levels: property(row, w!("Level"))
            .ok()
            .and_then(|v| levels(&v))
            .unwrap_or_default(),
    })
}
pub fn read() -> Option<u8> {
    brightness(&connect(r"ROOT\WMI").ok()?, None)
        .ok()
        .map(|b| b.current)
}
pub fn set(percent: u8, expected: Option<u8>, valid: &dyn Fn() -> bool) -> Result<u8> {
    if percent > 100 {
        return Err(unavailable());
    }
    let svc = connect(r"ROOT\WMI")?;
    let before = brightness(&svc, None)?;
    if Some(before.current) != expected || !valid() {
        return Err("亮度已改变，请刷新".into());
    }
    if percent == before.current {
        return Ok(before.current);
    }
    let rows = query(
        &svc,
        "SELECT * FROM WmiMonitorBrightnessMethods WHERE Active=True",
    )?;
    let row = rows
        .iter()
        .find(|r| text(r, w!("InstanceName")).ok().as_ref() == Some(&before.identity))
        .ok_or_else(unavailable)?;
    let path = text(row, w!("__RELPATH"))?;
    let mut class = None;
    let mut input = None;
    let mut out_sig = None;
    let mut output: Option<IWbemClassObject> = None;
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
            .GetMethod(w!("WmiSetBrightness"), 0, &mut input, &mut out_sig)
            .map_err(err)?;
        let declared = return_value(out_sig.as_ref())?.is_some();
        let args = input
            .ok_or_else(unavailable)?
            .SpawnInstance(0)
            .map_err(err)?;
        args.Put(w!("Timeout"), 0, &VARIANT::from(0i32), 0)
            .map_err(err)?;
        args.Put(w!("Brightness"), 0, &VARIANT::from(percent), 0)
            .map_err(err)?;
        if brightness(&svc, None)? != before || !valid() {
            return Err("设备或亮度已改变".into());
        }
        // The generated wrapper maps every successful HRESULT to (). For
        // void methods require S_OK itself before accepting missing output.
        let path = BSTR::from(path);
        let method = BSTR::from("WmiSetBrightness");
        let hr = (svc.vtable().ExecMethod)(
            svc.as_raw(),
            path.as_ptr().cast_mut().cast(),
            method.as_ptr().cast_mut().cast(),
            WBEM_GENERIC_FLAG_TYPE(0),
            null_mut(),
            args.as_raw(),
            (&raw mut output).cast(),
            null_mut(),
        );
        if hr.0 != 0 || !accepted(declared, return_value(output.as_ref())?.as_ref()) {
            return Err("未能设置亮度".into());
        }
    }
    // monitor.sys may publish the new level after the setter has returned.
    // Poll only reads, under the same request and monitor identity.
    let end = Instant::now() + Duration::from_millis(800);
    while valid() && Instant::now() < end {
        let after = brightness(&svc, Some(end))?;
        if !valid() || Instant::now() > end || after.identity != before.identity {
            break;
        }
        if confirmed(percent, after.current, &before.levels) {
            return Ok(after.current);
        }
        thread::sleep(Duration::from_millis(60).min(end.saturating_duration_since(Instant::now())));
    }
    Err("亮度未确认，未重试".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_void_may_omit_status_and_explicit_failures_always_win() {
        for declared in [true, false] {
            assert_eq!(accepted(declared, None), !declared);
            assert_eq!(accepted(declared, Some(&VARIANT::default())), !declared);
            for status in [
                VARIANT::from(false),
                VARIANT::from(1u32),
                VARIANT::from(-1i32),
                VARIANT::from("0"),
            ] {
                assert!(!accepted(declared, Some(&status)));
            }
            for status in [
                VARIANT::from(true),
                VARIANT::from(0u32),
                VARIANT::from(0i64),
            ] {
                assert!(accepted(declared, Some(&status)));
            }
        }
    }

    #[test]
    fn exact_or_nearest_supported_level_only() {
        assert!(confirmed(0, 0, &[]));
        assert!(!confirmed(30, 29, &[]));
        assert!(confirmed(31, 30, &[0, 30, 40, 100]));
        assert!(!confirmed(31, 40, &[30, 40]));
        assert!(!confirmed(31, 32, &[30, 40]));
        for n in [30, 40] {
            assert!(confirmed(35, n, &[40, 30]));
        }
    }
}
