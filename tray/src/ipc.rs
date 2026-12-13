//! One worker serializes RPCs and keeps a dedicated hotkey subscription.
//! A wakeup can also service commands during hotkey-only backoff.
use crate::json::Json;
use crate::pipe::{Pipe, Wake};
use crate::protocol::{
    self, Call, Caps, Control, Cursor, Device, Frame, Hotkey, Intent, Sample, invalid,
};
use crate::win::{self, Event};
use std::collections::VecDeque;
use std::io::{self, ErrorKind};
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::sync::Mutex;
use std::time::{Duration, Instant};

// Owned and released synchronously by the IPC worker, including all error exits.
pub(crate) struct ControlWrite(OwnedHandle);
impl ControlWrite {
    pub(crate) fn acquire(pipe: &str) -> io::Result<Option<Self>> {
        let name = win::wide(format!(
            r"Local\MechrevoControl.ControlWrite.{}",
            pipe.to_ascii_lowercase()
        ));
        unsafe {
            let mutex = win::owned(win::CreateMutexW(std::ptr::null_mut(), 0, name.as_ptr()))?;
            match win::WaitForSingleObject(mutex.as_raw_handle(), 0) {
                0 | 0x80 => Ok(Some(Self(mutex))), // Includes an abandoned owner.
                258 => Ok(None),
                _ => Err(io::Error::last_os_error()),
            }
        }
    }
}
impl Drop for ControlWrite {
    fn drop(&mut self) {
        unsafe {
            win::ReleaseMutex(self.0.as_raw_handle());
        }
    }
}

#[derive(Debug)]
pub enum Notice {
    Busy,
    Key(Hotkey),
    Write(Control, bool),
}

enum StreamExit {
    Unavailable,
    Rebind,
}

#[derive(Default)]
struct State {
    device: Device,
    refresh: bool,
    busy_notice: bool,
    write: Option<Intent>,
    result: Option<(u64, Control, bool)>,
    key_number: u64,
    keys: VecDeque<(u64, Hotkey)>,
}
impl State {
    fn push(&mut self, key: Hotkey) {
        if self.keys.len() >= 32 {
            self.keys.pop_front();
        }
        self.key_number += 1;
        self.keys.push_back((self.key_number, key))
    }

    fn publish(&mut self, d: &Device) {
        if !d.hotkey_available || !d.same_device(&self.device) {
            self.keys.clear();
        } else if !d.same_snapshot(&self.device) {
            self.retire_modes();
        }
        self.device = d.clone();
    }

    fn retire_modes(&mut self) {
        self.keys.retain(|(_, k)| k.action != "performanceMode");
    }

    fn finish(&mut self, confirmed: bool) {
        if let Some(intent) = self.write.take() {
            if confirmed {
                self.retire_modes();
            }
            self.result = Some((self.key_number, intent.control, confirmed));
        }
    }
}

pub struct Client {
    pub stop: Event,
    wake: Event,
    pub name: String,
    read_only: bool,
    state: Mutex<State>,
}

impl Client {
    pub fn new(name: String, read_only: bool, stop: Event) -> io::Result<Self> {
        Ok(Self {
            stop,
            wake: Event::new(false, None)?,
            name,
            read_only,
            state: Mutex::default(),
        })
    }

    pub fn view(&self) -> (Device, bool) {
        let s = self.state.lock().unwrap();
        (s.device.clone(), s.write.is_some())
    }

    pub fn notices(&self) -> VecDeque<Notice> {
        let mut s = self.state.lock().unwrap();
        let result = s.result.take().map(|(seq, c, ok)| {
            (
                s.keys.partition_point(|(n, _)| *n <= seq),
                Notice::Write(c, ok),
            )
        });
        let mut out: VecDeque<_> = s.keys.drain(..).map(|(_, k)| Notice::Key(k)).collect();
        if std::mem::take(&mut s.busy_notice) {
            out.push_back(Notice::Busy);
        }
        if let Some((index, notice)) = result {
            out.insert(index, notice);
        }
        out
    }

    pub fn refresh(&self) -> bool {
        let mut s = self.state.lock().unwrap();
        if !s.device.online() || s.refresh {
            return false;
        }
        s.refresh = true;
        self.wake.set();
        true
    }

    pub fn submit(&self, intent: Intent) -> bool {
        let mut s = self.state.lock().unwrap();
        if self.read_only || s.write.is_some() || !intent.matches(&s.device) || self.stop.wait(0) {
            return false;
        }
        // The worker may still be blocked on a menu refresh. Reject contention
        // now, then acquire again on the worker for the actual transaction.
        if !matches!(ControlWrite::acquire(&self.name), Ok(Some(_))) {
            s.busy_notice = true;
            return false;
        }
        s.write = Some(intent);
        self.wake.set();
        true
    }

    fn rpc(&self, pipe: &mut Pipe, id: &str, call: Call, device: &Device) -> io::Result<Json> {
        if self.read_only && matches!(call, Call::Write(_)) {
            return Err(ErrorKind::PermissionDenied.into());
        }
        let bytes = call.request(id, device)?;
        pipe.send(&self.stop, &bytes)?;
        let reply = pipe.line(&self.stop, 5000, None)?;
        protocol::result(&reply, id)?;
        Ok(reply)
    }

    fn publish(&self, d: &Device, notify: &impl Fn()) {
        self.state.lock().unwrap().publish(d);
        notify();
    }

    fn refresh_pair(&self, d: &mut Device, notify: &impl Fn()) -> io::Result<()> {
        // A single pipe pins both replies to the same server process.
        let mut pipe = Pipe::connect(&self.name)?;
        let snapshot = self.rpc(&mut pipe, "1", Call::Snapshot, d)?;
        let old = d.clone();
        match d.sample(snapshot.get("result")) {
            Sample::Same | Sample::Updated => {}
            Sample::Invalid | Sample::Stale => return Err(invalid()),
        }
        if !d.same_device(&old) && old.online() {
            // Close write access before waiting for the new capabilities.
            self.publish(d, notify);
        }
        let caps = self.rpc(&mut pipe, "2", Call::Capabilities, d)?;
        if !self.read_only {
            d.caps = Caps::parse(caps.get("result"));
        }
        {
            let mut s = self.state.lock().unwrap();
            s.publish(d);
            s.refresh = false;
        }
        notify();
        Ok(())
    }

    fn write_once(&self, d: &mut Device, pending: &Intent) -> io::Result<bool> {
        if !pending.matches(d) {
            return Ok(false);
        }
        let mut pipe = Pipe::connect(&self.name)?;
        let row = self.rpc(&mut pipe, "1", Call::Snapshot, d)?;
        match d.sample(row.get("result")) {
            Sample::Same | Sample::Updated => {}
            Sample::Stale => {
                // Retire this intent before doing a fresh, read-only sync.
                d.disconnect();
                return Ok(false);
            }
            Sample::Invalid => return Err(invalid()),
        }
        if !pending.matches(d) {
            return Ok(false);
        }
        // Never reconnect between preflight and write, even on timeout or EOF.
        let reply = self.rpc(&mut pipe, "2", Call::Write(pending.control), d)?;
        d.confirm(pending.control, reply.get("result"))?;
        Ok(true)
    }

    fn commands(&self, d: &mut Device, notify: &impl Fn()) -> io::Result<()> {
        let refresh = self.state.lock().unwrap().refresh;
        if refresh {
            self.refresh_pair(d, notify)?;
        }
        let pending = self.state.lock().unwrap().write.clone();
        if let Some(intent) = pending {
            let before = d.clone();
            let Some(guard) = ControlWrite::acquire(&self.name)? else {
                {
                    let mut s = self.state.lock().unwrap();
                    s.write = None;
                    s.busy_notice = true;
                }
                notify();
                return Ok(());
            };
            let ok = self.write_once(d, &intent)?;
            drop(guard);
            {
                let mut s = self.state.lock().unwrap();
                s.publish(d);
                s.finish(ok);
            }
            notify();
            if d.stale() || !d.same_device(&before) {
                self.refresh_pair(d, notify)?;
            }
        }
        Ok(())
    }

    fn listen(
        &self,
        d: &mut Device,
        cursor: &mut Cursor,
        recovering: bool,
        notify: &impl Fn(),
    ) -> io::Result<StreamExit> {
        let mut pipe = Pipe::connect(&self.name)?;
        let ack = match self.rpc(&mut pipe, "1", Call::Subscribe, d) {
            Err(e) if e.kind() == ErrorKind::Unsupported => return Ok(StreamExit::Unavailable),
            result => result?,
        };
        if ack.get("result").get("subscribed").boolean() != Some(true) {
            return Err(invalid());
        }
        if recovering {
            self.refresh_pair(d, notify)?;
        }
        cursor.resume(d);
        d.hotkeys(true);
        self.publish(d, notify);
        loop {
            if self.wake.wait(0) {
                self.commands(d, notify)?;
                if !d.hotkey_available {
                    return Ok(StreamExit::Rebind);
                }
            }
            let mut rebind = false;
            let j = pipe.line(
                &self.stop,
                18000,
                Some(Wake {
                    event: &self.wake,
                    handle: &mut || {
                        self.commands(d, notify)?;
                        if !d.hotkey_available {
                            rebind = true;
                            return Err(ErrorKind::Interrupted.into());
                        }
                        Ok(())
                    },
                }),
            );
            if rebind {
                return Ok(StreamExit::Rebind);
            }
            match cursor.accept(d, &j?)? {
                Frame::Ignore => {}
                Frame::Unavailable => return Ok(StreamExit::Unavailable),
                Frame::Key(key) => {
                    {
                        let mut s = self.state.lock().unwrap();
                        s.publish(d);
                        s.push(key);
                    }
                    notify();
                }
            }
        }
    }

    fn disconnected(&self, d: &mut Device, notify: &impl Fn()) {
        d.disconnect();
        {
            let mut s = self.state.lock().unwrap();
            s.publish(d);
            s.refresh = false;
            s.finish(false);
        }
        notify();
    }

    pub fn run(&self, notify: impl Fn()) {
        let mut service_delay = 500;
        let mut hotkey_delay = 500;
        let mut cursor = Cursor::default();
        let mut d = Device::default();
        let mut recovering = false;
        while !self.stop.wait(0) {
            let since = Instant::now();
            let sync = if d.online() {
                Ok(())
            } else {
                self.refresh_pair(&mut d, &notify)
            };
            let result = sync.and_then(|_| self.listen(&mut d, &mut cursor, recovering, &notify));
            match result {
                Ok(StreamExit::Unavailable) => {
                    service_delay = 500;
                    d.hotkeys(false);
                    self.publish(&d, &notify);
                    recovering = true;
                }
                Ok(StreamExit::Rebind) => {
                    service_delay = 500;
                    hotkey_delay = 500;
                    recovering = false;
                    continue;
                }
                Err(_) => {
                    hotkey_delay = 500;
                    self.disconnected(&mut d, &notify);
                    recovering = false;
                }
            }
            let backoff = if recovering {
                &mut hotkey_delay
            } else {
                &mut service_delay
            };
            if since.elapsed() >= Duration::from_secs(18) {
                *backoff = 500;
            }
            let delay = *backoff;
            *backoff = (delay * 2).min(30000);
            if recovering {
                let until = Instant::now() + Duration::from_millis(delay);
                while let Some(left) = until.checked_duration_since(Instant::now()) {
                    if !self
                        .stop
                        .wait_for_wake(&self.wake, left.as_millis() as u32 + 1)
                    {
                        break;
                    }
                    if self.commands(&mut d, &notify).is_err() {
                        self.disconnected(&mut d, &notify);
                        recovering = false;
                        hotkey_delay = 500;
                        break;
                    }
                }
            } else if self.stop.wait(delay as u32) {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Mode;

    #[test]
    fn control_result_survives_key_overflow_and_retains_display_order() {
        let c = Client::new(String::new(), false, Event::new(true, None).unwrap()).unwrap();
        let key = || Hotkey {
            action: "fnLock".into(),
            state: None,
        };
        {
            let mut s = c.state.lock().unwrap();
            s.push(key());
            s.result = Some((s.key_number, Control::Daily(false), true));
            s.push(key());
        }
        let first = c.notices();
        assert!(matches!(first[0], Notice::Key(_)));
        assert!(matches!(
            first[1],
            Notice::Write(Control::Daily(false), true)
        ));
        assert!(matches!(first[2], Notice::Key(_)));
        {
            let mut s = c.state.lock().unwrap();
            s.result = Some((s.key_number, Control::Mode(Mode::Balanced), false));
            for _ in 0..50 {
                s.push(key());
            }
        }
        let next = c.notices();
        assert_eq!(next.len(), 33);
        assert!(matches!(
            next.front(),
            Some(Notice::Write(Control::Mode(Mode::Balanced), false))
        ));
        assert!(c.notices().is_empty());
    }
}
