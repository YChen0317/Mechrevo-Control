//! Apartment-owned subscription and a free-threaded IWbemObjectSink.
//! Only plain integers cross into shared state. WMI owns the Indicate objects.
use super::*;
use crate::events::Token;
use std::{
    mem::ManuallyDrop,
    sync::{
        Weak,
        atomic::{AtomicU32, Ordering, fence},
    },
};

pub trait EventTarget: Send + Sync {
    fn received(&self, token: Token, force: u32);
    fn ended(&self, token: Token);
}
const IUNKNOWN: Guid = Guid(0, 0, 0, [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);
const OBJECT_SINK: Guid = Guid(
    0x7c857801,
    0x7381,
    0x11cf,
    [0x88, 0x4d, 0, 0xaa, 0, 0x4b, 0x2e, 0x24],
);
const POINTER: Hr = 0x80004003u32 as Hr;
const NO_INTERFACE: Hr = 0x80004002u32 as Hr;
#[repr(C)]
struct Vtable {
    query_interface: unsafe extern "system" fn(Ptr, *const Guid, Out) -> Hr,
    add_ref: unsafe extern "system" fn(Ptr) -> u32,
    release: unsafe extern "system" fn(Ptr) -> u32,
    indicate: unsafe extern "system" fn(Ptr, i32, *const Ptr) -> Hr,
    set_status: unsafe extern "system" fn(Ptr, i32, Hr, Str, Ptr) -> Hr,
}
layout!(
    Vtable,
    40,
    8,
    query_interface = 0,
    add_ref = 8,
    release = 16,
    indicate = 24,
    set_status = 32
);
#[repr(C)]
struct Sink {
    vtable: &'static Vtable,
    refs: AtomicU32,
    target: Weak<dyn EventTarget>,
    token: Token,
}
impl Sink {
    fn create(target: Weak<dyn EventTarget>, token: Token) -> Com<Vtable> {
        let sink = Box::new(Self {
            vtable: &VTABLE,
            refs: AtomicU32::new(1),
            target,
            token,
        });
        Com(Box::into_raw(sink).cast())
    }
}
static VTABLE: Vtable = Vtable {
    query_interface,
    add_ref,
    release,
    indicate,
    set_status,
};
unsafe extern "system" fn query_interface(this: Ptr, iid: *const Guid, out: Out) -> Hr {
    if out.is_null() {
        return POINTER;
    }
    unsafe { *out = null_mut() }
    if this.is_null() || iid.is_null() {
        return POINTER;
    }
    unsafe {
        if *iid != IUNKNOWN && *iid != OBJECT_SINK {
            return NO_INTERFACE;
        }
        add_ref(this);
        *out = this;
    }
    0
}
unsafe extern "system" fn add_ref(this: Ptr) -> u32 {
    let count = unsafe { &*this.cast::<Sink>() }
        .refs
        .fetch_add(1, Ordering::Relaxed);
    if count >= i32::MAX as u32 {
        std::process::abort()
    }
    count + 1
}
unsafe extern "system" fn release(this: Ptr) -> u32 {
    let count = unsafe { &*this.cast::<Sink>() }
        .refs
        .fetch_sub(1, Ordering::Release);
    if count == 1 {
        fence(Ordering::Acquire);
        unsafe { drop(Box::from_raw(this.cast::<Sink>())) }
    }
    count - 1
}
unsafe extern "system" fn indicate(this: Ptr, count: i32, objects: *const Ptr) -> Hr {
    if this.is_null() || !(0..=4096).contains(&count) || (count > 0 && objects.is_null()) {
        return POINTER;
    }
    let sink = unsafe { &*this.cast::<Sink>() };
    let Some(target) = sink.target.upgrade() else {
        return 0;
    };
    for i in 0..count as usize {
        let raw = unsafe { *objects.add(i) };
        if raw.is_null() {
            continue;
        }
        let row = ManuallyDrop::new(Com::<Object>(raw.cast()));
        if let Some(force) = row
            .get("Force")
            .and_then(|v| u32::try_from(v.number()?).ok())
        {
            target.received(sink.token, force);
        }
    }
    0
}
unsafe extern "system" fn set_status(
    this: Ptr,
    flags: i32,
    hr: Hr,
    _message: Str,
    _object: Ptr,
) -> Hr {
    if this.is_null() {
        return POINTER;
    }
    let sink = unsafe { &*this.cast::<Sink>() };
    // WBEM_STATUS_COMPLETE or failure. Never call CancelAsyncCall reentrantly.
    if (flags == 0 || hr < 0)
        && let Some(target) = sink.target.upgrade()
    {
        target.ended(sink.token);
    }
    0
}
pub struct Watcher {
    service: Com<Services>,
    sink: Com<Vtable>,
    _apt: Apartment,
}
impl Watcher {
    pub fn start(target: Weak<dyn EventTarget>, token: Token) -> Option<Self> {
        let apt = Apartment::init()?;
        let locator = Com::<Locator>::out(|out| unsafe {
            CoCreateInstance(&CLSID, null_mut(), 1, &IID, out)
        })?;
        let service = locator.connect(r"ROOT\WMI")?;
        let lang = Bstr::new("WQL")?;
        let query = Bstr::new("SELECT * FROM OemWMIEvent")?;
        let sink = Sink::create(target, token);
        // IWbemServices::ExecNotificationQueryAsync, slot 23.
        let hr = unsafe {
            (service.vt().notify)(
                service.ptr(),
                lang.ptr(),
                query.ptr(),
                0,
                null_mut(),
                sink.ptr(),
            )
        };
        if hr < 0 {
            return None;
        }
        Some(Self {
            service,
            sink,
            _apt: apt,
        })
    }
}
impl Drop for Watcher {
    fn drop(&mut self) {
        // The watcher thread has already invalidated its token and released
        // the hub mutex. CancelAsyncCall may synchronously call SetStatus.
        unsafe {
            (self.service.vt().cancel)(self.service.ptr(), self.sink.ptr());
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    #[derive(Default)]
    struct Fake(AtomicU32);
    impl EventTarget for Fake {
        fn received(&self, _: Token, _: u32) {
            unreachable!()
        }
        fn ended(&self, _: Token) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    #[test]
    fn sink_identity_lifetime_and_status() {
        let f = Arc::new(Fake::default());
        let target: Arc<dyn EventTarget> = f.clone();
        let sink = Sink::create(
            Arc::downgrade(&target),
            crate::events::Events::default().start(),
        );
        let raw = sink.ptr();
        let mut out = null_mut();
        unsafe {
            for id in [IUNKNOWN, OBJECT_SINK] {
                assert_eq!((sink.vt().query_interface)(raw, &id, &mut out), 0);
                assert_eq!(out, raw);
                assert_eq!((sink.vt().release)(out), 1);
            }
            assert_eq!(
                (sink.vt().query_interface)(raw, &CLSID, &mut out),
                NO_INTERFACE
            );
            assert!(out.is_null());
            assert_eq!((sink.vt().indicate)(raw, 1, null()), POINTER);
            assert_eq!((sink.vt().indicate)(raw, 0, null()), 0);
            for flags in [2, 0] {
                (sink.vt().set_status)(raw, flags, 0, null(), null_mut());
            }
            assert_eq!(f.0.load(Ordering::SeqCst), 1);
            assert_eq!(add_ref(raw), 2);
            drop(sink);
            assert_eq!(release(raw), 0);
        }
    }
}
