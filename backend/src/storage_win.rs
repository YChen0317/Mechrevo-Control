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
            || !trusted(owner)
            || dacl.is_null()
            || IsValidAcl(dacl) == 0
        {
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
pub(super) fn program_data() -> Option<PathBuf> {
    // Called only from the SCM service process, never from a client token.
    let root = PathBuf::from(std::env::var_os("ProgramData")?);
    if !root.is_absolute() || root.to_string_lossy().starts_with('\\') {
        return None;
    }
    let root = root.join("MechrevoControl");
    if !root.exists() {
        let sddl = wide("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;0x1200a9;;;BU)");
        let mut d = Descriptor(null_mut());
        unsafe {
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                1,
                &mut d.0,
                null_mut(),
            ) == 0
            {
                return None;
            }
            let sa = Security {
                length: size_of::<Security>() as u32,
                descriptor: d.0,
                inherit: 0,
            };
            if CreateDirectoryW(path16(&root).as_ptr(), &sa) == 0
                && std::io::Error::last_os_error().raw_os_error() != Some(183)
            {
                return None;
            }
        }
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
