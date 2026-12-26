use super::kernel::Lock;
use crate::{entry::DISPLAY_MUTEX, protocol::Result, session::Session};
use windows::{
    Win32::{
        Graphics::Gdi::*,
        System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
    },
    core::PCWSTR,
};

pub fn ac() -> Option<bool> {
    let mut status = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
    match status.ACLineStatus {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}
fn mode(index: ENUM_DISPLAY_SETTINGS_MODE) -> Option<DEVMODEW> {
    let mut mode = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as u16,
        ..Default::default()
    };
    unsafe { EnumDisplaySettingsW(PCWSTR::null(), index, &mut mode) }
        .as_bool()
        .then_some(mode)
}
fn resolution(m: &DEVMODEW) -> (u32, u32) {
    (m.dmPelsWidth, m.dmPelsHeight)
}
fn rates(current: &DEVMODEW) -> Vec<u32> {
    let mut list = Vec::new();
    for i in 0..4096 {
        let Some(m) = mode(ENUM_DISPLAY_SETTINGS_MODE(i)) else {
            break;
        };
        if resolution(current) == resolution(&m)
            && current.dmBitsPerPel == m.dmBitsPerPel
            && (24..=1000).contains(&m.dmDisplayFrequency)
        {
            list.push(m.dmDisplayFrequency)
        }
    }
    list.sort_unstable();
    list.dedup();
    list
}
pub fn read(s: &mut Session) {
    s.ac = ac();
    if let Some(m) = mode(ENUM_CURRENT_SETTINGS) {
        s.hz = (m.dmDisplayFrequency > 1).then_some(m.dmDisplayFrequency);
        s.resolution = Some(resolution(&m));
        s.rates = rates(&m);
    }
}
pub fn set(
    hz: u32,
    expected: &Session,
    auto: Option<bool>,
    valid: &dyn Fn() -> bool,
) -> Result<()> {
    let _guard = Lock::acquire(DISPLAY_MUTEX, 0)?;
    let available = || mode(ENUM_CURRENT_SETTINGS).ok_or_else(|| "显示模式不可用".to_owned());
    let before = available()?;
    let verify = |m: &DEVMODEW| {
        valid()
            && expected.resolution == Some(resolution(m))
            && expected.hz == Some(m.dmDisplayFrequency)
            && m.dmDeviceName == before.dmDeviceName
            && m.dmBitsPerPel == before.dmBitsPerPel
            && auto.is_none_or(|a| ac() == Some(a))
    };
    if !verify(&before) || !rates(&before).contains(&hz) {
        return Err("分辨率、刷新率或供电已改变".into());
    }
    if before.dmDisplayFrequency == hz {
        return Ok(());
    }
    let mut target = before;
    target.dmDisplayFrequency = hz;
    target.dmFields = DM_DISPLAYFREQUENCY;
    let change = |flags| unsafe {
        ChangeDisplaySettingsExW(PCWSTR::null(), Some(&target), None, flags, None)
    };
    if change(CDS_TEST) != DISP_CHANGE_SUCCESSFUL {
        return Err("驱动拒绝刷新率测试".into());
    }
    if !verify(&available()?) || change(CDS_TYPE(0)) != DISP_CHANGE_SUCCESSFUL {
        return Err("刷新率切换失败或请求已撤销".into());
    }
    let after = available()?;
    if after.dmDisplayFrequency != hz
        || resolution(&after) != resolution(&before)
        || after.dmDeviceName != before.dmDeviceName
        || after.dmBitsPerPel != before.dmBitsPerPel
        || auto.is_some_and(|a| ac() != Some(a))
    {
        return Err("刷新率读回不符".into());
    }
    Ok(())
}
