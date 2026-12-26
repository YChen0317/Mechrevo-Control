//! x64 WMI ABI. COM objects are apartment-local and never enter the IPC cache.
#[path = "sink.rs"]
mod sink;
use crate::win::{Guid, Ptr, layout, wide};
use crate::{pipe::Event, policy::Mode};
pub use sink::{EventTarget, Watcher};
use std::cell::Cell;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

const WBEM_FLAG_RETURN_IMMEDIATELY: i32 = 0x10;
const WBEM_S_FALSE: Hr = 1;
const WBEM_S_TIMEDOUT: Hr = 0x40004;
const WBEM_E_NOT_FOUND: Hr = 0x80041002u32 as Hr;
const E_ABORT: Hr = 0x80004004u32 as Hr;
const E_OUTOFMEMORY: Hr = 0x8007000eu32 as Hr;
const QUERY_TIMEOUT: Duration = Duration::from_secs(1);
const POLL_MS: i32 = 100;
#[cfg(test)]
use crate::sensors::BIOS;
use crate::sensors::{channel, oem, plan_mode, rate, touch, verified};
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
                20 => u64::try_from(self.data.num as i64).ok(),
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
        Self::text_input(&value.to_string())
    }
    fn text_input(value: &str) -> Option<Self> {
        let p = unsafe { SysAllocString(wide(value).as_ptr()) };
        if p.is_null() {
            return None;
        }
        Some(Self {
            vt: 8,
            reserved: [0; 3],
            data: Payload { ptr: p },
        })
    }
    // Only the three fixed, read-only OEM selectors. In particular, there
    // is no keyboard backlight query (even its getter mutates the EC).
    fn read_packet(selector: OemRead) -> Result<Self, Hr> {
        unsafe {
            let p = SafeArrayCreateVector(17, 0, 64);
            if p.is_null() {
                return Err(E_OUTOFMEMORY);
            }
            let v = Self {
                vt: 0x2011,
                reserved: [0; 3],
                data: Payload { ptr: p },
            };
            let mut bytes = [0u8; 64];
            bytes[..2].copy_from_slice(&[3, selector as u8]);
            for (i, b) in bytes.iter_mut().enumerate() {
                let hr = SafeArrayPutElement(p, &(i as i32), std::ptr::from_mut(b).cast());
                if hr != 0 {
                    return Err(hr);
                }
            }
            Ok(v)
        }
    }
    fn response(&self) -> Result<u8, InvokeError> {
        let rejected = || InvokeError::Failed("decode", 0);
        let check = |hr| {
            if hr == 0 {
                Ok(())
            } else {
                Err(InvokeError::Failed("decode", hr))
            }
        };
        if self.vt != 0x2011 {
            return Err(rejected());
        }
        unsafe {
            let p = self.data.ptr;
            let (mut lo, mut hi) = (0, 0);
            if p.is_null() || SafeArrayGetDim(p) != 1 || SafeArrayGetElemsize(p) != 1 {
                return Err(rejected());
            }
            check(SafeArrayGetLBound(p, 1, &mut lo))?;
            check(SafeArrayGetUBound(p, 1, &mut hi))?;
            if lo != 0 || !(1..=63).contains(&hi) {
                return Err(rejected());
            }
            let mut bytes = [0u8; 2];
            for (i, b) in bytes.iter_mut().enumerate() {
                check(SafeArrayGetElement(
                    p,
                    &(i as i32),
                    std::ptr::from_mut(b).cast(),
                ))?;
            }
            oem(&bytes).ok_or_else(rejected)
        }
    }
    fn mode(&self) -> Result<&'static str, InvokeError> {
        match self.response()? {
            1 => Ok("balanced"),
            2 => Ok("performance"),
            _ => Err(InvokeError::Failed("decode", 0)),
        }
    }
}

// Only method results use a noncanonical BOOL or a zero integer as success.
// Active, Charging and Discharging still require a canonical VARIANT_BOOL.
fn return_value_ok(v: &Variant) -> bool {
    match v.vt {
        11 => unsafe { v.data.word != 0 },
        2 | 3 | 17..=21 => v.number() == Some(0),
        _ => false,
    }
}

fn declares_return_value(signature: Option<Result<Variant, Hr>>) -> Result<bool, Hr> {
    match signature {
        None | Some(Err(WBEM_E_NOT_FOUND)) => Ok(false),
        Some(Ok(_)) => Ok(true), // The signature's default VARIANT may be VT_NULL.
        Some(Err(hr)) => Err(hr),
    }
}

fn validate_return_value(declared: bool, value: Result<Variant, Hr>) -> Result<bool, Hr> {
    match value {
        Err(WBEM_E_NOT_FOUND) if !declared => Ok(true),
        Err(hr) => Err(hr),
        Ok(v) if !declared && matches!(v.vt, 0 | 1) => Ok(true),
        Ok(v) => Ok(return_value_ok(&v)),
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
    open_namespace: Ptr,
    cancel: unsafe extern "system" fn(Ptr, Ptr) -> Hr, // 4
    query_sink: Ptr,
    get_object: unsafe extern "system" fn(Ptr, Str, i32, Ptr, Out, Out) -> Hr, // 6
    unused2: [Ptr; 13],
    query: unsafe extern "system" fn(Ptr, Str, Str, i32, Ptr, Out) -> Hr, // 20
    unused3: [Ptr; 2],
    notify: unsafe extern "system" fn(Ptr, Str, Str, i32, Ptr, Ptr) -> Hr, // 23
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
layout!(
    Services,
    200,
    8,
    cancel = 32,
    get_object = 48,
    query = 160,
    notify = 184,
    exec = 192
);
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
    // p must be null or a fresh owned reference to the specified interface.
    unsafe fn adopt(p: Ptr) -> Option<Self> {
        (!p.is_null()).then(|| Self(p.cast()))
    }

    // Adopt every returned reference before inspecting HRESULT or row count.
    fn receive(call: impl FnOnce(Out) -> Hr) -> (Hr, Option<Self>) {
        let mut p: Ptr = null_mut();
        let hr = call(&mut p);
        (hr, unsafe { Self::adopt(p) })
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
        self.get_hr(name).ok()
    }
    fn get_hr(&self, name: &str) -> Result<Variant, Hr> {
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
        if hr == 0 { Ok(v) } else { Err(hr) }
    }
}

#[derive(Clone, Copy)]
#[repr(u8)]
enum OemRead {
    Mode = 0x09,
    Touchpad = 0x07,
    FnLock = 0x03,
}
#[derive(Clone, Copy)]
enum Operation<'a> {
    ReadMode,
    Fan1,
    Fan2,
    Temperature,
    Vbus,
    ChargeLimit,
    ChargeMode,
    Oem(OemRead),
    ChangeMode(Mode, &'a dyn Fn() -> bool),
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

    fn check(&self) -> Result<Duration, Hr> {
        if self.stop.signaled() || self.broken.get() {
            return Err(E_ABORT);
        }
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            self.broken.set(true);
            return Err(WBEM_S_TIMEDOUT);
        }
        Ok(left)
    }

    fn failed(&self, hr: Hr) {
        // A missing optional class, object or method is local to that channel.
        if !matches!(hr as u32, 0x80041002 | 0x8004100c | 0x80041010 | 0x8004102e) {
            self.broken.set(true);
        }
    }

    fn begin<V>(&self, call: impl FnOnce(Out) -> Hr) -> Result<Com<V>, Hr> {
        self.check()?;
        let (hr, obj) = Com::receive(call);
        match (hr, obj) {
            (0, Some(obj)) => Ok(obj),
            _ => {
                self.failed(hr);
                Err(hr)
            }
        }
    }

    fn poll<T>(&self, mut step: impl FnMut(i32) -> Result<T, Hr>) -> Result<T, Hr> {
        loop {
            let ms = self.check()?.as_millis().clamp(1, POLL_MS as u128) as i32;
            match step(ms) {
                Ok(value) => {
                    self.check()?;
                    return Ok(value);
                }
                Err(WBEM_S_TIMEDOUT) => continue,
                Err(hr) => {
                    self.failed(hr);
                    return Err(hr);
                }
            }
        }
    }

    fn request(&self, start: impl FnOnce(Out) -> Hr) -> Result<Com<Object>, Hr> {
        let call = self.begin::<CallResult>(start)?;
        // Best effort for remote proxies. Local IWbemCallResult implementations
        // may return E_NOINTERFACE. GetResultObject is authoritative in either case.
        unsafe {
            let _ = CoSetProxyBlanket(call.ptr(), 10, 0, null(), 3, 3, null_mut(), 0);
        }
        self.result(call)
    }

    fn result(&self, call: Com<CallResult>) -> Result<Com<Object>, Hr> {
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
    fn next(&self, q: &Query) -> Result<Option<Com<Object>>, Hr> {
        q.poll(|ms| {
            let mut n = 0;
            let (hr, row) =
                Com::receive(|out| unsafe { (self.vt().next)(self.ptr(), ms, 1, out, &mut n) });
            next_row(hr, n, row)
        })
    }
}

fn unique<T>(mut next: impl FnMut() -> Result<Option<T>, Hr>) -> Result<Option<T>, Hr> {
    let Some(row) = next()? else {
        return Err(WBEM_S_FALSE);
    };
    Ok(next()?.is_none().then_some(row))
}

#[derive(Debug)]
pub enum InvokeError {
    Unverified,
    Failed(&'static str, Hr),
}
impl std::fmt::Display for InvokeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unverified => f.write_str("skipped (no verified WMI session)"),
            Self::Failed(stage, hr) => {
                write!(f, "stage={stage} HRESULT=0x{hr:08X}")?;
                if *hr == 0 {
                    f.write_str(" (result rejected)")?;
                }
                Ok(())
            }
        }
    }
}
fn at(stage: &'static str) -> impl FnOnce(Hr) -> InvokeError {
    move |hr| InvokeError::Failed(stage, hr)
}

struct Method {
    name: Bstr,
    input: Com<Object>,
    declares_return: bool,
}
impl Method {
    fn put(&self, key: &str, mut value: Variant) -> Result<(), InvokeError> {
        // Put only fills the in-memory __PARAMETERS instance.
        let hr = unsafe {
            (self.input.vt().put)(self.input.ptr(), wide(key).as_ptr(), 0, &mut value, 0)
        };
        if hr == 0 {
            Ok(())
        } else {
            Err(InvokeError::Failed("put", hr))
        }
    }
}

impl Com<Services> {
    fn row(&self, q: &Query, query: &str, require_unique: bool) -> Result<Option<Com<Object>>, Hr> {
        let lang = Bstr::new("WQL").ok_or(E_OUTOFMEMORY)?;
        let query = Bstr::new(query).ok_or(E_OUTOFMEMORY)?;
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
            rows.next(q)
        }
    }

    fn method(&self, q: &Query, class: &str, name: &str) -> Result<Method, InvokeError> {
        let class = Bstr::new(class).ok_or(InvokeError::Failed("get_object", E_OUTOFMEMORY))?;
        let name = Bstr::new(name).ok_or(InvokeError::Failed("get_method", E_OUTOFMEMORY))?;
        let cls = q
            .request(|out| unsafe {
                (self.vt().get_object)(
                    self.ptr(),
                    class.ptr(),
                    WBEM_FLAG_RETURN_IMMEDIATELY,
                    null_mut(),
                    null_mut(),
                    out,
                )
            })
            .map_err(at("get_object"))?;
        let (mut in_sig, mut out_sig) = (null_mut(), null_mut());
        let hr = unsafe { (cls.vt().method)(cls.ptr(), name.ptr(), 0, &mut in_sig, &mut out_sig) };
        // Adopt both references even if GetMethod fails or only one is set.
        let in_sig = unsafe { Com::<Object>::adopt(in_sig) };
        let out_sig = unsafe { Com::<Object>::adopt(out_sig) };
        if hr != 0 {
            return Err(InvokeError::Failed("get_method", hr));
        }
        let sig = in_sig.ok_or(InvokeError::Failed("get_method", hr))?;
        let declares_return = declares_return_value(out_sig.map(|sig| sig.get_hr("ReturnValue")))
            .map_err(at("return_value"))?;
        let (hr, input) = Com::receive(|out| unsafe { (sig.vt().spawn)(sig.ptr(), 0, out) });
        if hr != 0 {
            return Err(InvokeError::Failed("spawn", hr));
        }
        Ok(Method {
            name,
            input: input.ok_or(InvokeError::Failed("spawn", hr))?,
            declares_return,
        })
    }

    fn execute(
        &self,
        q: &Query,
        path: &Bstr,
        method: Method,
        field: &str,
    ) -> Result<Variant, InvokeError> {
        let output = q
            .request(|out| unsafe {
                (self.vt().exec)(
                    self.ptr(),
                    path.ptr(),
                    method.name.ptr(),
                    WBEM_FLAG_RETURN_IMMEDIATELY,
                    null_mut(),
                    method.input.ptr(),
                    null_mut(),
                    out,
                )
            })
            .map_err(at("exec"))?;
        // WmiProv void methods still carry a firmware status byte in the
        // required output field. The caller validates that byte separately.
        if !validate_return_value(method.declares_return, output.get_hr("ReturnValue"))
            .map_err(at("return_value"))?
        {
            return Err(InvokeError::Failed("return_value", 0));
        }
        output.get_hr(field).map_err(at("field"))
    }

    // The enum is the entire firmware API. No IPC string is ever used as a
    // class, method, object path, selector, or input buffer.
    fn invoke(&self, q: &Query, operation: Operation<'_>) -> Result<Variant, InvokeError> {
        let (class, name, selector) = match operation {
            Operation::Fan1 => ("EmdAcpi_FanControl", "GetFanSpeed", Some(1)),
            Operation::Fan2 => ("EmdAcpi_FanControl", "GetFanSpeed", Some(2)),
            Operation::Temperature => ("EmdAcpi_ECInformation", "GetCpuTemperature", Some(0x62)),
            Operation::Vbus => ("EmdAcpi_GetTypeCVBUS", "GetTypeCVbus", Some(0)),
            Operation::Oem(_) => ("OemWMIMethod", "OemWMIfun", None),
            Operation::ChargeLimit => (
                "EmdAcpi_BatteryChargeRationing",
                "GetBatteryChargeRationing",
                Some(0),
            ),
            Operation::ChargeMode => (
                "EmdAcpi_Battery_Charge_Mode",
                "Get_Battery_Charge_Mode",
                Some(0),
            ),
            Operation::ReadMode => ("EmdAcpi_PowerPlanMode", "GetPowerPlanMode", Some(0)),
            Operation::ChangeMode(mode, _) => (
                "EmdAcpi_PowerPlanMode",
                "SetPowerPlanMode",
                Some(mode.selector()),
            ),
        };
        let row = self
            .row(q, &format!("SELECT * FROM {class} WHERE Active=TRUE"), true)
            .map_err(at("row"))?
            .ok_or(InvokeError::Failed("row", 0))?;
        if row.get_hr("Active").map_err(at("active"))?.flag() != Some(true) {
            return Err(InvokeError::Failed("active", 0));
        }
        let path = row
            .get_hr("__RELPATH")
            .map_err(at("relpath"))?
            .string()
            .filter(|path| {
                !path.contains('\0')
                    && path
                        .split_once('.')
                        .is_some_and(|(prefix, _)| prefix.eq_ignore_ascii_case(class))
            })
            .ok_or(InvokeError::Failed("relpath", 0))?;
        let path = Bstr::new(&path).ok_or(InvokeError::Failed("relpath", E_OUTOFMEMORY))?;
        let (key, value, field) = match selector {
            Some(n) => ("Data", Variant::input(n).ok_or(E_OUTOFMEMORY), "Data"),
            None => {
                let Operation::Oem(selector) = operation else {
                    return Err(InvokeError::Failed("put", E_UNEXPECTED));
                };
                ("u8Input", Variant::read_packet(selector), "u8Output")
            }
        };
        let value = value.map_err(at("put"))?;
        let method = self.method(q, class, name)?;
        method.put(key, value)?;
        if let Operation::ChangeMode(_, valid) = operation
            && !valid()
        {
            return Err(InvokeError::Failed("exec", E_ABORT));
        }
        self.execute(q, &path, method, field)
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
#[derive(Default, Clone, Copy)]
pub struct Slow {
    pub minimum: Option<u32>,
    pub maximum: Option<u32>,
    pub charging_mode: Option<u32>,
    pub touch: Option<bool>,
    pub fn_lock: Option<u32>,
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
                .row(&Query::new(stop, &failed), query, true)
                .ok()??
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
        let row = self
            .service
            .row(
                &self.query(),
                &format!("SELECT {key} FROM {class} WHERE Active=TRUE"),
                false,
            )
            .ok()??;
        let n = row.get(key)?.number()?;
        (n <= i32::MAX as u64).then_some(n as u32)
    }

    pub fn rate(&self) -> Option<f64> {
        let row = self.service.row(
            &self.query(),
            "SELECT Charging, Discharging, ChargeRate, DischargeRate FROM BatteryStatus WHERE Active=TRUE",
            false,
        ).ok()??;
        let charging = row.get("Charging")?.flag()?;
        let discharging = row.get("Discharging")?.flag()?;
        rate(charging, discharging, |key| row.get(key)?.number())
    }

    pub fn verified(&self) -> bool {
        !self.stop.signaled()
            && !self.broken.get()
            && verified(self.model.as_deref(), self.bios.as_deref())
    }
    pub fn mode(&self) -> Option<&'static str> {
        self.diagnostic_mode().ok()
    }
    pub fn diagnostic_mode(&self) -> Result<&'static str, InvokeError> {
        if !self.verified() {
            return Err(InvokeError::Unverified);
        }
        // Use the same verified getter as the v1 service for telemetry,
        // preflight and every readback. No fallback to another data source.
        self.service
            .invoke(&self.query(), Operation::ReadMode)?
            .number()
            .and_then(plan_mode)
            .ok_or(InvokeError::Failed("decode", 0))
    }
    pub fn diagnostic_oem_mode(&self) -> Result<&'static str, InvokeError> {
        if !self.verified() {
            return Err(InvokeError::Unverified);
        }
        self.service
            .invoke(&self.query(), Operation::Oem(OemRead::Mode))?
            .mode()
    }
    pub fn set_once(&self, mode: Mode, valid: &dyn Fn() -> bool) {
        if self.verified() && valid() {
            let _ = self
                .service
                .invoke(&self.query(), Operation::ChangeMode(mode, valid));
        }
    }
    pub fn slow(&self) -> Slow {
        if !self.verified() {
            return Slow::default();
        }
        let command = |selector| {
            self.service
                .invoke(&self.query(), Operation::Oem(selector))
                .ok()?
                .response()
                .ok()
        };
        let limit = self
            .service
            .invoke(&self.query(), Operation::ChargeLimit)
            .ok()
            .and_then(|v| channel(v.number()?, 0xffff));
        let charging_mode = self
            .service
            .invoke(&self.query(), Operation::ChargeMode)
            .ok()
            .and_then(|v| channel(v.number()?, 255));
        let touch = touch(command(OemRead::Touchpad));
        let fn_lock = command(OemRead::FnLock).map(u32::from);
        if !self.verified() {
            return Slow::default();
        }
        Slow {
            minimum: limit.map(|n| n & 255),
            maximum: limit.map(|n| n >> 8),
            charging_mode,
            touch,
            fn_lock,
        }
    }
    pub fn dove4(&self) -> Raw {
        if !verified(self.model.as_deref(), self.bios.as_deref()) || self.broken.get() {
            return Raw::default();
        }
        let read = |getter, mask| {
            channel(
                self.service.invoke(&self.query(), getter).ok()?.number()?,
                mask,
            )
        };
        let raw = Raw {
            fan1: read(Operation::Fan1, 0xffff),
            fan2: read(Operation::Fan2, 0xffff),
            ec: read(Operation::Temperature, 255),
            vbus: read(Operation::Vbus, 255),
            mode: self.mode(),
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

    fn scalar(vt: u16, num: u64) -> Variant {
        Variant {
            vt,
            reserved: [0; 3],
            data: Payload { num },
        }
    }

    #[test]
    fn void_allows_absent_return_only_when_the_signature_allows_it() {
        assert_eq!(declares_return_value(None), Ok(false));
        assert_eq!(
            declares_return_value(Some(Err(WBEM_E_NOT_FOUND))),
            Ok(false)
        );
        assert_eq!(declares_return_value(Some(Ok(scalar(1, 0)))), Ok(true));
        assert_eq!(
            declares_return_value(Some(Err(E_UNEXPECTED))),
            Err(E_UNEXPECTED)
        );
        assert_eq!(
            validate_return_value(false, Err(WBEM_E_NOT_FOUND)),
            Ok(true)
        );
        assert_eq!(
            validate_return_value(true, Err(WBEM_E_NOT_FOUND)),
            Err(WBEM_E_NOT_FOUND)
        );
        for declared in [false, true] {
            for vt in [0, 1] {
                assert_eq!(
                    validate_return_value(declared, Ok(scalar(vt, 0))),
                    Ok(!declared)
                );
            }
            assert_eq!(
                validate_return_value(declared, Err(E_UNEXPECTED)),
                Err(E_UNEXPECTED)
            );
            assert_eq!(
                validate_return_value(declared, Ok(Variant::input(0).unwrap())),
                Ok(false)
            );
        }
    }

    #[test]
    fn method_status_requires_true_bool_or_zero_integer_even_for_void() {
        for declared in [false, true] {
            for word in [0, 1, 2, u16::MAX] {
                assert_eq!(
                    validate_return_value(declared, Ok(scalar(11, word.into()))),
                    Ok(word != 0)
                );
            }
            for vt in [2, 3, 17, 18, 19, 20, 21] {
                for n in [0, 1, u64::MAX] {
                    assert_eq!(
                        validate_return_value(declared, Ok(scalar(vt, n))),
                        Ok(n == 0)
                    );
                }
            }
        }
    }

    #[test]
    fn signed_64_numbers_must_be_nonnegative() {
        for n in [0, 1, i64::MAX as u64] {
            assert_eq!(scalar(20, n).number(), Some(n));
        }
        assert_eq!(scalar(20, i64::MIN as u64).number(), None);
        assert_eq!(scalar(20, u64::MAX).number(), None);
        assert_eq!(scalar(21, u64::MAX).number(), Some(u64::MAX));
    }

    #[test]
    fn probe_distinguishes_transport_errors_from_rejected_results() {
        assert_eq!(
            at("field")(WBEM_E_NOT_FOUND).to_string(),
            "stage=field HRESULT=0x80041002"
        );
        assert_eq!(
            at("decode")(0).to_string(),
            "stage=decode HRESULT=0x00000000 (result rejected)"
        );
    }

    #[test]
    fn raw_com_exec_method_reads_windows_build_number() {
        // Exercise the production semisynchronous call path without OEM
        // hardware. StdRegProv.GetStringValue is a read-only static method.
        let _apt = Apartment::init().expect("COM");
        let locator = Com::<Locator>::out(|out| unsafe {
            CoCreateInstance(&CLSID, null_mut(), 1, &IID, out)
        })
        .expect("IWbemLocator");
        let svc = locator.connect(r"ROOT\DEFAULT").expect("ROOT\\DEFAULT");
        let stop = Event::new().unwrap();
        let broken = Cell::new(false);
        // Allow cold provider startup on the shared CI host. Production
        // firmware operations keep their single QUERY_TIMEOUT budget.
        let q = Query {
            deadline: Instant::now() + Duration::from_secs(10),
            ..Query::new(&stop, &broken)
        };
        let method = svc.method(&q, "StdRegProv", "GetStringValue").unwrap();
        assert!(method.declares_return);
        method.put("hDefKey", scalar(3, 0x80000002)).unwrap(); // HKLM as VT_I4
        for (field, value) in [
            (
                "sSubKeyName",
                r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            ),
            ("sValueName", "CurrentBuildNumber"),
        ] {
            method
                .put(field, Variant::text_input(value).unwrap())
                .unwrap();
        }
        let path = Bstr::new("StdRegProv").unwrap();
        let value = svc.execute(&q, &path, method, "sValue").unwrap();
        assert!(value.string().unwrap().parse::<u32>().unwrap() > 0);
        assert!(!broken.get());
    }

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
            let v = scalar(vt, word.into());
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
            (vec![None], Err(WBEM_S_FALSE)),
            (vec![Some(1)], Err(WBEM_S_TIMEDOUT)),
            (vec![Some(1), Some(2)], Ok(None)),
            (vec![Some(1), None], Ok(Some(1))),
        ] {
            let mut rows = rows.into_iter();
            assert_eq!(unique(|| rows.next().ok_or(WBEM_S_TIMEDOUT)), expected);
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
            Ok(42)
        );
        assert_eq!(
            q.poll::<()>(|_| {
                stop.set();
                Err(WBEM_S_TIMEDOUT)
            }),
            Err(E_ABORT)
        );
        assert!(matches!(
            q.begin::<Unknown>(|_| panic!("query after stop")),
            Err(E_ABORT)
        ));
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
        assert!(matches!(
            q.result(Com(&raw mut interface)),
            Err(E_UNEXPECTED)
        ));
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
        assert_eq!(q.poll::<()>(|_| panic!("expired")), Err(WBEM_S_TIMEDOUT));
        assert!(broken.get());
        broken.set(false);
        let q = Query::new(&stop, &broken);
        q.failed(0x80041010u32 as Hr); // missing optional class
        assert!(!broken.get());
        let rpc_unavailable = 0x800706bau32 as Hr;
        assert_eq!(q.poll::<()>(|_| Err(rpc_unavailable)), Err(rpc_unavailable));
        assert!(broken.get());
        assert_eq!(Query::new(&stop, &broken).check(), Err(E_ABORT));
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
        let v = Variant::read_packet(OemRead::Mode).unwrap();
        assert!(matches!(v.mode(), Err(InvokeError::Failed("decode", 0))));
        let mut bytes = [0u8, 2];
        for (i, b) in bytes.iter_mut().enumerate() {
            assert_eq!(
                unsafe {
                    SafeArrayPutElement(v.data.ptr, &(i as i32), std::ptr::from_mut(b).cast())
                },
                0
            );
        }
        assert_eq!(v.mode().unwrap(), "performance");
    }
}
