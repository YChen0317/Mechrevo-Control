use crate::{
    fault::{Fault, Result},
    win::{Ptr, wide},
};
use std::{
    fs::{File, OpenOptions},
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::{Path, PathBuf},
    ptr::null_mut,
};

#[repr(C)]
struct Security {
    length: u32,
    descriptor: Ptr,
    inherit: i32,
}
#[repr(C)]
#[derive(Default)]
struct Info {
    attributes: u32,
    times: [u32; 6],
    volume: u32,
    size: [u32; 2],
    links: u32,
    index: [u32; 2],
}
crate::win::layout!(Info, 52, 4, attributes = 0, links = 40);
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateDirectoryW(path: *const u16, security: *const Security) -> i32;
    fn GetFileInformationByHandle(file: Ptr, info: *mut Info) -> i32;
    fn LocalFree(p: Ptr) -> Ptr;
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
}
#[link(name = "advapi32")]
unsafe extern "system" {
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        s: *const u16,
        revision: u32,
        sd: *mut Ptr,
        size: *mut u32,
    ) -> i32;
    fn GetSecurityInfo(
        file: Ptr,
        kind: u32,
        info: u32,
        owner: *mut Ptr,
        group: *mut Ptr,
        dacl: *mut Ptr,
        sacl: *mut Ptr,
        sd: *mut Ptr,
    ) -> u32;
    fn GetAce(acl: Ptr, index: u32, ace: *mut Ptr) -> i32;
    fn IsValidAcl(acl: Ptr) -> i32;
    fn IsValidSid(sid: Ptr) -> i32;
    fn EqualSid(left: Ptr, right: Ptr) -> i32;
}
struct Descriptor(Ptr);
impl Drop for Descriptor {
    fn drop(&mut self) {
        unsafe {
            LocalFree(self.0);
        }
    }
}
fn trusted(sid: Ptr) -> bool {
    let mut system = [0x101u32, 0x05000000, 18];
    let mut admins = [0x201u32, 0x05000000, 32, 544];
    let mut installer = [
        0x601u32, 0x05000000, 80, 956008885, 3418522649, 1831038044, 1853292631, 2271478464,
    ];
    !sid.is_null()
        && unsafe {
            IsValidSid(sid) != 0
                && (EqualSid(sid, system.as_mut_ptr().cast()) != 0
                    || EqualSid(sid, admins.as_mut_ptr().cast()) != 0
                    || EqualSid(sid, installer.as_mut_ptr().cast()) != 0)
        }
}
fn secure(file: &File) -> bool {
    let mut descriptor = Descriptor(null_mut());
    let (mut owner, mut dacl) = (null_mut(), null_mut());
    // Use the same trusted owners and file/directory write mask as InstallerCore.
    unsafe {
        if GetSecurityInfo(
            file.as_raw_handle(),
            1,
            5,
            &mut owner,
            null_mut(),
            &mut dacl,
            null_mut(),
            &mut descriptor.0,
        ) != 0
        {
            return false;
        }
        permits_backup(owner, dacl)
    }
}
// Both pointers borrow a descriptor kept alive by the caller.
unsafe fn permits_backup(owner: Ptr, dacl: Ptr) -> bool {
    unsafe {
        if !trusted(owner) || dacl.is_null() || IsValidAcl(dacl) == 0 {
            return false;
        }
        let count = dacl.cast::<u16>().add(2).read_unaligned();
        for index in 0..u32::from(count) {
            let mut ace = null_mut();
            if GetAce(dacl, index, &mut ace) == 0 || ace.is_null() {
                return false;
            }
            let p = ace.cast::<u8>();
            if *p == 1 || *p.add(1) & 8 != 0 {
                continue;
            } // deny or inherit-only
            if *p != 0 || p.add(2).cast::<u16>().read_unaligned() < 16 {
                return false;
            }
            if p.add(4).cast::<u32>().read_unaligned() & 0x500d0156 != 0
                && !trusted(p.add(8).cast())
            {
                return false;
            }
        }
    }
    true
}
pub(super) fn check(file: &File, directory: bool, protected: bool) -> Result<()> {
    let mut info = Info::default();
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
        || info.attributes & 0x400 != 0
        || (info.attributes & 0x10 != 0) != directory
        || (!directory && info.links != 1)
        || protected && !secure(file)
    {
        return Err(Fault::Backup);
    }
    Ok(())
}
fn path16(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}
const RECORD_DIRECTORY: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)";
fn security_descriptor(sddl: &str) -> std::io::Result<Descriptor> {
    let mut d = Descriptor(null_mut());
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wide(sddl).as_ptr(),
            1,
            &mut d.0,
            null_mut(),
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error());
    }
    Ok(d)
}
fn create_directory(path: &Path, sddl: &str) -> std::io::Result<()> {
    let d = security_descriptor(sddl)?;
    let sa = Security {
        length: size_of::<Security>() as u32,
        descriptor: d.0,
        inherit: 0,
    };
    if unsafe { CreateDirectoryW(path16(path).as_ptr(), &sa) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}
pub(super) fn program_data() -> Option<PathBuf> {
    // Called only from the SCM service process, never from a client token.
    let root = PathBuf::from(std::env::var_os("ProgramData")?);
    if !root.is_absolute() || root.to_string_lossy().starts_with('\\') {
        return None;
    }
    let root = root.join("MechrevoControl");
    if !root.exists()
        && let Err(e) = create_directory(&root, RECORD_DIRECTORY)
        && e.kind() != std::io::ErrorKind::AlreadyExists
    {
        return None;
    }
    Some(root)
}
pub(super) fn directory(path: &Path, protected: bool) -> Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .share_mode(3)
        .custom_flags(0x02200000)
        .open(path)
        .map_err(|_| Fault::Backup)?;
    check(&file, true, protected)?;
    Ok(file)
}
pub(super) fn publish(from: &Path, to: &Path) -> Result<()> {
    // MOVEFILE_WRITE_THROUGH, without REPLACE_EXISTING. A recovery file must
    // survive any race between the absence check and this atomic installation.
    if unsafe { MoveFileExW(path16(from).as_ptr(), path16(to).as_ptr(), 8) } == 0 {
        return Err(Fault::Backup);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn GetSecurityDescriptorOwner(d: Ptr, owner: *mut Ptr, defaulted: *mut i32) -> i32;
        fn GetSecurityDescriptorDacl(
            d: Ptr,
            present: *mut i32,
            acl: *mut Ptr,
            defaulted: *mut i32,
        ) -> i32;
        fn CheckTokenMembership(token: Ptr, sid: Ptr, out: *mut i32) -> i32;
    }
    // Inspect self-relative descriptors in memory. Never grant test users
    // actual access to the production record or to any existing directory.
    fn accepted(sddl: &str) -> bool {
        let d = security_descriptor(sddl).unwrap();
        let (mut owner, mut acl) = (null_mut(), null_mut());
        let (mut present, mut defaulted) = (0, 0);
        unsafe {
            assert_ne!(
                GetSecurityDescriptorOwner(d.0, &mut owner, &mut defaulted),
                0
            );
            assert_ne!(
                GetSecurityDescriptorDacl(d.0, &mut present, &mut acl, &mut defaulted),
                0
            );
            present != 0 && permits_backup(owner, acl)
        }
    }
    #[test]
    fn legacy_system_and_admin_owners_and_inherited_read_only_acl() {
        for owner in [
            "SY",
            "BA",
            "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464",
        ] {
            assert!(accepted(&format!("O:{owner}{RECORD_DIRECTORY}")));
        }
        assert!(accepted("O:SYD:P(D;;GW;;;BU)(A;;FA;;;SY)(A;;FR;;;BU)"));
        for owner in ["WD", "BU", "IU", "AU"] {
            assert!(!accepted(&format!("O:{owner}{RECORD_DIRECTORY}")));
        }
        assert!(!accepted("O:SYG:BA"));
        assert!(!accepted("O:SYD:NO_ACCESS_CONTROL"));
    }
    #[test]
    fn rejects_each_untrusted_directory_or_file_mutation_right() {
        for right in [
            "FA", "GW", "GA", "WD", "WO", "SD", "0x02", "0x04", "0x10", "0x40", "0x100",
        ] {
            let sddl = format!("O:BAD:P(A;;FA;;;SY)(A;;{right};;;BU)");
            assert!(!accepted(&sddl), "unexpected write permission for {right}");
        }
    }
    #[test]
    fn protected_directory_handle_rejects_extra_owner_rights_and_prevents_rename() {
        let temp =
            std::env::temp_dir().join(format!("MechrevoTest.{}", crate::win::instance().unwrap()));
        let moved = temp.with_extension(format!("{}.moved", crate::win::instance().unwrap()));
        let mut admins = [0x201u32, 0x05000000, 32, 544];
        let mut elevated = 0;
        assert_ne!(
            unsafe { CheckTokenMembership(null_mut(), admins.as_mut_ptr().cast(), &mut elevated) },
            0
        );
        // Standard users can create their own directory, but cannot make it
        // trusted merely by granting Administrators and SYSTEM access.
        let owner = if elevated != 0 { "O:BA" } else { "" };
        let sddl = format!("{owner}{RECORD_DIRECTORY}(A;OICI;FA;;;OW)");
        create_directory(&temp, &sddl).unwrap();
        assert!(directory(&temp, true).is_err());
        let pinned = directory(&temp, false).unwrap();
        assert!(std::fs::rename(&temp, &moved).is_err());
        drop(pinned);
        std::fs::remove_dir(&temp).unwrap();
        if elevated != 0 {
            create_directory(&temp, &format!("O:BA{RECORD_DIRECTORY}")).unwrap();
            let keep = directory(&temp, true).unwrap();
            assert!(std::fs::rename(&temp, &moved).is_err());
            drop(keep);
            std::fs::remove_dir(&temp).unwrap();
        }
    }
}
