//! A handle has exactly one outstanding transfer. Cancel and drain it before
//! dropping its OVERLAPPED record or reusing any associated buffer.
use super::kernel::{Event, Lock, err, own, raw};
use crate::{
    device::{self, Rpc},
    entry::{Options, pipe_name},
    protocol::*,
};
use serde_json::Value;
use std::{
    os::windows::io::OwnedHandle,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Storage::FileSystem::*,
        System::{IO::*, Threading::WaitForMultipleObjects},
    },
    core::HSTRING,
};

pub struct Pipe<'a> {
    handle: OwnedHandle,
    done: Event,
    stop: &'a Event,
    buffer: Vec<u8>,
    seq: u64,
}
impl<'a> Pipe<'a> {
    pub fn connect(name: &str, stop: &'a Event) -> Result<Self> {
        #[cfg(test)]
        assert!(name.starts_with("MechrevoWindow.Test."));
        if !pipe_name(name) || stop.wait(0) {
            return Err("管道名称无效或请求已撤销".into());
        }
        let path = HSTRING::from(format!(r"\\.\pipe\{name}"));
        let handle = unsafe {
            CreateFileW(
                &path,
                0x0012_019B,
                FILE_SHARE_MODE(0),
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                None,
            )
        }
        .map_err(|e| format!("ServiceOffline · {e}"))?;
        Ok(Self {
            handle: own(handle),
            done: Event::new(true, None)?,
            stop,
            buffer: Vec::new(),
            seq: 0,
        })
    }
    fn transfer(
        &self,
        until: Instant,
        submit: impl FnOnce(HANDLE, *mut OVERLAPPED) -> windows::core::Result<()>,
    ) -> Result<usize> {
        if self.stop.wait(0) || !self.done.reset() {
            return Err("请求已撤销".into());
        }
        let mut ov = OVERLAPPED {
            hEvent: self.done.handle(),
            ..Default::default()
        };
        let file = raw(&self.handle);
        let mut size = 0;
        if let Err(error) = submit(file, &raw mut ov) {
            if error.code() != ERROR_IO_PENDING.to_hresult() {
                return Err(err(error));
            }
            let ms = until
                .saturating_duration_since(Instant::now())
                .as_millis()
                .min(60000) as u32;
            let wait = unsafe {
                WaitForMultipleObjects(&[self.stop.handle(), self.done.handle()], false, ms)
            };
            if wait.0 != 1 {
                unsafe {
                    let _ = CancelIoEx(file, Some(&raw const ov));
                    let _ = GetOverlappedResult(file, &ov, &mut size, true);
                }
                return Err(if wait == WAIT_TIMEOUT {
                    "Timeout".into()
                } else {
                    "请求已撤销".into()
                });
            }
        }
        unsafe { GetOverlappedResult(file, &ov, &mut size, true) }.map_err(err)?;
        if size == 0 {
            return Err("服务断线".into());
        }
        Ok(size as usize)
    }
    pub fn line(&mut self, time_ms: u64) -> Result<Value> {
        let deadline = Instant::now() + Duration::from_millis(time_ms);
        let mut chunk = [0u8; 4096];
        loop {
            if self.stop.wait(0) {
                return Err("已退出".into());
            }
            if let Some(end) = self.buffer.iter().position(|&b| b == b'\n') {
                let result = decode(&self.buffer[..end]);
                self.buffer.drain(..=end);
                return result;
            }
            if self.buffer.len() > MAX_RESPONSE || Instant::now() >= deadline {
                return Err("管道帧超长或超时".into());
            }
            let size = self.transfer(deadline, |h, ov| unsafe {
                ReadFile(h, Some(&mut chunk), None, Some(ov))
            })?;
            self.buffer.extend_from_slice(&chunk[..size]);
        }
    }
}
impl Rpc for Pipe<'_> {
    fn call(&mut self, call: Call) -> Result<Value> {
        self.seq += 1;
        let id = self.seq.to_string();
        let bytes = call.encode(&id)?;
        let n = self.transfer(Instant::now() + Duration::from_secs(3), |h, ov| unsafe {
            WriteFile(h, Some(&bytes), None, Some(ov))
        })?;
        if n != bytes.len() {
            return Err("管道传输不完整".into());
        }
        response(
            self.line(if matches!(call, Call::Write(_)) {
                10000
            } else {
                5000
            })?,
            &id,
        )
    }
}

pub fn read(opt: &Options, stop: &Event) -> Result<(Snapshot, Caps)> {
    let mut pipe = Pipe::connect(&opt.pipe, stop)?;
    let start = Instant::now();
    loop {
        match device::refresh(&mut pipe) {
            Err(e)
                if e == "Busy" && start.elapsed() < Duration::from_secs(2) && !stop.wait(120) =>
            {
                continue;
            }
            result => return result,
        }
    }
}
pub fn write(
    opt: &Options,
    stop: &Event,
    c: Control,
    s: &Snapshot,
    epoch: &AtomicU64,
    ticket: u64,
) -> Result<Snapshot> {
    if opt.isolated() {
        return Err("诊断与演示模式禁止写入".into());
    }
    let _lock = Lock::acquire(&opt.write_mutex(), 0)?;
    let mut pipe = Pipe::connect(&opt.pipe, stop)?;
    device::write(&mut pipe, s, c, || {
        !stop.wait(0) && epoch.load(Ordering::Acquire) == ticket
    })
}
#[derive(Debug)]
pub enum Stream {
    Ready(bool),
    Data(Frame),
    Disconnected(bool, String),
}
pub fn listen(opt: Options, stop: Arc<Event>, hot: bool, notify: impl Fn(Stream) -> bool) {
    let mut delay = 500;
    while !stop.wait(0) {
        let mut run = || -> Result<()> {
            let mut pipe = Pipe::connect(&opt.pipe, &stop)?;
            let ack = pipe.call(if hot { Call::Hotkeys } else { Call::Status })?;
            if ack["subscribed"] != true {
                return Err("订阅未确认".into());
            }
            if !notify(Stream::Ready(hot)) {
                return Ok(());
            }
            delay = 500;
            loop {
                let frame = Frame::parse(pipe.line(if hot { 18000 } else { 9000 })?)?;
                if hot == matches!(frame, Frame::Status(_)) {
                    return Err("订阅类型不匹配".into());
                }
                let unavailable = matches!(frame, Frame::Heartbeat(_, false));
                if !notify(Stream::Data(frame)) {
                    return Ok(());
                }
                if unavailable {
                    return Err("热键监听暂时不可用".into());
                }
            }
        };
        match run() {
            Ok(()) => return,
            Err(e) if !stop.wait(0) => {
                if !notify(Stream::Disconnected(hot, e)) {
                    return;
                }
            }
            Err(_) => return,
        }
        if stop.wait(delay) {
            return;
        }
        delay = (delay * 2).min(if hot { 30000 } else { 5000 });
    }
}
