use super::kernel::err;
use crate::{clock, protocol::Result};
use std::{fs::File, io::Write, path::PathBuf};
use windows::{
    Win32::{
        Foundation::*,
        System::{Com::CoTaskMemFree, Registry::*},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, PCWSTR, w},
};

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("MechrevoControl");
fn command() -> Result<String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let tray = exe.with_file_name("MechrevoTray.exe");
    if tray.is_file() {
        Ok(format!("\"{}\"", tray.display()))
    } else {
        Ok(format!("\"{}\" --minimized", exe.display()))
    }
}
fn run_value() -> Result<Option<String>> {
    let mut units = vec![0u16; 32768];
    let mut size = units.len() as u32 * 2;
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            NAME,
            RRF_RT_REG_SZ,
            None,
            Some(units.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if code == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    code.ok().map_err(err)?;
    if size < 2 || !size.is_multiple_of(2) || size as usize > units.len() * 2 {
        return Err("自启注册表内容无效".into());
    }
    String::from_utf16(&units[..size as usize / 2 - 1])
        .map(Some)
        .map_err(|e| e.to_string())
}
pub fn startup() -> Option<bool> {
    let expected = command().ok()?;
    Some(
        run_value()
            .ok()?
            .is_some_and(|s| s.eq_ignore_ascii_case(&expected)),
    )
}
pub fn set_startup(on: bool, expected: Option<bool>, valid: &dyn Fn() -> bool) -> Result<()> {
    let original = run_value()?;
    let wanted = command()?;
    let active = original
        .as_ref()
        .is_some_and(|s| s.eq_ignore_ascii_case(&wanted));
    if Some(active) != expected || !valid() {
        return Err("自启项已改变，请刷新".into());
    }
    if active == on {
        return Ok(());
    }
    unsafe {
        if on {
            let value = HSTRING::from(wanted);
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN,
                NAME,
                REG_SZ.0,
                Some(value.as_ptr().cast()),
                (value.len() as u32 + 1) * 2,
            )
            .ok()
            .map_err(err)?;
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME)
                .ok()
                .map_err(err)?;
        }
    }
    if startup() != Some(on) {
        return Err("自启设置读回失败".into());
    }
    Ok(())
}
pub fn settings(uri: &str) -> Result<()> {
    let target = match uri {
        "ms-settings:network-wifi" => w!("ms-settings:network-wifi"),
        "ms-settings:bluetooth" => w!("ms-settings:bluetooth"),
        _ => return Err("不支持的系统设置地址".into()),
    };
    let r = unsafe { ShellExecuteW(None, w!("open"), target, None, None, SW_SHOWNORMAL) };
    if r.0 as usize <= 32 {
        return Err("无法打开 Windows 设置".into());
    }
    Ok(())
}
pub fn export(report: &str) -> Result<PathBuf> {
    let desktop =
        unsafe { SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None) }.map_err(err)?;
    let folder = unsafe { desktop.to_string() };
    unsafe { CoTaskMemFree(Some(desktop.0.cast())) }
    let path = PathBuf::from(folder.map_err(|e| e.to_string())?).join(format!(
        "MechrevoControl-{}.txt",
        clock::now().replace(':', "-")
    ));
    let mut file = File::create_new(&path).map_err(|e| e.to_string())?;
    file.write_all(report.as_bytes())
        .and_then(|_| file.sync_all())
        .map_err(|e| e.to_string())?;
    Ok(path)
}
