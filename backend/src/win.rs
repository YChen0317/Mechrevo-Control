use std::ffi::{CStr, c_void};
use std::io;

pub type Ptr = *mut c_void;
const _: () = assert!(size_of::<Ptr>() == 8);

// Checked against the x64 Windows ABI. Also verify the slots of each COM
// vtable prefix we dereference, even when later SDK slots are omitted.
macro_rules! layout {
    ($ty:ty, $size:literal, $align:literal, $($field:tt = $offset:literal),+ $(,)?) => {
        const _: () = {
            assert!(size_of::<$ty>() == $size);
            assert!(align_of::<$ty>() == $align);
            $(assert!(std::mem::offset_of!($ty, $field) == $offset);)+
        };
    };
}
pub(crate) use layout;
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

#[repr(C)]
#[derive(Default, PartialEq, Eq)]
pub struct Guid(pub u32, pub u16, pub u16, pub [u8; 8]);
layout!(Guid, 16, 4, 0 = 0, 1 = 4, 2 = 6, 3 = 8);

#[repr(C)]
#[derive(Default)]
struct SystemTime {
    year: u16,
    month: u16,
    weekday: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    millis: u16,
}
layout!(
    SystemTime,
    16,
    2,
    year = 0,
    month = 2,
    weekday = 4,
    day = 6,
    hour = 8,
    minute = 10,
    second = 12,
    millis = 14
);

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoCreateGuid(id: *mut Guid) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemTime(fields: *mut SystemTime);
    fn GetSystemDirectoryW(buf: *mut u16, len: u32) -> u32;
    fn LoadLibraryW(name: *const u16) -> Ptr;
    fn GetProcAddress(module: Ptr, name: *const i8) -> Ptr;
    fn FreeLibrary(module: Ptr) -> i32;
}

pub fn instance() -> io::Result<String> {
    let mut g = Guid::default();
    if unsafe { CoCreateGuid(&mut g) } < 0 {
        return Err(io::Error::other("CoCreateGuid failed"));
    }
    Ok(g.to_string())
}
impl std::fmt::Display for Guid {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Guid(a, b, c, [d, e, f, h, i, j, k, l]) = self;
        write!(
            out,
            "{a:08x}-{b:04x}-{c:04x}-{d:02x}{e:02x}-{f:02x}{h:02x}{i:02x}{j:02x}{k:02x}{l:02x}"
        )
    }
}

pub fn timestamp() -> String {
    let mut t = SystemTime::default();
    unsafe { GetSystemTime(&mut t) };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        t.year, t.month, t.day, t.hour, t.minute, t.second, t.millis
    )
}

pub struct Library(Ptr);
impl Library {
    pub fn system(file: &str) -> Option<Self> {
        let mut path = vec![0; 260];
        let n = unsafe { GetSystemDirectoryW(path.as_mut_ptr(), path.len() as u32) } as usize;
        if n == 0 || n >= path.len() {
            return None;
        }
        path.truncate(n);
        path.push(b'\\' as u16);
        path.extend(wide(file));
        let p = unsafe { LoadLibraryW(path.as_ptr()) };
        if p.is_null() { None } else { Some(Self(p)) }
    }

    // Caller supplies the export's exact ABI and keeps the DLL alive through its last call.
    pub unsafe fn proc<T: Copy>(&self, name: &CStr) -> Option<T> {
        let p = unsafe { GetProcAddress(self.0, name.as_ptr()) };
        if p.is_null() {
            None
        } else {
            Some(unsafe { std::mem::transmute_copy(&p) })
        }
    }
}
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            FreeLibrary(self.0);
        }
    }
}
