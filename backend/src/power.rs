//! Native PowrProf bindings. No arbitrary GUID or index enters via the pipe.
use crate::{
    daily::{Backup, Power, SUB_PROCESSOR, Setting, Side, Values, valid_guid},
    fault::{Fault, Result},
    win::{Guid, Ptr},
};
use std::ptr::null_mut;

#[link(name = "powrprof")]
unsafe extern "system" {
    fn PowerGetActiveScheme(root: Ptr, scheme: *mut *mut Guid) -> u32;
    fn PowerReadACValueIndex(
        root: Ptr,
        scheme: *const Guid,
        group: *const Guid,
        setting: *const Guid,
        index: *mut u32,
    ) -> u32;
    fn PowerReadDCValueIndex(
        root: Ptr,
        scheme: *const Guid,
        group: *const Guid,
        setting: *const Guid,
        index: *mut u32,
    ) -> u32;
    fn PowerWriteACValueIndex(
        root: Ptr,
        scheme: *const Guid,
        group: *const Guid,
        setting: *const Guid,
        index: u32,
    ) -> u32;
    fn PowerWriteDCValueIndex(
        root: Ptr,
        scheme: *const Guid,
        group: *const Guid,
        setting: *const Guid,
        index: u32,
    ) -> u32;
    fn PowerSetActiveScheme(root: Ptr, scheme: *const Guid) -> u32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn LocalFree(p: Ptr) -> Ptr;
}
fn check(code: u32) -> Result<()> {
    if code == 0 {
        Ok(())
    } else {
        Err(Fault::Unavailable)
    }
}
fn guid(value: &str) -> Result<Guid> {
    if !valid_guid(value) {
        return Err(Fault::Backup);
    }
    let id = u128::from_str_radix(&value.replace('-', ""), 16).map_err(|_| Fault::Backup)?;
    Ok(Guid(
        (id >> 96) as u32,
        (id >> 80) as u16,
        (id >> 64) as u16,
        (id as u64).to_be_bytes(),
    ))
}
pub struct PowrProf;
impl Power for PowrProf {
    fn active(&self) -> Result<String> {
        let mut p = null_mut();
        unsafe {
            check(PowerGetActiveScheme(null_mut(), &mut p))?;
            if p.is_null() {
                return Err(Fault::Unavailable);
            }
            let scheme = (*p).to_string();
            LocalFree(p.cast());
            Ok(scheme)
        }
    }
    fn read(&self, scheme: &str, setting: Setting) -> Result<Values> {
        let (s, g, k) = (guid(scheme)?, guid(SUB_PROCESSOR)?, guid(setting.guid())?);
        let (mut ac, mut dc) = (0, 0);
        unsafe {
            check(PowerReadACValueIndex(null_mut(), &s, &g, &k, &mut ac))?;
            check(PowerReadDCValueIndex(null_mut(), &s, &g, &k, &mut dc))?;
        }
        Ok(Values { ac, dc })
    }
    fn write(&mut self, b: &Backup, side: Side, index: u32) -> Result<()> {
        let (s, g, k) = (
            guid(&b.scheme)?,
            guid(SUB_PROCESSOR)?,
            guid(b.setting.guid())?,
        );
        let write = match side {
            Side::Ac => PowerWriteACValueIndex,
            Side::Dc => PowerWriteDCValueIndex,
        };
        check(unsafe { write(null_mut(), &s, &g, &k, index) })
    }
    fn activate(&mut self, scheme: &str) -> Result<()> {
        let plan = guid(scheme)?;
        if self.active()? != scheme {
            return Err(Fault::Busy);
        }
        check(unsafe { PowerSetActiveScheme(null_mut(), &plan) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn guid_native_layout_round_trip() {
        for s in [
            SUB_PROCESSOR,
            Setting::LatencyEpp.guid(),
            Setting::LatencyPerf.guid(),
            Setting::Epp.guid(),
        ] {
            assert_eq!(guid(s).unwrap().to_string(), s);
        }
        let Guid(a, b, c, d) = guid(SUB_PROCESSOR).unwrap();
        assert_eq!((a, b, c), (0x54533251, 0x82be, 0x4824));
        assert_eq!(d, [0x96, 0xc1, 0x47, 0xb6, 0x0b, 0x74, 0x0d, 0x00]);
        assert!(guid("invalid").is_err());
    }
    #[test]
    fn windows_aliases_match_native_guids() {
        // Read-only integration check. This external utility does not appear
        // in the shipping service and never changes the runner's power plan.
        let system =
            std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32");
        let output = std::process::Command::new(system.join("powercfg.exe"))
            .arg("/aliases")
            .output()
            .unwrap();
        assert!(output.status.success());
        let aliases = String::from_utf8_lossy(&output.stdout)
            .replace('\0', "")
            .to_ascii_lowercase();
        for (alias, id) in [
            ("sub_processor", SUB_PROCESSOR),
            ("latencyhintepp", Setting::LatencyEpp.guid()),
            ("latencyhintperf", Setting::LatencyPerf.guid()),
            ("perfepp", Setting::Epp.guid()),
        ] {
            let line = aliases
                .lines()
                .find(|l| l.split_whitespace().any(|s| s == alias))
                .unwrap_or_else(|| panic!("Missing Windows alias {alias} in {aliases}"));
            assert!(line.contains(id), "Expected {id} for {alias}, found {line}");
        }
    }
    #[test]
    fn windows_active_scheme_native_read_only() {
        let id = PowrProf.active().unwrap();
        assert!(valid_guid(&id));
        // Server editions can omit individual processor settings.
        for s in Setting::ORDER {
            if let Ok(values) = PowrProf.read(&id, s) {
                assert!(values.ac <= i32::MAX as u32 && values.dc <= i32::MAX as u32);
            }
        }
    }
}
