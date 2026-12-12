use crate::{
    Config,
    json::Json,
    pipe::{Console, Event, MAX_CONNECTIONS, Pipe},
    protocol::{self, Method},
    telemetry::Telemetry,
};
use std::io;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const IDLE: Duration = Duration::from_secs(20);
const HEARTBEAT_MS: u32 = 8000;
const MAX_SUBSCRIPTIONS: usize = MAX_CONNECTIONS - 8;
const FRAME_TIMEOUT: Duration = Duration::from_secs(10);
const DISCONNECT_CHECK: Duration = Duration::from_secs(1);

#[derive(Default)]
struct State {
    revision: u64,
    snapshot: Option<Arc<Json>>,
    subscriptions: usize,
    active_status_subscribers: usize,
    wake_sampler: bool,
}
struct Hub {
    instance: String,
    stop: Arc<Event>,
    state: Mutex<State>,
    changed: Condvar,
}
impl Hub {
    fn new(instance: String) -> io::Result<Self> {
        Ok(Self {
            instance,
            stop: Arc::new(Event::new()?),
            state: Mutex::default(),
            changed: Condvar::new(),
        })
    }
    fn shutdown(&self) {
        let _state = self.state.lock().unwrap();
        self.stop.set();
        self.changed.notify_all();
    }

    fn sample_loop(&self, interval: Duration, mut sample: impl FnMut(&str, u64) -> Option<Json>) {
        let mut rev = 0;
        while !self.stop.signaled() {
            rev += 1;
            let Some(row) = sample(&self.instance, rev) else {
                break;
            };
            if self.stop.signaled() {
                break;
            }
            let mut s = self.state.lock().unwrap();
            s.revision = rev;
            s.snapshot = Some(Arc::new(row));
            self.changed.notify_all();
            let start = Instant::now();
            s.wake_sampler = false;
            while !self.stop.signaled() {
                let idle = s.active_status_subscribers == 0;
                if s.wake_sampler && !idle {
                    break;
                }
                let delay = if idle { IDLE } else { interval };
                let Some(remaining) = delay.checked_sub(start.elapsed()) else {
                    break;
                };
                s = self.changed.wait_timeout(s, remaining).unwrap().0;
            }
        }
    }
}

struct StatusGuard<'a> {
    hub: &'a Hub,
    status: bool,
}
impl<'a> StatusGuard<'a> {
    fn reserve(hub: &'a Hub, status: bool) -> Option<Self> {
        let mut s = hub.state.lock().unwrap();
        if s.subscriptions >= MAX_SUBSCRIPTIONS {
            return None;
        }
        s.subscriptions += 1;
        if status {
            s.active_status_subscribers += 1;
            if s.active_status_subscribers == 1 {
                s.wake_sampler = true;
                hub.changed.notify_all();
            }
        }
        Some(Self { hub, status })
    }
}
impl Drop for StatusGuard<'_> {
    fn drop(&mut self) {
        let mut s = self.hub.state.lock().unwrap();
        s.subscriptions -= 1;
        if self.status {
            s.active_status_subscribers -= 1;
            if s.active_status_subscribers == 0 {
                self.hub.changed.notify_all();
            }
        }
    }
}
fn status(hub: &Hub, pipe: &mut Pipe) -> io::Result<()> {
    let mut seen = 0;
    loop {
        let row = {
            let s = hub.state.lock().unwrap();
            let (s, _) = hub
                .changed
                .wait_timeout_while(s, DISCONNECT_CHECK, |s| {
                    s.revision <= seen && !hub.stop.signaled()
                })
                .unwrap();
            if hub.stop.signaled() {
                return Ok(());
            }
            if s.revision <= seen {
                drop(s);
                if !pipe.subscription_open() {
                    return Ok(());
                }
                continue;
            }
            seen = s.revision;
            Arc::clone(s.snapshot.as_ref().unwrap())
        };
        pipe.line(
            &hub.stop,
            protocol::event("status", &hub.instance, seen, &row),
        )?;
    }
}
fn hotkeys(hub: &Hub, pipe: &mut Pipe, heartbeat_ms: u32) -> io::Result<()> {
    let data = Json::object([("available", false.into())]);
    // There are no real hotkey events. Heartbeats do not consume revisions.
    let event = protocol::event("hotkeyHeartbeat", &hub.instance, 0, &data);
    // NamedPipeDeviceClient marks a successful ack as available until the
    // first heartbeat. Publish the real state immediately, then periodically.
    loop {
        pipe.line(&hub.stop, event.clone())?;
        if !pipe.heartbeat_due(&hub.stop, heartbeat_ms) {
            return Ok(());
        }
    }
}

fn serve(
    hub: &Hub,
    mut pipe: Pipe,
    allow_non_interactive: bool,
    heartbeat_ms: u32,
    frame_timeout: Duration,
) -> io::Result<()> {
    let mut buf = [0u8; protocol::MAX];
    let mut frame = Vec::new();
    let mut deadline = None;
    while !hub.stop.signaled() {
        let n = pipe.read(&hub.stop, &mut buf, deadline)?;
        let received = Instant::now();
        if n == 0 {
            break;
        }
        if !allow_non_interactive && !pipe.interactive()? {
            // Never wait for more input under a rejected identity.
            let id = buf[..n]
                .split(|&b| b == b'\n')
                .next()
                .map(|bytes| protocol::parse(bytes).id)
                .unwrap_or(Json::Null);
            return pipe.line_with_timeout(&hub.stop, protocol::error(&id, "AccessDenied"), 100);
        }
        for chunk in buf[..n].split_inclusive(|&b| b == b'\n') {
            let end = deadline.get_or_insert(received + frame_timeout);
            if Instant::now() >= *end {
                return Err(io::ErrorKind::TimedOut.into());
            }
            let body = chunk.strip_suffix(b"\n").unwrap_or(chunk);
            if frame.len() + body.len() > protocol::MAX {
                return pipe.line(&hub.stop, protocol::error(&Json::Null, "InvalidRequest"));
            }
            frame.extend_from_slice(body);
            if body.len() == chunk.len() {
                continue;
            }
            let req = protocol::parse(&frame);
            frame.clear();
            deadline = None;
            let id = &req.id;
            let reply = match req.method {
                Err(code) => protocol::error(id, code),
                Ok(m @ (Method::Snapshot | Method::Capabilities)) => {
                    let row = hub.state.lock().unwrap().snapshot.clone();
                    match row {
                        None => protocol::error(id, "Busy"),
                        Some(row) if m == Method::Capabilities => {
                            protocol::result(id, &protocol::capabilities(&row))
                        }
                        Some(row) => protocol::result(id, &row),
                    }
                }
                Ok(m @ (Method::Status | Method::Hotkey)) => {
                    let Some(_subscription) = StatusGuard::reserve(hub, m == Method::Status) else {
                        return pipe.line(&hub.stop, protocol::error(id, "Busy"));
                    };
                    pipe.line(
                        &hub.stop,
                        protocol::result(id, &Json::object([("subscribed", true.into())])),
                    )?;
                    return if m == Method::Status {
                        status(hub, &mut pipe)
                    } else {
                        hotkeys(hub, &mut pipe, heartbeat_ms)
                    };
                }
            };
            pipe.line(&hub.stop, reply)?;
        }
    }
    Ok(())
}

fn transient(error: &io::Error) -> bool {
    // Resource pressure, broken/disconnected/busy pipe, or cancelled accept.
    matches!(
        error.raw_os_error(),
        Some(4 | 8 | 14 | 109 | 121 | 230..=233 | 995 | 1450 | 1453 | 1455 | 1816)
    )
}

fn backoff(stop: &Event, delay: &mut u32) {
    stop.wait(*delay);
    *delay = (*delay * 2).min(1000);
}

fn create_pipe(hub: &Hub, name: &str, first: bool) -> io::Result<Pipe> {
    let mut delay = 20;
    while !hub.stop.signaled() {
        match Pipe::create(name, first) {
            Err(e) if first && e.raw_os_error() == Some(231) => return Err(e),
            Err(e) if transient(&e) => backoff(&hub.stop, &mut delay),
            result => return result,
        }
    }
    Err(io::ErrorKind::Interrupted.into())
}

fn listen(hub: &Arc<Hub>, cfg: &Config, first: Pipe, heartbeat_ms: u32) -> io::Result<()> {
    let mut workers: Vec<thread::JoinHandle<()>> = Vec::new();
    let mut pending = Some(first);
    let mut delay = 20;
    let result = (|| {
        while !hub.stop.signaled() {
            workers.retain(|w| !w.is_finished());
            if workers.len() >= MAX_CONNECTIONS {
                // All instances are serving clients. Don't accept and discard RPCs.
                hub.stop.wait(25);
                continue;
            }
            let mut client = match pending.take() {
                Some(pipe) => pipe,
                None => create_pipe(hub, &cfg.pipe, workers.is_empty())?,
            };
            match client.connect(&hub.stop) {
                Err(_) if hub.stop.signaled() => break,
                Err(e) if transient(&e) => {
                    backoff(&hub.stop, &mut delay);
                    continue;
                }
                Err(e) => return Err(e),
                Ok(()) => {}
            }
            delay = 20;
            // Include the accepted client in the count before creating a listener.
            // Overlap instances where possible so short RPCs keep the name alive.
            if workers.len() + 1 < MAX_CONNECTIONS {
                match Pipe::create(&cfg.pipe, false) {
                    Ok(pipe) => pending = Some(pipe),
                    // Dispatch this client without waiting for a new slot.
                    // The next iteration retries creation with bounded backoff.
                    Err(e) if transient(&e) => {}
                    Err(e) => return Err(e),
                }
            }
            let hub = Arc::clone(hub);
            let allow = cfg.allow_non_interactive;
            workers.push(thread::Builder::new().spawn(move || {
                let _ = serve(&hub, client, allow, heartbeat_ms, FRAME_TIMEOUT);
            })?);
        }
        Ok(())
    })();
    let stopped = hub.stop.signaled();
    hub.shutdown();
    drop(pending);
    for w in workers {
        let _ = w.join();
    }
    if stopped { Ok(()) } else { result }
}

pub fn run(cfg: Config, instance: String) -> io::Result<()> {
    let hub = Arc::new(Hub::new(instance)?);
    let _ctrl = Console::listen(&hub.stop)?;
    let pipe = create_pipe(&hub, &cfg.pipe, true)?;
    let sampler = Arc::clone(&hub);
    let interval = cfg.interval;
    let task = thread::Builder::new().spawn(move || {
        let mut telemetry = Telemetry::new(&sampler.stop);
        sampler.sample_loop(interval, |id, rev| telemetry.sample(id, rev));
    })?;
    let result = listen(&hub, &cfg, pipe, HEARTBEAT_MS);
    task.join()
        .map_err(|_| io::Error::other("Sampler failed"))?;
    result
}
#[cfg(test)]
#[path = "pipe_tests.rs"]
mod tests;
