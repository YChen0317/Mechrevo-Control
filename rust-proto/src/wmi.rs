//! x64 WMI ABI. COM objects are apartment-local and never enter the IPC cache.
use crate::pipe::Event;
use crate::win::{Guid, Ptr, layout, wide};
use std::cell::Cell;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

const WBEM_FLAG_RETURN_IMMEDIATELY: i32 = 0x10;
const WBEM_S_FALSE: Hr = 1;
const WBEM_S_TIMEDOUT: Hr = 0x40004;
const QUERY_TIMEOUT: Duration = Duration::from_secs(1);
const POLL_MS: i32 = 100;
const BIOS: &str = "WUJIE14Max_Dove4_LNL326_MC_OLED_Rev05";
const CLSID: Guid = Guid(
    0x4590f811,
    0x1d3a,
    0x11d0,
    [0x89, 0x1f, 0, 0xaa, 0, 0x4b, 0x2e, 0x24],
);
const IID: Guid = Guid(
    0xdc12a687,
    0x737f,
    0x11cf,
    [0x88, 0x4d, 0, 0xaa, 0, 0x4b, 0x2e, 0x24],
);
type Hr = i32;
type Out = *mut Ptr;
type Str = *const u16;
#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: Ptr, model: u32) -> Hr;
    fn CoUninitialize();
    fn CoInitializeSecurity(
        sd: Ptr,
        count: i32,
        services: Ptr,
        reserved: Ptr,
        auth: u32,
        imp: u32,
        info: Ptr,
        caps: u32,
        reserved2: Ptr,
    ) -> Hr;
    fn CoCreateInstance(
        class: *const Guid,
        outer: Ptr,
        context: u32,
        iid: *const Guid,
        obj: Out,
    ) -> Hr;
    fn CoSetProxyBlanket(
        proxy: Ptr,
        auth: u32,
        authz: u32,
        principal: Str,
        level: u32,
        imp: u32,
        identity: Ptr,
        caps: u32,
    ) -> Hr;
}
#[link(name = "oleaut32")]
unsafe extern "system" {
    fn SysAllocString(s: Str) -> Ptr;
    fn SysStringLen(p: Ptr) -> u32;
    fn SysFreeString(p: Ptr);
    fn VariantClear(v: *mut Variant) -> Hr;
    fn SafeArrayCreateVector(vt: u16, lower: i32, count: u32) -> Ptr;
    fn SafeArrayPutElement(a: Ptr, i: *const i32, v: Ptr) -> Hr;
    fn SafeArrayGetElement(a: Ptr, i: *const i32, v: Ptr) -> Hr;
    fn SafeArrayGetLBound(a: Ptr, dim: u32, i: *mut i32) -> Hr;
    fn SafeArrayGetUBound(a: Ptr, dim: u32, i: *mut i32) -> Hr;
    fn SafeArrayGetDim(a: Ptr) -> u32;
    fn SafeArrayGetElemsize(a: Ptr) -> u32;
}

struct Bstr(Ptr);
impl Bstr {
    fn new(s: &str) -> Option<Self> {
        if s.contains('\0') {
            return None;
        }
        let p = unsafe { SysAllocString(wide(s).as_ptr()) };
        if p.is_null() { None } else { Some(Self(p)) }
    }
    fn ptr(&self) -> Str {
        self.0.cast()
    }
}
impl Drop for Bstr {
    fn drop(&mut self) {
        unsafe { SysFreeString(self.0) }
    }
}

#[repr(C)]
union Payload {
    ptr: Ptr,
    num: u64,
    byte: u8,
    word: u16,
    dword: u32,
    bytes: [u64; 2],
}
#[repr(C)]
struct Variant {
    vt: u16,
    reserved: [u16; 3],
    data: Payload,
}
layout!(Payload, 16, 8, ptr = 0, num = 0, bytes = 0);
layout!(Variant, 24, 8, vt = 0, reserved = 2, data = 8);
impl Drop for Variant {
    fn drop(&mut self) {
        let hr = unsafe { VariantClear(self) };
        if hr < 0 {
            // Ownership after a failed clear is uncertain. Never free the
            // payload separately or try to unlock a provider-owned array.
            use std::io::Write;
            let _ = writeln!(std::io::stderr().lock(), "VariantClear failed: {hr:#010x}");
        }
    }
}
impl Variant {
    fn string(&self) -> Option<String> {
        if self.vt != 8 {
            return None;
        }
        unsafe {
            let p = self.data.ptr;
            if p.is_null() {
                return None;
            }
            let n = SysStringLen(p) as usize;
            if n > 32768 {
                return None;
            }
            String::from_utf16(std::slice::from_raw_parts(p.cast(), n)).ok()
        }
    }
    fn number(&self) -> Option<u64> {
        // WMI marshals CIM_UINT64 as a decimal BSTR and CIM_UINT32 as VT_I4.
        unsafe {
            match self.vt {
                8 => self.string()?.parse().ok(),
                17 => Some(self.data.byte as u64),
                2 | 18 => Some(self.data.word as u64),
                3 | 19 => Some(self.data.dword as u64),
                21 => Some(self.data.num),
                _ => None,
            }
        }
    }
    fn flag(&self) -> Option<bool> {
        if self.vt != 11 {
            return None;
        }
        match unsafe { self.data.word } {
            0 => Some(false),
            u16::MAX => Some(true),
            _ => None,
        }
    }
    fn input(value: u32) -> Option<Self> {
        let p = unsafe { SysAllocString(wide(&value.to_string()).as_ptr()) };
        if p.is_null() {
            return None;
        }
        Some(Self {
            vt: 8,
            reserved: [0; 3],
            data: Payload { ptr: p },
        })
    }
    // Only the fixed read packet from analysis/Get-Dove4PowerMode.ps1.
    // The WMBB getter touches CMS0/CMS1, so do not dispatch that method here.
    fn mode_packet() -> Option<Self> {
        unsafe {
            let p = SafeArrayCreateVector(17, 0, 64);
            if p.is_null() {
                return None;
            }
            let v = Self {
                vt: 0x2011,
                reserved: [0; 3],
                data: Payload { ptr: p },
            };
            let mut bytes = [0u8; 64];
            bytes[..2].copy_from_slice(&[3, 9]);
            for (i, b) in bytes.iter_mut().enumerate() {
                if SafeArrayPutElement(p, &(i as i32), std::ptr::from_mut(b).cast()) < 0 {
                    return None;
                }
            }
            Some(v)
        }
    }
    fn mode(&self) -> Option<&'static str> {
        if self.vt != 0x2011 {
            return None;
        }
        unsafe {
            let p = self.data.ptr;
            let (mut lo, mut hi) = (0, 0);
            if p.is_null()
                || SafeArrayGetDim(p) != 1
                || SafeArrayGetElemsize(p) != 1
                || SafeArrayGetLBound(p, 1, &mut lo) < 0
                || SafeArrayGetUBound(p, 1, &mut hi) < 0
                || lo != 0
                || !(3..=63).contains(&hi)
            {
                return None;
            }
            let mut bytes = [0u8; 2];
            for (i, b) in bytes.iter_mut().enumerate() {
                if SafeArrayGetElement(p, &(i as i32), std::ptr::from_mut(b).cast()) < 0 {
                    return None;
                }
            }
            match bytes {
                [0, 1] => Some("balanced"),
                [0, 2] => Some("performance"),
                _ => None,
            }
        }
    }
}

// wbemcli.h vtables. Reserved slots are never invoked. All begin with IUnknown.
#[repr(C)]
struct Unknown {
    unused: [Ptr; 2],
    release: unsafe extern "system" fn(Ptr) -> u32,
}
#[repr(C)]
struct Locator {
    base: Unknown,
    connect: unsafe extern "system" fn(Ptr, Str, Str, Str, Str, i32, Str, Ptr, Out) -> Hr,
}
#[repr(C)]
struct Services {
    base: Unknown,
    unused: [Ptr; 3],
    get_object: unsafe extern "system" fn(Ptr, Str, i32, Ptr, Out, Out) -> Hr, // 6
    unused2: [Ptr; 13],
    query: unsafe extern "system" fn(Ptr, Str, Str, i32, Ptr, Out) -> Hr, // 20
    unused3: [Ptr; 3],
    exec: unsafe extern "system" fn(Ptr, Str, Str, i32, Ptr, Ptr, Out, Out) -> Hr, // 24
}
#[repr(C)]
struct Enumerator {
    base: Unknown,
    reset: Ptr,
    next: unsafe extern "system" fn(Ptr, i32, u32, Out, *mut u32) -> Hr,
}
#[repr(C)]
struct Object {
    base: Unknown,
    qualifiers: Ptr,
    get: unsafe extern "system" fn(Ptr, Str, i32, *mut Variant, Ptr, Ptr) -> Hr, // 4
    put: unsafe extern "system" fn(Ptr, Str, i32, *mut Variant, i32) -> Hr,
    unused: [Ptr; 9],
    spawn: unsafe extern "system" fn(Ptr, i32, Out) -> Hr, // 15
    unused2: [Ptr; 3],
    method: unsafe extern "system" fn(Ptr, Str, i32, Out, Out) -> Hr, // 19
}
#[repr(C)]
struct CallResult {
    base: Unknown,
    result: unsafe extern "system" fn(Ptr, i32, Out) -> Hr,
}
layout!(Unknown, 24, 8, release = 16);
layout!(Locator, 32, 8, connect = 24);
layout!(Services, 200, 8, get_object = 48, query = 160, exec = 192);
layout!(Enumerator, 40, 8, next = 32);
layout!(
    Object,
    160,
    8,
    get = 32,
    put = 40,
    spawn = 120,
    method = 152
);
layout!(CallResult, 32, 8, result = 24);

struct Com<V>(*mut *const V);
impl<V> Com<V> {
    // Adopt every returned reference before inspecting HRESULT or row count.
    fn receive(call: impl FnOnce(Out) -> Hr) -> (Hr, Option<Self>) {
        let mut p: Ptr = null_mut();
        let hr = call(&mut p);
        (hr, (!p.is_null()).then(|| Self(p.cast())))
    }
    fn out(call: impl FnOnce(Out) -> Hr) -> Option<Self> {
        let (hr, obj) = Self::receive(call);
        let obj = obj?;
        (hr == 0).then_some(obj)
    }
    fn ptr(&self) -> Ptr {
        self.0.cast()
    }
    fn vt(&self) -> &V {
        unsafe { &**self.0 }
    }
}
impl<V> Drop for Com<V> {
    fn drop(&mut self) {
        unsafe {
            let unknown = &*(*self.0).cast::<Unknown>();
            (unknown.release)(self.ptr());
        }
    }
}
struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
impl Apartment {
    fn init() -> Option<Self> {
        unsafe {
            if CoInitializeEx(null_mut(), 0) < 0 {
                return None;
            }
            let apt = Self;
            let hr = CoInitializeSecurity(
                null_mut(),
                -1,
                null_mut(),
                null_mut(),
                0,
                3,
                null_mut(),
                0,
                null_mut(),
            );
            if hr < 0 && hr as u32 != 0x80010119 {
                return None;
            } // RPC_E_TOO_LATE
            Some(apt)
        }
    }
}
impl Com<Locator> {
    fn connect(&self, ns: &str) -> Option<Com<Services>> {
        let ns = Bstr::new(ns)?;
        unsafe {
            let s = Com::<Services>::out(|out| {
                (self.vt().connect)(
                    self.ptr(),
                    ns.ptr(),
                    null(),
                    null(),
                    null(),
                    0x80,
                    null(),
                    null_mut(),
                    out,
                )
            })?;
            if CoSetProxyBlanket(s.ptr(), 10, 0, null(), 3, 3, null_mut(), 0) < 0 {
                return None;
            }
            Some(s)
        }
    }
}
impl Com<Object> {
    fn get(&self, name: &str) -> Option<Variant> {
        let mut v = Variant {
            vt: 0,
            reserved: [0; 3],
            data: Payload { bytes: [0; 2] },
        };
        let hr = unsafe {
            (self.vt().get)(
                self.ptr(),
                wide(name).as_ptr(),
                0,
                &mut v,
                null_mut(),
                null_mut(),
            )
        };
        (hr == 0).then_some(v)
    }
}

enum Getter {
    Fan1,
    Fan2,
    Temperature,
    Vbus,
    Mode,
}
// A single absolute budget spans enumeration, class lookup and method result.
// Broken sessions reject all later queries until the sampler rebuilds them.
struct Query<'a> {
    stop: &'a Event,
    broken: &'a Cell<bool>,
    deadline: Instant,
}

impl<'a> Query<'a> {
    fn new(stop: &'a Event, broken: &'a Cell<bool>) -> Self {
        Self {
            stop,
            broken,
            deadline: Instant::now() + QUERY_TIMEOUT,
        }
    }

    fn check(&self) -> Option<Duration> {
        if self.stop.signaled() || self.broken.get() {
            return None;
        }
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            self.broken.set(true);
            return None;
        }
        Some(left)
    }

    fn failed(&self, hr: Hr) {
        // A missing optional class, object or method is local to that channel.
        if !matches!(hr as u32, 0x80041002 | 0x8004100c | 0x80041010 | 0x8004102e) {
            self.broken.set(true);
        }
    }

    fn begin<V>(&self, call: impl FnOnce(Out) -> Hr) -> Option<Com<V>> {
        self.check()?;
        let (hr, obj) = Com::receive(call);
        match (hr, obj) {
            (0, Some(obj)) => Some(obj),
            _ => {
                self.failed(hr);
                None
            }
        }
    }

    fn poll<T>(&self, mut step: impl FnMut(i32) -> Result<T, Hr>) -> Option<T> {
        loop {
            let ms = self.check()?.as_millis().clamp(1, POLL_MS as u128) as i32;
            match step(ms) {
                Ok(value) => {
                    self.check()?;
                    return Some(value);
                }
                Err(WBEM_S_TIMEDOUT) => continue,
                Err(hr) => {
                    self.failed(hr);
                    return None;
                }
            }
        }
    }

    fn result(&self, call: Com<CallResult>) -> Option<Com<Object>> {
        self.poll(|ms| {
            let (hr, obj) = Com::receive(|out| unsafe { (call.vt().result)(call.ptr(), ms, out) });
            match (hr, obj) {
                (0, Some(obj)) => Ok(obj),
                (WBEM_S_TIMEDOUT, Some(_)) => Err(E_UNEXPECTED),
                _ => Err(hr),
            }
        })
    }
}

const E_UNEXPECTED: Hr = 0x8000ffffu32 as Hr;

// Next requests one object. The only valid empty replies are EOF and timeout.
fn next_row<T>(hr: Hr, n: u32, row: Option<T>) -> Result<Option<T>, Hr> {
    match (hr, n, row) {
        (0, 1, Some(row)) => Ok(Some(row)),
        (WBEM_S_FALSE, 0, None) => Ok(None),
        (WBEM_S_TIMEDOUT, 0, None) => Err(WBEM_S_TIMEDOUT),
        (hr, _, _) if hr < 0 => Err(hr),
        _ => Err(E_UNEXPECTED),
    }
}

impl Com<Enumerator> {
    fn next(&self, q: &Query) -> Option<Option<Com<Object>>> {
        q.poll(|ms| {
            let mut n = 0;
            let (hr, row) =
                Com::receive(|out| unsafe { (self.vt().next)(self.ptr(), ms, 1, out, &mut n) });
            next_row(hr, n, row)
        })
    }
}

fn unique<T>(mut next: impl FnMut() -> Option<Option<T>>) -> Option<T> {
    let row = next()??;
    next()?.is_none().then_some(row)
}

impl Com<Services> {
    fn row(&self, q: &Query, query: &str, require_unique: bool) -> Option<Com<Object>> {
        let lang = Bstr::new("WQL")?;
        let query = Bstr::new(query)?;
        let rows: Com<Enumerator> = q.begin(|out| unsafe {
            (self.vt().query)(
                self.ptr(),
                lang.ptr(),
                query.ptr(),
                0x120 | WBEM_FLAG_RETURN_IMMEDIATELY,
                null_mut(),
                out,
            )
        })?;
        if require_unique {
            unique(|| rows.next(q))
        } else {
            rows.next(q)?
        }
    }

    // The enum is the entire firmware API. No IPC string is ever used as a
    // class, method, object path, selector, or input buffer.
    fn read(&self, q: &Query, getter: Getter) -> Option<Variant> {
        let (class, name, selector) = match getter {
            Getter::Fan1 => ("EmdAcpi_FanControl", "GetFanSpeed", Some(1)),
            Getter::Fan2 => ("EmdAcpi_FanControl", "GetFanSpeed", Some(2)),
            Getter::Temperature => ("EmdAcpi_ECInformation", "GetCpuTemperature", Some(0x62)),
            Getter::Vbus => ("EmdAcpi_GetTypeCVBUS", "GetTypeCVbus", Some(0)),
            Getter::Mode => ("OemWMIMethod", "OemWMIfun", None),
        };
        let row = self.row(q, &format!("SELECT * FROM {class} WHERE Active=TRUE"), true)?;
        if !row.get("Active")?.flag()? {
            return None;
        }
        let path = row.get("__RELPATH")?.string()?;
        if !path.split_once('.')?.0.eq_ignore_ascii_case(class) {
            return None;
        }
        let path = Bstr::new(&path)?;
        let class = Bstr::new(class)?;
        let name = Bstr::new(name)?;
        let (key, mut value, field) = match selector {
            Some(n) => ("Data", Variant::input(n)?, "Data"),
            None => ("u8Input", Variant::mode_packet()?, "u8Output"),
        };
        let output = unsafe {
            let cls = q.result(q.begin(|out| {
                (self.vt().get_object)(
                    self.ptr(),
                    class.ptr(),
                    WBEM_FLAG_RETURN_IMMEDIATELY,
                    null_mut(),
                    null_mut(),
                    out,
                )
            })?)?;
            let sig = Com::<Object>::out(|out| {
                (cls.vt().method)(cls.ptr(), name.ptr(), 0, out, null_mut())
            })?;
            let input = Com::<Object>::out(|out| (sig.vt().spawn)(sig.ptr(), 0, out))?;
            // Put only fills the in-memory __PARAMETERS instance.
            if (input.vt().put)(input.ptr(), wide(key).as_ptr(), 0, &mut value, 0) < 0 {
                return None;
            }
            let call = q.begin(|out| {
                (self.vt().exec)(
                    self.ptr(),
                    path.ptr(),
                    name.ptr(),
                    WBEM_FLAG_RETURN_IMMEDIATELY,
                    null_mut(),
                    input.ptr(),
                    null_mut(),
                    out,
                )
            })?;
            q.result(call)?
        };
        if !output.get("ReturnValue")?.flag()? {
            return None;
        }
        output.get(field)
    }
}

#[derive(Default)]
pub struct Raw {
    pub fan1: Option<u32>,
    pub fan2: Option<u32>,
    pub ec: Option<u32>,
    pub vbus: Option<u32>,
    pub mode: Option<&'static str>,
}
pub struct Wmi<'a> {
    service: Com<Services>,
    stop: &'a Event,
    broken: Cell<bool>,
    pub model: Option<String>,
    bios: Option<String>,
    // Field order releases the service before CoUninitialize.
    _apt: Apartment,
}
fn channel(data: u64, mask: u32) -> Option<u32> {
    (data & 255 == 0).then_some((data >> 16) as u32 & mask)
}
fn verified(model: Option<&str>, bios: Option<&str>) -> bool {
    model.is_some_and(|s| !s.trim().is_empty()) && bios == Some(BIOS)
}

impl<'a> Wmi<'a> {
    pub fn start(stop: &'a Event) -> Option<Self> {
        if stop.signaled() {
            return None;
        }
        let apt = Apartment::init()?;
        let locator = Com::<Locator>::out(|out| unsafe {
            CoCreateInstance(&CLSID, null_mut(), 1, &IID, out)
        })?;
        if stop.signaled() {
            return None;
        }
        let cim = locator.connect(r"ROOT\CIMV2");
        let failed = Cell::new(false);
        let identity = |query, field| {
            cim.as_ref()?
                .row(&Query::new(stop, &failed), query, true)?
                .get(field)?
                .string()
                .filter(|s| !s.trim().is_empty())
        };
        let model = identity("SELECT Model FROM Win32_ComputerSystem", "Model");
        let bios = identity(
            "SELECT SMBIOSBIOSVersion FROM Win32_BIOS",
            "SMBIOSBIOSVersion",
        );
        drop(cim);
        if stop.signaled() {
            return None;
        }
        let service = locator.connect(r"ROOT\WMI")?;
        drop(locator);
        Some(Self {
            service,
            stop,
            broken: Cell::new(false),
            model,
            bios,
            _apt: apt,
        })
    }

    pub fn needs_rebuild(&self) -> bool {
        self.broken() || self.model.is_none() || self.bios.is_none()
    }

    pub fn broken(&self) -> bool {
        self.broken.get()
    }

    fn query(&self) -> Query<'_> {
        Query::new(self.stop, &self.broken)
    }

    pub fn battery(&self, class: &str, key: &str) -> Option<u32> {
        let row = self.service.row(
            &self.query(),
            &format!("SELECT {key} FROM {class} WHERE Active=TRUE"),
            false,
        )?;
        let n = row.get(key)?.number()?;
        (n <= i32::MAX as u64).then_some(n as u32)
    }

    pub fn rate(&self) -> Option<f64> {
        let row = self.service.row(
            &self.query(),
            "SELECT Charging, Discharging, ChargeRate, DischargeRate FROM BatteryStatus WHERE Active=TRUE",
            false,
        )?;
        let charging = row.get("Charging")?.flag()?;
        let discharging = row.get("Discharging")?.flag()?;
        let (key, sign) = if charging {
            ("ChargeRate", 1.)
        } else if discharging {
            ("DischargeRate", -1.)
        } else {
            return Some(0.);
        };
        let n = row.get(key)?.number()?;
        (n < u32::MAX as u64).then_some(sign * n as f64 / 1000.)
    }

    pub fn dove4(&self) -> Raw {
        if !verified(self.model.as_deref(), self.bios.as_deref()) || self.broken.get() {
            return Raw::default();
        }
        let read =
            |getter, mask| channel(self.service.read(&self.query(), getter)?.number()?, mask);
        let raw = Raw {
            fan1: read(Getter::Fan1, 0xffff),
            fan2: read(Getter::Fan2, 0xffff),
            ec: read(Getter::Temperature, 255),
            vbus: read(Getter::Vbus, 255),
            mode: self
                .service
                .read(&self.query(), Getter::Mode)
                .and_then(|v| v.mode()),
        };
        if self.broken.get() {
            Raw::default()
        } else {
            raw
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_canonical_variant_bools_are_flags() {
        for (vt, word, expected) in [
            (11, 0, Some(false)),
            (11, u16::MAX, Some(true)),
            (11, 1, None),
            (11, 2, None),
            (17, 1, None),
            (3, 0, None),
            (19, 7, None),
        ] {
            let v = Variant {
                vt,
                reserved: [0; 3],
                data: Payload { num: word as u64 },
            };
            assert_eq!(v.flag(), expected);
        }
        assert_eq!(Variant::input(1).unwrap().flag(), None);
    }

    #[test]
    fn next_validates_all_outputs_and_releases_rejected_references() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static RELEASES: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "system" fn release(_: Ptr) -> u32 {
            RELEASES.fetch_add(1, Ordering::SeqCst);
            0
        }
        let vt = Unknown {
            unused: [null_mut(); 2],
            release,
        };
        let mut interface = &raw const vt;
        for (hr, count) in [
            (0, 0),
            (0, 2),
            (WBEM_S_FALSE, 1),
            (WBEM_S_TIMEDOUT, 0),
            (-1, 1),
            (0, 1),
        ] {
            let before = RELEASES.load(Ordering::SeqCst);
            let (hr, row) = Com::<Unknown>::receive(|out| {
                unsafe { *out = (&raw mut interface).cast() };
                hr
            });
            let result = next_row(hr, count, row);
            assert_eq!(matches!(result, Ok(Some(_))), hr == 0 && count == 1);
            drop(result);
            assert_eq!(RELEASES.load(Ordering::SeqCst), before + 1);
        }
        assert_eq!(next_row::<()>(0, 1, None), Err(E_UNEXPECTED));
        assert_eq!(next_row::<()>(WBEM_S_FALSE, 0, None), Ok(None));
        assert_eq!(
            next_row::<()>(WBEM_S_TIMEDOUT, 0, None),
            Err(WBEM_S_TIMEDOUT)
        );
    }

    #[test]
    fn oem_requires_one_row_and_conclusive_end() {
        for (rows, expected) in [
            (vec![None], None),
            (vec![Some(1)], None), // failure or deadline while checking the second row
            (vec![Some(1), Some(2)], None),
            (vec![Some(1), None], Some(1)),
        ] {
            let mut rows = rows.into_iter();
            assert_eq!(unique(|| rows.next()), expected);
        }
    }

    #[test]
    fn oem_requires_fresh_identity_and_exact_bios() {
        assert!(verified(Some("Dove4"), Some(BIOS)));
        assert!(!verified(None, Some(BIOS)));
        assert!(!verified(Some(" "), Some(BIOS)));
        assert!(!verified(Some("Dove4"), None));
        assert!(!verified(Some("Dove4"), Some(&format!("{BIOS}x"))));
    }

    #[test]
    fn poll_retries_only_timeouts_and_observes_stop() {
        let stop = Event::new().unwrap();
        let broken = Cell::new(false);
        let q = Query::new(&stop, &broken);
        let mut n = 0;
        assert_eq!(
            q.poll(|ms| {
                assert!((1..=100).contains(&ms));
                n += 1;
                if n == 1 { Err(WBEM_S_TIMEDOUT) } else { Ok(42) }
            }),
            Some(42)
        );
        assert_eq!(
            q.poll::<()>(|_| {
                stop.set();
                Err(WBEM_S_TIMEDOUT)
            }),
            None
        );
        assert!(q.begin::<Unknown>(|_| panic!("query after stop")).is_none());
        assert!(!broken.get());
    }

    #[test]
    fn semisynchronous_result_releases_call_and_rejects_late_objects() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static RELEASES: AtomicUsize = AtomicUsize::new(0);
        static POLLS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "system" fn release(_: Ptr) -> u32 {
            RELEASES.fetch_add(1, Ordering::SeqCst);
            0
        }
        unsafe extern "system" fn result(this: Ptr, ms: i32, out: Out) -> Hr {
            if !(1..=POLL_MS).contains(&ms) {
                return E_UNEXPECTED;
            }
            if POLLS.fetch_add(1, Ordering::SeqCst) == 1 {
                // A non-null reference accompanying a timeout must be
                // released, never used as a class or method result.
                unsafe { *out = this };
            }
            WBEM_S_TIMEDOUT
        }
        let vt = CallResult {
            base: Unknown {
                unused: [null_mut(); 2],
                release,
            },
            result,
        };
        let mut interface = &raw const vt;
        let stop = Event::new().unwrap();
        let broken = Cell::new(false);
        let q = Query::new(&stop, &broken);
        assert!(q.result(Com(&raw mut interface)).is_none());
        assert!(broken.get());
        assert_eq!(POLLS.load(Ordering::SeqCst), 2);
        assert_eq!(RELEASES.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn deadline_or_transport_failure_invalidates_session() {
        let stop = Event::new().unwrap();
        let broken = Cell::new(false);
        let mut q = Query::new(&stop, &broken);
        q.deadline = Instant::now();
        assert_eq!(q.poll::<()>(|_| panic!("expired")), None);
        assert!(broken.get());
        broken.set(false);
        let q = Query::new(&stop, &broken);
        q.failed(0x80041010u32 as Hr); // missing optional class
        assert!(!broken.get());
        assert_eq!(q.poll::<()>(|_| Err(0x800706bau32 as Hr)), None);
        assert!(broken.get());
        assert!(Query::new(&stop, &broken).check().is_none());
    }

    #[test]
    fn raw_words_and_status() {
        assert_eq!(channel(0xabcdef0000, 0xffff), Some(0xcdef));
        assert_eq!(channel(0xcdef0000, 255), Some(0xef));
        assert_eq!(channel(0, 255), Some(0));
        assert_eq!(channel(1, 255), None);
    }
    #[test]
    fn automation_types() {
        assert_eq!(Variant::input(0x62).unwrap().number(), Some(98));
        let v = Variant::mode_packet().unwrap();
        assert_eq!(v.mode(), None);
        let mut bytes = [0u8, 2];
        for (i, b) in bytes.iter_mut().enumerate() {
            assert_eq!(
                unsafe {
                    SafeArrayPutElement(v.data.ptr, &(i as i32), std::ptr::from_mut(b).cast())
                },
                0
            );
        }
        assert_eq!(v.mode(), Some("performance"));
    }
}
