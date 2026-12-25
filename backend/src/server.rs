use crate::{
    daily::DailySmooth,
    engine::{Engine, Firmware},
    events::{Events, Token},
    fault::{Fault, Result as DeviceResult},
    json::Json,
    pipe::{Console, Event, Link, MAX_CONNECTIONS, Pipe},
    policy::sample_interval,
    power::PowrProf,
    protocol::{self, Access, Command, Method},
    storage::FileStore,
    telemetry::Telemetry,
    win,
    wmi::{EventTarget, Watcher},
};
use std::io;
use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::thread;
use std::time::{Duration, Instant};

const HEARTBEAT_MS: u32 = 8000;
const MAX_SUBSCRIPTIONS: usize = MAX_CONNECTIONS - 8;
const FRAME_TIMEOUT: Duration = Duration::from_secs(10);
const DISCONNECT_CHECK: Duration = Duration::from_millis(750);

struct Config {
    pipe: String,
    allow_non_interactive: bool,
}
struct Ticket {
    cmd: Command,
    baseline: Arc<Json>,
    generation: u64,
    submitted: Instant,
    client: Link,
    cancelled: Arc<AtomicBool>,
    reply: mpsc::Sender<DeviceResult<Json>>,
}
const WRITE_BUDGET: Duration = Duration::from_secs(9);
impl Ticket {
    fn valid(&self, epoch: &Event) -> bool {
        !epoch.signaled()
            && !self.cancelled.load(Ordering::Acquire)
            && self.submitted.elapsed() < WRITE_BUDGET
            && self.client.open()
    }
}
#[derive(Default)]
struct State {
    revision: u64,
    snapshot: Option<Arc<Json>>,
    subscriptions: usize,
    active_status_subscribers: usize,
    wake_sampler: bool,
    events: Events,
    verified: bool,
    daily: bool,
    epoch: Option<Arc<Event>>,
    pending: Option<Ticket>,
    writing: bool,
}
impl State {
    fn publish(&mut self, mut row: Json) {
        self.revision += 1;
        row.set("revision", self.revision);
        row.set("deviceGeneration", self.events.generation);
        self.events.merge(&mut row);
        self.snapshot = Some(Arc::new(row));
    }
    fn update_events(&mut self) {
        if let Some(previous) = self.snapshot.as_deref() {
            let mut next = previous.clone();
            self.events.merge(&mut next);
            if next != *previous {
                self.publish(next);
            }
        }
    }
    fn access(&self, interactive: bool) -> Access {
        Access {
            verified: self.verified,
            interactive,
            daily: self.daily,
            hotkeys: self.events.live,
        }
    }
    fn cancel(&mut self) {
        if let Some(e) = self.epoch.take() {
            e.set();
        }
        if let Some(ticket) = self.pending.take() {
            let _ = ticket.reply.send(Err(Fault::Busy));
        }
    }
}
pub struct Hub {
    instance: String,
    production: bool,
    stop: Arc<Event>,
    state: Mutex<State>,
    changed: Condvar,
}
impl Hub {
    fn new(instance: String) -> io::Result<Self> {
        Ok(Self {
            instance,
            production: false,
            stop: Arc::new(Event::new()?),
            state: Mutex::default(),
            changed: Condvar::new(),
        })
    }
    pub fn service() -> io::Result<Arc<Self>> {
        let mut hub = Self::new(win::instance()?)?;
        hub.production = true;
        Ok(Arc::new(hub))
    }
    pub fn shutdown(&self) {
        self.stop.set();
        self.state.lock().unwrap().cancel();
        self.changed.notify_all();
    }
    pub fn invalidate(&self, suspended: bool) {
        let mut s = self.state.lock().unwrap();
        s.events.invalidate(suspended);
        s.cancel();
        s.verified = false;
        s.daily = false;
        s.snapshot = None;
        s.wake_sampler = true;
        self.changed.notify_all();
    }
    fn submit(&self, pipe: &Pipe, cmd: Command) -> DeviceResult<Json> {
        if !self.production {
            return Err(Fault::Unavailable);
        }
        // Re-impersonate on the worker that read the complete frame. The
        // sampler receives no token or arbitrary user-selected WMI arguments.
        if !pipe.interactive().unwrap_or(false) {
            return Err(Fault::Denied);
        }
        let submitted = Instant::now();
        let (reply, rx) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        {
            let mut s = self.state.lock().unwrap();
            if s.writing || s.pending.is_some() || s.events.suspended || self.stop.signaled() {
                return Err(Fault::Busy);
            }
            let baseline = s.snapshot.clone().ok_or(Fault::Busy)?;
            s.access(true).authorize(cmd, &baseline)?;
            s.pending = Some(Ticket {
                cmd,
                baseline,
                generation: s.events.generation,
                submitted,
                client: pipe.link(),
                cancelled: cancelled.clone(),
                reply,
            });
            self.changed.notify_all();
        }
        match rx.recv_timeout(WRITE_BUDGET) {
            Ok(out) => out,
            Err(_) => {
                cancelled.store(true, Ordering::Release);
                Err(Fault::Timeout)
            }
        }
    }
    fn sampler(&self) -> io::Result<()> {
        let store = if self.production {
            FileStore::program_data()
        } else {
            FileStore::disabled()
        };
        let mut engine = Engine::new(DailySmooth::new(PowrProf, store));
        while !self.stop.signaled() {
            let epoch = Arc::new(Event::new()?);
            let generation = {
                let s = self.state.lock().unwrap();
                let mut s = self
                    .changed
                    .wait_while(s, |s| s.events.suspended && !self.stop.signaled())
                    .unwrap();
                if self.stop.signaled() {
                    return Ok(());
                }
                s.epoch = Some(epoch.clone());
                s.events.generation
            };
            // A suspend signals this generation's private event, retiring
            // outstanding PDH waits, WMI queries and all cached measurements.
            engine.new_generation();
            let mut device = Telemetry::new(&epoch);
            let mut last = None::<Instant>;
            loop {
                let mut s = self.state.lock().unwrap();
                if epoch.signaled() || self.stop.signaled() || s.events.generation != generation {
                    break;
                }
                if let Some(ticket) = s.pending.take() {
                    if ticket.generation != generation
                        || ticket.submitted.elapsed() >= Duration::from_secs(1)
                    {
                        let _ = ticket.reply.send(Err(Fault::Busy));
                        continue;
                    }
                    let Some(mut row) = s.snapshot.as_deref().cloned() else {
                        let _ = ticket.reply.send(Err(Fault::Busy));
                        continue;
                    };
                    if !protocol::same_controls(&ticket.baseline, &row) {
                        let _ = ticket.reply.send(Err(Fault::Busy));
                        continue;
                    }
                    let access = s.access(self.production);
                    s.writing = true;
                    drop(s);
                    let valid = || ticket.valid(&epoch) && !self.stop.signaled();
                    let outcome = engine.execute(ticket.cmd, access, &mut row, &device, &valid);
                    let verified = device.verified();
                    let daily = engine.update(&mut row, generation, verified);
                    let mut s = self.state.lock().unwrap();
                    s.writing = false;
                    if !epoch.signaled()
                        && s.events.generation == generation
                        && !self.stop.signaled()
                    {
                        s.verified = verified;
                        s.daily = daily;
                        s.publish(row);
                        s.wake_sampler = true;
                        let _ = ticket.reply.send(outcome);
                    } else {
                        let _ = ticket.reply.send(Err(Fault::Timeout));
                    }
                    self.changed.notify_all();
                    continue;
                }
                let interval = sample_interval(s.active_status_subscribers, engine.smart);
                if !s.wake_sampler
                    && let Some(remaining) = last.and_then(|t| interval.checked_sub(t.elapsed()))
                {
                    drop(self.changed.wait_timeout(s, remaining).unwrap());
                    continue;
                }
                let touch_revision = s.events.touch_revision;
                let revision = s.revision + 1;
                s.wake_sampler = false;
                drop(s);
                let Some(mut row) = device.sample(&self.instance, revision) else {
                    break;
                };
                if epoch.signaled() {
                    break;
                }
                if self.production {
                    engine.sample(&mut row, &device, Instant::now(), &|| {
                        !epoch.signaled() && !self.stop.signaled()
                    });
                }
                let verified = device.verified() && self.production;
                let daily = engine.update(&mut row, generation, verified);
                let mut s = self.state.lock().unwrap();
                if epoch.signaled() || self.stop.signaled() || s.events.generation != generation {
                    break;
                }
                s.verified = verified;
                s.daily = daily;
                s.events.sampled_touch(touch_revision, device.touch_sample);
                s.publish(row);
                last = Some(Instant::now());
                self.changed.notify_all();
            }
        }
        Ok(())
    }
    fn watch(self: Arc<Self>) {
        let target: Arc<dyn EventTarget> = self.clone();
        while !self.stop.signaled() {
            let token = {
                let s = self.state.lock().unwrap();
                let mut s = self
                    .changed
                    .wait_while(s, |s| {
                        (!s.verified || s.events.suspended) && !self.stop.signaled()
                    })
                    .unwrap();
                if self.stop.signaled() {
                    return;
                }
                s.events.start()
            };
            let watcher = Watcher::start(Arc::downgrade(&target), token);
            {
                let mut s = self.state.lock().unwrap();
                if watcher.is_some() && s.verified {
                    s.events.ready(token);
                    self.changed.notify_all();
                    s = self
                        .changed
                        .wait_while(s, |s| {
                            s.events.current(token) && s.verified && !self.stop.signaled()
                        })
                        .unwrap();
                }
                if s.events.ended(token) {
                    s.update_events();
                }
                self.changed.notify_all();
            }
            drop(watcher);
            let s = self.state.lock().unwrap();
            drop(
                self.changed
                    .wait_timeout_while(s, Duration::from_secs(3), |s| {
                        s.events.generation == token.generation && !self.stop.signaled()
                    })
                    .unwrap(),
            );
        }
    }
}
impl EventTarget for Hub {
    fn received(&self, token: Token, force: u32) {
        let mut s = self.state.lock().unwrap();
        if self.stop.signaled() || !s.verified {
            return;
        }
        if s.events
            .indicate(token, force, &self.instance, &win::timestamp())
        {
            s.update_events();
            if matches!(force, 0x41 | 0x42 | 0x50 | 0x51) {
                s.wake_sampler = true
            }
            self.changed.notify_all();
        }
    }
    fn ended(&self, token: Token) {
        let mut s = self.state.lock().unwrap();
        if s.events.ended(token) {
            s.update_events();
            self.changed.notify_all();
        }
    }
}

#[cfg(test)]
impl Hub {
    const IDLE: Duration = Duration::from_secs(20);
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
                let delay = if idle { Self::IDLE } else { interval };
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
    client: Option<u64>,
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
        let client = (!status).then(|| s.events.subscribe());
        Some(Self {
            hub,
            status,
            client,
        })
    }
}
impl Drop for StatusGuard<'_> {
    fn drop(&mut self) {
        let mut s = self.hub.state.lock().unwrap();
        s.subscriptions -= 1;
        if let Some(id) = self.client {
            s.events.unsubscribe(id)
        }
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
                    (s.revision <= seen || s.snapshot.is_none()) && !hub.stop.signaled()
                })
                .unwrap();
            if hub.stop.signaled() {
                return Ok(());
            }
            if s.revision <= seen || s.snapshot.is_none() {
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
fn hotkeys(hub: &Hub, pipe: &mut Pipe, client: u64, heartbeat_ms: u32) -> io::Result<()> {
    let interval = Duration::from_millis(heartbeat_ms.into());
    let mut due = Instant::now();
    let mut available = None;
    while !hub.stop.signaled() && pipe.subscription_open() {
        let mut s = hub.state.lock().unwrap();
        let live = s.events.live;
        let line = match s.events.next(client) {
            Err(()) => return Ok(()),
            Ok(Some(n)) => protocol::event("hotkey", &hub.instance, n.revision, &n.data),
            Ok(None) if available != Some(live) || Instant::now() >= due => {
                available = Some(live);
                protocol::event(
                    "hotkeyHeartbeat",
                    &hub.instance,
                    s.events.revision,
                    &Json::object([("available", live.into())]),
                )
            }
            Ok(None) => {
                let wait = due
                    .saturating_duration_since(Instant::now())
                    .min(DISCONNECT_CHECK);
                drop(hub.changed.wait_timeout(s, wait).unwrap());
                continue;
            }
        };
        drop(s);
        pipe.line(&hub.stop, line)?;
        due = Instant::now() + interval;
    }
    Ok(())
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
        let interactive = pipe.interactive()?;
        if !allow_non_interactive && !interactive {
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
                    let (row, access) = {
                        let s = hub.state.lock().unwrap();
                        (s.snapshot.clone(), s.access(hub.production && interactive))
                    };
                    match row {
                        None => protocol::error(id, "Busy"),
                        Some(row) if m == Method::Capabilities => {
                            protocol::result(id, &protocol::capabilities(&row, access))
                        }
                        Some(row) => protocol::result(id, &row),
                    }
                }
                Ok(Method::Write(cmd)) => match hub.submit(&pipe, cmd) {
                    Ok(data) => protocol::result(id, &data),
                    Err(why) => protocol::fault(id, why),
                },
                Ok(m @ (Method::Status | Method::Hotkey)) => {
                    let Some(subscription) = StatusGuard::reserve(hub, m == Method::Status) else {
                        return pipe.line(&hub.stop, protocol::error(id, "Busy"));
                    };
                    pipe.line(
                        &hub.stop,
                        protocol::result(id, &Json::object([("subscribed", true.into())])),
                    )?;
                    return if m == Method::Status {
                        status(hub, &mut pipe)
                    } else {
                        hotkeys(hub, &mut pipe, subscription.client.unwrap(), heartbeat_ms)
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

fn run(hub: Arc<Hub>, pipe_name: String, ready: impl FnOnce()) -> io::Result<()> {
    let cfg = Config {
        pipe: pipe_name,
        allow_non_interactive: !hub.production,
    };
    let first = create_pipe(&hub, &cfg.pipe, true)?;
    let sampler = hub.clone();
    let sample = thread::Builder::new()
        .name("device".into())
        .spawn(move || {
            let result = sampler.sampler();
            sampler.shutdown();
            result
        })?;
    let watcher = if hub.production {
        let target = hub.clone();
        match thread::Builder::new()
            .name("hotkeys".into())
            .spawn(move || target.watch())
        {
            Ok(t) => Some(t),
            Err(e) => {
                hub.shutdown();
                let _ = sample.join();
                return Err(e);
            }
        }
    } else {
        None
    };
    ready();
    let result = listen(&hub, &cfg, first, HEARTBEAT_MS);
    hub.shutdown();
    let stopped = sample.join();
    if let Some(w) = watcher {
        w.join().map_err(|_| io::Error::other("Watcher failed"))?;
    }
    stopped.map_err(|_| io::Error::other("Sampler failed"))??;
    result
}
pub fn production(hub: Arc<Hub>, ready: impl FnOnce()) -> io::Result<()> {
    run(hub, protocol::PRODUCTION.into(), ready)
}
pub fn private(pipe_name: String) -> io::Result<()> {
    let hub = Arc::new(Hub::new(win::instance()?)?);
    let _handler = Console::listen(&hub.stop)?;
    run(hub, pipe_name, || {})
}
pub fn once() -> io::Result<()> {
    let stop = Arc::new(Event::new()?);
    let _handler = Console::listen(&stop)?;
    if let Some(mut row) = Telemetry::new(&stop).sample(&win::instance()?, 1) {
        row.set("deviceGeneration", 0u64);
        println!("{row}");
    }
    Ok(())
}
#[cfg(test)]
#[path = "pipe_tests.rs"]
mod tests;
