//! Windows workers own all blocking IPC, COM and device operations. A bounded
//! mailbox posts back to the event loop; only the Slint thread mutates View.
use super::{Action, Controller, Dashboard, Ui, View, view};
use crate::Osd;
use mechrevo_control::{
    device::Update,
    entry::Options,
    native::{
        self,
        kernel::{self, Event, Instance, Notice},
        pipe::{self, Stream},
        window,
    },
    prefs::{self, Change},
    protocol::*,
    session::*,
};
use slint::{CloseRequestResponse, ComponentHandle, Timer, TimerMode};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant, SystemTime},
};

enum Msg {
    Stream(Stream),
    Pair(u64, Result<(Box<Snapshot>, Caps)>),
    Confirmation(u64, Result<Box<Snapshot>>),
    Session(u64, bool, Result<Box<Session>>),
    Done(Command, u64, Result<Command>),
    Notice(Notice),
}
#[derive(Clone)]
struct Mail {
    sender: SyncSender<Msg>,
    window: slint::Weak<Dashboard>,
}
impl Mail {
    fn send(&self, msg: Msg) -> bool {
        self.sender.send(msg).is_ok()
            && self
                .window
                .upgrade_in_event_loop(|app| app.global::<Ui>().invoke_dispatch())
                .is_ok()
    }
}
pub struct Live {
    stop: Arc<Event>,
    instance: Arc<Instance>,
    mail: Mail,
    rx: Receiver<Msg>,
    epoch: Arc<AtomicU64>,
    reading: bool,
    again: bool,
    session_reading: bool,
    session_again: Option<bool>,
    session_id: u64,
    session_generation: u64,
    requests: [Arc<OrderedDeviceWrites>; 9],
    first: [u64; 9],
    radios: [Permit; 2],
    auto_ac: Option<bool>,
    ticks: u32,
    last_status: Instant,
    hot_instance: Option<String>,
}
impl Live {
    pub fn new(app: &Dashboard, instance: Arc<Instance>) -> Result<Self> {
        let (sender, rx) = mpsc::sync_channel(64);
        Ok(Self {
            stop: Arc::new(Event::new(true, None)?),
            instance,
            mail: Mail {
                sender,
                window: app.as_weak(),
            },
            rx,
            epoch: Default::default(),
            reading: false,
            again: false,
            session_reading: false,
            session_again: None,
            session_id: 0,
            session_generation: 0,
            requests: Default::default(),
            first: Default::default(),
            radios: Default::default(),
            auto_ac: None,
            ticks: 0,
            last_status: Instant::now(),
            hot_instance: None,
        })
    }
    pub fn stop(&self) {
        self.instance.closing.set();
        self.stop.set();
    }
    fn setup(&mut self, v: &mut View) {
        let (stop, instance, mail) = (self.stop.clone(), self.instance.clone(), self.mail.clone());
        thread::spawn(move || {
            instance.listen(&stop, |notice| {
                mail.send(Msg::Notice(notice));
            })
        });
        if v.opt.demo {
            return;
        }
        v.session.tray = kernel::ready(&v.opt);
        if !v.opt.diagnostic
            && let Some(path) = prefs::path()
        {
            match prefs::load(&path) {
                Ok(p) => v.prefs = p,
                Err(_) => v.message = "设置不可读，已保留原文件".into(),
            }
        }
        self.refresh(&v.opt);
        self.session(&v.opt, false);
        for hot in [true, false] {
            let (opt, mail, stop, epoch) = (
                v.opt.clone(),
                self.mail.clone(),
                self.stop.clone(),
                self.epoch.clone(),
            );
            thread::spawn(move || {
                pipe::listen(opt, stop, hot, move |msg| {
                    if matches!(msg, Stream::Disconnected(false, _)) {
                        epoch.fetch_add(1, Ordering::AcqRel);
                    }
                    mail.send(Msg::Stream(msg))
                })
            });
        }
    }
    fn refresh(&mut self, opt: &Options) {
        if opt.demo {
            return;
        }
        if self.reading {
            self.again = true;
            return;
        }
        self.reading = true;
        let (opt, stop, mail, ticket) = (
            opt.clone(),
            self.stop.clone(),
            self.mail.clone(),
            self.epoch.load(Ordering::Acquire),
        );
        thread::spawn(move || {
            mail.send(Msg::Pair(
                ticket,
                pipe::read(&opt, &stop).map(|(s, c)| (Box::new(s), c)),
            ));
        });
    }
    pub fn write(&self, v: &mut View, c: Control) {
        if !v.device.can_write(c) || v.opt.isolated() {
            return;
        }
        let Some(s) = v.device.snapshot.clone() else {
            return;
        };
        v.device.pending = true;
        v.device.failed = false;
        let (opt, stop, mail, epoch) = (
            v.opt.clone(),
            self.stop.clone(),
            self.mail.clone(),
            self.epoch.clone(),
        );
        let ticket = epoch.load(Ordering::Acquire);
        thread::spawn(move || {
            mail.send(Msg::Confirmation(
                ticket,
                pipe::write(&opt, &stop, c, &s, &epoch, ticket).map(Box::new),
            ));
        });
    }
    fn session(&mut self, opt: &Options, details: bool) {
        if opt.demo {
            return;
        }
        if self.session_reading {
            self.session_again = Some(self.session_again.unwrap_or(false) || details);
            return;
        }
        self.session_reading = true;
        let (opt, stop, mail, seq) = (
            opt.clone(),
            self.stop.clone(),
            self.mail.clone(),
            self.session_id,
        );
        thread::spawn(move || {
            mail.send(Msg::Session(
                seq,
                details,
                native::read_session(&opt, details, &stop).map(Box::new),
            ));
        });
    }
    fn auto(&mut self, v: &mut View) {
        if v.opt.isolated()
            || !v.local_enabled()
            || !v.prefs.auto_hz
            || v.opt.hosted(v.session.tray)
        {
            return;
        }
        if v.session.ac.is_none() || self.auto_ac == v.session.ac {
            return;
        }
        let (Some(target), Some(current)) = (v.session.auto_rate(), v.session.hz) else {
            return;
        };
        self.auto_ac = v.session.ac;
        if current != target {
            self.command(v, Command::Display(target, v.session.ac));
        }
    }
    pub fn preference(&mut self, v: &mut View, change: Change) {
        if v.opt.isolated() {
            return;
        }
        let Some(path) = prefs::path() else {
            v.message = "找不到用户设置目录".into();
            return;
        };
        match prefs::save(&path, change) {
            Ok(p) => {
                v.prefs = p;
                v.message.clear();
                if kernel::ready(&v.opt) {
                    kernel::signal(&v.opt.tray("ReloadSettings"));
                }
                if matches!(change, Change::AutoHz(_)) {
                    self.requests[2].reserve();
                    v.busy[2] = false;
                    self.auto_ac = None;
                    self.auto(v);
                }
            }
            Err(_) => v.message = "设置被占用或损坏，未覆盖".into(),
        }
    }
    pub fn other(&mut self, v: &mut View, a: Action) {
        match a {
            Action::Refresh => self.refresh(&v.opt),
            Action::SessionRefresh => self.session(&v.opt, true),
            Action::WifiPage | Action::BluetoothPage if !v.opt.isolated() => {
                let uri = if a == Action::WifiPage {
                    "ms-settings:network-wifi"
                } else {
                    "ms-settings:bluetooth"
                };
                if let Err(e) = native::shell::settings(uri) {
                    v.message = e
                }
            }
            _ => (),
        }
    }
    pub fn command(&mut self, v: &mut View, cmd: Command) {
        if v.opt.isolated() || !v.local_enabled() {
            return;
        }
        let mut consent = None;
        if let Command::Set(kind @ (Switch::Wifi | Switch::Bluetooth), _) = cmd {
            let Some(guard) = self.radios[usize::from(kind == Switch::Bluetooth)].try_enter()
            else {
                v.message = "上一项无线电操作仍在等待系统确认".into();
                return;
            };
            match native::radio::request_access(guard) {
                Ok(p) => consent = Some(p),
                Err(e) => {
                    v.message = e;
                    return;
                }
            }
        }
        let slot = cmd.slot();
        let order = self.requests[slot].clone();
        let seq = order.reserve();
        if !v.busy[slot] {
            self.first[slot] = seq;
        }
        self.session_id += 1;
        let expected = v.session.clone();
        // Backend disconnects invalidate only firmware transactions. Local
        // writes use per-control ordering and a fresh Windows preflight.
        let (opt, stop, mail) = (v.opt.clone(), self.stop.clone(), self.mail.clone());
        let batch = Batch {
            epoch: self.session_generation,
            first: self.first[slot],
        };
        let slider = matches!(cmd, Command::Volume(_) | Command::Brightness(_));
        match cmd {
            Command::Brightness(n) => v.brightness = Some(n),
            Command::Volume(n) => v.volume = Some(n),
            _ => (),
        }
        v.busy[slot] = true;
        v.message = "正在确认…".into();
        let start = move || {
            if !order.current(seq) || stop.wait(0) {
                return;
            }
            thread::spawn(move || {
                let valid = || !stop.wait(0) && order.current(seq);
                if let Some(result) = order.run(seq, batch, cmd, expected, |before| {
                    native::write_session(&opt, cmd, before, consent, &stop, &valid)
                }) {
                    mail.send(Msg::Done(cmd, seq, result));
                }
            });
        };
        if slider {
            Timer::single_shot(Duration::from_millis(120), start)
        } else {
            start()
        }
    }
    fn update_session(
        &mut self,
        v: &mut View,
        seq: u64,
        details: bool,
        result: Result<Box<Session>>,
    ) {
        self.session_reading = false;
        if seq == self.session_id && !v.busy.iter().any(|b| *b) {
            match result {
                Ok(mut s) => {
                    if !details
                        && s.wifi_connected == Some(true)
                        && v.session.wifi_connected == Some(true)
                    {
                        s.ssid = v.session.ssid.take();
                    }
                    if details {
                        v.message = if s.wifi_connected == Some(true) && s.ssid.is_none() {
                            "已连接，网络名称不可用"
                        } else {
                            "已刷新"
                        }
                        .into()
                    }
                    self.session_generation += 1;
                    v.session = *s;
                    self.auto(v);
                }
                Err(e) => v.message = e,
            }
        } else if details {
            self.session_again = Some(true);
        }
        if !v.busy.iter().any(|b| *b)
            && let Some(next) = self.session_again.take()
        {
            self.session(&v.opt, next);
        }
    }
    fn invalidate(&mut self, v: &mut View, reason: String) {
        self.epoch.fetch_add(1, Ordering::AcqRel);
        v.device.disconnected(reason);
    }
    fn frame(&mut self, v: &mut View, frame: Frame) -> Option<Osd> {
        let update = match frame {
            Frame::Status(s) => {
                let changed = v
                    .device
                    .snapshot
                    .as_ref()
                    .is_none_or(|old| !s.same_device(old));
                let sample = changed
                    || v.device
                        .snapshot
                        .as_ref()
                        .is_none_or(|old| old.timestamp != s.timestamp);
                let identity = (s.instance_id.clone(), s.device_generation, s.revision);
                let watts = s.package_w;
                let update = v.device.observe(*s);
                // Same-device status can coalesce several revisions while a
                // write is in flight. A gap refreshes capabilities but does
                // not invalidate a successful same-handle readback.
                if update == Update::Refresh && (changed || !v.device.online()) {
                    self.epoch.fetch_add(1, Ordering::AcqRel);
                }
                if update != Update::Ignore
                    && sample
                    && v.device.snapshot.as_ref().is_some_and(|s| {
                        s.instance_id == identity.0
                            && s.device_generation == identity.1
                            && s.revision == identity.2
                    })
                {
                    if changed {
                        v.history = Default::default();
                    }
                    v.history.push(watts);
                }
                if update != Update::Ignore {
                    self.last_status = Instant::now();
                }
                update
            }
            Frame::Heartbeat(id, yes) => {
                let update = v.device.heartbeat(&id, yes);
                self.hot_instance = yes.then_some(id);
                update
            }
            Frame::Hotkey(id, rev, key) => {
                let previous = v.device.last_key.as_ref().map(|k| k.id.clone());
                let update = v.device.key(&id, rev, key, SystemTime::now());
                if update == Update::Refresh {
                    self.refresh(&v.opt);
                }
                if let Some(key) = &v.device.last_key
                    && previous.as_ref() != Some(&key.id)
                {
                    self.hot_instance = Some(id);
                    if matches!(key.code, 0xa1 | 0xa2) {
                        self.session(&v.opt, false)
                    }
                    if !v.opt.hosted(v.session.tray) {
                        return Some(view::osd(key));
                    }
                }
                return None;
            }
        };
        if update == Update::Refresh {
            self.refresh(&v.opt);
        }
        None
    }
    fn accept(&mut self, app: &Dashboard, v: &mut View, msg: Msg) -> Option<Osd> {
        match msg {
            Msg::Notice(Notice::Exit) => {
                self.stop();
                let _ = slint::quit_event_loop();
            }
            Msg::Notice(Notice::Activate) => {
                if !self.instance.closing.wait(0) && window::activate(app.window()) {
                    self.instance.activated.set();
                }
            }
            Msg::Notice(Notice::TrayChanged) => {
                if v.opt.isolated() {
                    return None;
                }
                v.session.tray = kernel::ready(&v.opt);
                v.session.win_locked = kernel::win_key(&v.opt);
                if let Some(path) = prefs::path()
                    && let Ok(p) = prefs::load(&path)
                {
                    v.prefs = p;
                }
                if v.session.tray {
                    self.requests[2].reserve();
                    v.busy[2] = false;
                }
                self.auto_ac = None;
                self.session(&v.opt, false);
            }
            Msg::Pair(ticket, result) => {
                self.reading = false;
                if ticket == self.epoch.load(Ordering::Acquire) {
                    match result {
                        Ok((s, caps)) => {
                            let new = v
                                .device
                                .snapshot
                                .as_ref()
                                .is_none_or(|old| !old.same_device(&s));
                            let sample = new
                                || v.device
                                    .snapshot
                                    .as_ref()
                                    .is_none_or(|old| old.timestamp != s.timestamp);
                            let watts = s.package_w;
                            if v.device.confirm(*s, caps) && sample {
                                if new {
                                    v.history = Default::default();
                                    self.epoch.fetch_add(1, Ordering::AcqRel);
                                }
                                v.history.push(watts);
                            }
                            v.device.hotkeys = v.device.online()
                                && self.hot_instance.as_deref()
                                    == v.device.snapshot.as_ref().map(|s| s.instance_id.as_str());
                            self.last_status = Instant::now();
                        }
                        Err(reason) => self.invalidate(v, reason),
                    }
                } else {
                    self.again = true
                }
                if self.again {
                    self.again = false;
                    self.refresh(&v.opt);
                }
            }
            Msg::Stream(Stream::Data(frame)) => return self.frame(v, frame),
            Msg::Stream(Stream::Ready(hot)) => {
                if hot {
                    self.hot_instance = None;
                    v.device.hotkeys = false;
                }
                if !v.device.online() && !self.reading {
                    self.refresh(&v.opt);
                }
            }
            Msg::Stream(Stream::Disconnected(hot, e)) => {
                if hot {
                    self.hot_instance = None;
                    v.device.hotkeys = false;
                } else {
                    self.invalidate(v, e)
                }
            }
            Msg::Confirmation(ticket, result) => {
                v.device
                    .complete_write(result, ticket == self.epoch.load(Ordering::Acquire));
                if v.device.failed {
                    self.epoch.fetch_add(1, Ordering::AcqRel);
                }
                self.refresh(&v.opt);
            }
            Msg::Session(seq, details, result) => self.update_session(v, seq, details, result),
            Msg::Done(cmd, seq, result) => {
                let slot = cmd.slot();
                if !self.requests[slot].current(seq) {
                    return None;
                }
                v.busy[slot] = false;
                self.session_id += 1;
                match cmd {
                    Command::Volume(_) => v.volume = None,
                    Command::Brightness(_) => v.brightness = None,
                    _ => (),
                }
                v.message = match result {
                    Ok(confirmed) if v.local_enabled() => {
                        v.session.apply_confirmed(confirmed);
                        "已确认".into()
                    }
                    Ok(_) => "请刷新查看当前状态".into(),
                    Err(e) => e,
                };
                self.session(&v.opt, false);
            }
        }
        None
    }
}
impl Controller {
    pub fn tick(&mut self) {
        let l = &mut self.live;
        l.ticks = l.ticks.wrapping_add(1);
        // Subscriptions reconnect on their own. Keep a fallback only for
        // silent/legacy streams, never poll alongside regular status frames.
        if !l.reading && l.last_status.elapsed() > Duration::from_secs(6) {
            l.last_status = Instant::now();
            l.refresh(&self.view.opt);
        }
        let auto = self.view.prefs.auto_hz && !self.view.opt.hosted(self.view.session.tray);
        let power = auto && native::display::ac() != self.view.session.ac;
        if power || l.ticks.is_multiple_of(8) {
            l.session(&self.view.opt, false);
        }
    }
    fn dispatch(&mut self, app: &Dashboard) {
        let mut changed = false;
        while let Ok(msg) = self.live.rx.try_recv() {
            if let Some(osd) = self.live.accept(app, &mut self.view, msg) {
                self.toast(app, osd);
            }
            changed = true;
        }
        if changed {
            self.view.render(app)
        }
    }
}
pub fn install(app: &Dashboard, state: &Rc<RefCell<Controller>>) -> Result<()> {
    let mut controller = state.borrow_mut();
    let Controller { view, live, .. } = &mut *controller;
    live.setup(view);
    let owner = state.clone();
    let weak = app.as_weak();
    app.global::<Ui>().on_dispatch(move || {
        if let Some(app) = weak.upgrade() {
            owner.borrow_mut().dispatch(&app)
        }
    });
    let owner = state.clone();
    let weak = app.as_weak();
    app.window().on_close_requested(move || {
        let owner = owner.borrow();
        let v = &owner.view;
        if !v.opt.isolated()
            && v.prefs.close_to_tray
            && !v.opt.hosted(kernel::ready(&v.opt))
            && weak.upgrade().is_some_and(|app| window::park(app.window()))
        {
            return CloseRequestResponse::KeepWindowShown;
        }
        owner.live.stop();
        CloseRequestResponse::HideWindow
    });
    Ok(())
}
pub fn wait_for_hwnd(app: &Dashboard, state: &Rc<RefCell<Controller>>) -> Rc<Timer> {
    let weak = app.as_weak();
    let owner = state.clone();
    let timer = Rc::new(Timer::default());
    let active = Rc::downgrade(&timer);
    let started = Instant::now();
    let ready = move || {
        let Some(app) = weak.upgrade() else { return };
        let owner = owner.borrow();
        let v = &owner.view;
        if window::style(app.window(), v.prefs.light) {
            if let Some(timer) = active.upgrade() {
                timer.stop();
            }
            Instance::opened(&v.opt);
            if v.opt.minimized && v.opt.open_token.is_none() {
                if !v.opt.isolated()
                    && v.prefs.close_to_tray
                    && !v.opt.hosted(v.session.tray)
                    && window::park(app.window())
                {
                    return;
                }
                app.window().set_minimized(true)
            }
        } else if started.elapsed() >= Duration::from_secs(8) {
            // Winit may be between resume and HWND creation. Never acknowledge
            // a request that did not actually show a window.
            if let Some(timer) = active.upgrade() {
                timer.stop();
            }
        }
    };
    timer.start(TimerMode::Repeated, Duration::from_millis(15), ready);
    timer
}
