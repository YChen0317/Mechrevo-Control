use crate::gdi::{self, Icon};
use crate::ipc::{Client, Notice};
use crate::menu::{self, Choice, Popup};
use crate::osd::{self, Card, Osd};
use crate::protocol::{Control, Device, Mode};
use crate::session::{self, Rates, WinLock};
use crate::win::{self, Event, Handle, Hwnd, Msg, PeekMessageW, Proc, layout, wide};
use crate::{Config, Settings, Signals, launch};
use std::cell::{Cell, RefCell};
use std::io;
use std::os::windows::io::AsRawHandle;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

const TRAY: u32 = 0x8001;
const UPDATE: u32 = 0x8002;
const POWER: u32 = 0x8003;
const RETRY: usize = 2;
const CLOSE: u32 = 0x10;
const MENU_TIMER: usize = 3;
const RELOAD_TIMER: usize = 4;
const OPEN_TIMER: usize = 5;
const RELOAD_DELAYS: [u32; 5] = [60, 120, 240, 480, 960];

#[repr(C)]
struct WindowClass {
    style: u32,
    proc: Proc,
    class_extra: i32,
    window_extra: i32,
    instance: Handle,
    icon: Handle,
    cursor: Handle,
    background: Handle,
    menu: *const u16,
    name: *const u16,
}
layout!(
    WindowClass,
    72,
    8,
    style = 0,
    proc = 8,
    instance = 24,
    icon = 32,
    menu = 56,
    name = 64
);
#[repr(C)]
struct NotifyIcon {
    size: u32,
    hwnd: Hwnd,
    id: u32,
    flags: u32,
    callback: u32,
    icon: Handle,
    tip: [u16; 128],
    state: u32,
    mask: u32,
    info: [u16; 256],
    timeout: u32,
    title: [u16; 64],
    info_flags: u32,
    guid: [u32; 4],
    balloon: Handle,
}
layout!(
    NotifyIcon,
    976,
    8,
    size = 0,
    hwnd = 8,
    id = 16,
    flags = 20,
    callback = 24,
    icon = 32,
    tip = 40,
    state = 296,
    info = 304,
    timeout = 816,
    title = 820,
    info_flags = 948,
    guid = 952,
    balloon = 968
);
#[link(name = "shell32")]
unsafe extern "system" {
    fn Shell_NotifyIconW(op: u32, data: *const NotifyIcon) -> i32;
}
#[link(name = "user32")]
unsafe extern "system" {
    fn SetProcessDPIAware() -> i32;
    fn RegisterClassW(class: *const WindowClass) -> u16;
    fn RegisterWindowMessageW(message: *const u16) -> u32;
    fn DefWindowProcW(hwnd: Hwnd, id: u32, w: usize, l: isize) -> isize;
    fn MsgWaitForMultipleObjectsEx(
        count: u32,
        handles: *const Handle,
        ms: u32,
        mask: u32,
        flags: u32,
    ) -> u32;
    fn TranslateMessage(msg: *const Msg) -> i32;
    fn DispatchMessageW(msg: *const Msg) -> isize;
    fn PostQuitMessage(code: i32);
    fn EndMenu() -> i32;
    fn GetDoubleClickTime() -> u32;
}

fn wide_field<const N: usize>(text: &str) -> [u16; N] {
    let mut buf = [0; N];
    let mut n = 0;
    for c in text.chars() {
        if n + c.len_utf16() >= N {
            break;
        }
        n += c.encode_utf16(&mut buf[n..]).len();
    }
    buf
}
fn describe(d: &Device) -> String {
    let policy = match (d.daily, d.smart) {
        (Some(true), _) => "日用流畅",
        (_, Some(true)) => "智能选档",
        (_, Some(false)) => "手动选档",
        _ => "策略未知",
    };
    let power = d
        .watts
        .map_or_else(|| "不可用".to_string(), |n| format!("{n:.1} W"));
    let keys = if d.online() && !d.hotkey_available {
        " · 热键不可用"
    } else {
        ""
    };
    format!(
        "机械革命控制台 · {}{keys}\n{policy} · 封装功耗 {power}",
        menu::mode_label(d)
    )
}
fn icon_data(hwnd: Hwnd) -> NotifyIcon {
    let mut n: NotifyIcon = unsafe { std::mem::zeroed() };
    n.size = size_of::<NotifyIcon>() as u32;
    n.hwnd = hwnd;
    n.id = 1;
    n
}

fn warning_data(hwnd: Hwnd, title: &str, text: &str) -> NotifyIcon {
    let mut n = icon_data(hwnd);
    n.flags = 0x10; // NIF_INFO
    n.info_flags = 2; // NIIF_WARNING
    n.title = wide_field(title);
    n.info = wide_field(text);
    n
}

struct App {
    hwnd: Hwnd,
    updates: Arc<Updates>,
    installed_tip: Option<[u16; 128]>,
    ui: Option<PathBuf>,
    last_open: Option<Instant>,
    launches: Vec<launch::Pending>,
    reload_attempt: usize,
    read_only: bool,
    settings: Settings,
    settings_path: Option<PathBuf>,
    signals: Arc<Signals>,
    rates: Option<Rates>,
    client: Arc<Client>,
    osd: Osd,
    lock: WinLock,
    menu: Option<Popup>,
}
impl App {
    fn update(&mut self) {
        let (d, busy) = self.client.view();
        if let Some(p) = &mut self.menu {
            p.update(&d, busy)
        }
        // The mode is part of the tip. An unrelated key or an unchanged idle
        // snapshot needs neither a new bitmap nor a shell notification.
        let tip = wide_field(&describe(&d));
        if self.installed_tip.as_ref() == Some(&tip) {
            return;
        }
        let color = match d.display_mode().filter(|_| d.online()) {
            Some(Mode::Balanced) => gdi::SKY,
            Some(Mode::Performance) => gdi::AMBER,
            None => gdi::GRAY,
        };
        let Some(icon) = Icon::create(color) else {
            self.installed_tip = None;
            unsafe {
                win::SetTimer(self.hwnd, RETRY, 2000, null_mut());
            }
            return;
        };
        let mut n = icon_data(self.hwnd);
        n.flags = 7; // NIF_MESSAGE | NIF_ICON | NIF_TIP
        n.callback = TRAY;
        n.icon = icon.handle();
        n.tip = tip;
        unsafe {
            // The shell copies HICON synchronously. The local icon is then dropped.
            let modify = self.installed_tip.is_some();
            if Shell_NotifyIconW(u32::from(modify), &n) != 0
                || (!modify && Shell_NotifyIconW(1, &n) != 0)
            {
                self.installed_tip = Some(tip);
                win::KillTimer(self.hwnd, RETRY);
            } else {
                self.installed_tip = None;
                win::SetTimer(self.hwnd, RETRY, 2000, null_mut());
            }
        }
    }
    fn show(&mut self, card: Card) {
        if self.settings.osd {
            self.osd
                .show(self.hwnd, card, self.settings.duration, self.settings.light)
        }
    }
    fn changed(&mut self) {
        self.updates.posted.store(false, Ordering::Release);
        self.update();
        if let Some(text) = self.rates.as_mut().and_then(Rates::result) {
            self.show(Card::message("屏幕刷新率", text));
        }
        for notice in self.client.notices() {
            let card = match notice {
                Notice::Busy => {
                    self.warning("控制操作", "另一端正在执行控制操作，请稍候");
                    continue;
                }
                Notice::Key(k) => Card::hotkey(&k.action, k.state.as_deref()),
                Notice::Write(_, false) => Card::message("控制请求", "未确认，请重新查看状态"),
                Notice::Write(Control::Mode(m), true) => {
                    Card::hotkey("performanceMode", Some(m.token()))
                }
                Notice::Write(Control::Smart(on), true) => {
                    Card::message("选档策略", if on { "智能选档" } else { "手动选档" })
                }
                Notice::Write(Control::Daily(on), true) => {
                    Card::message("日用流畅", if on { "已开启" } else { "已关闭" })
                }
            };
            self.show(card);
        }
    }
    fn mouse_open(&mut self) {
        let now = Instant::now();
        if self.last_open.is_some_and(|t| {
            now.duration_since(t) < Duration::from_millis(unsafe { GetDoubleClickTime() }.into())
        }) {
            return;
        }
        self.last_open = Some(now);
        self.open();
    }
    fn warning(&mut self, title: &'static str, text: &str) {
        let n = warning_data(self.hwnd, title, text);
        if unsafe { Shell_NotifyIconW(1, &n) } == 0 {
            self.osd.show(
                self.hwnd,
                Card::message(title, text),
                3500,
                self.settings.light,
            );
        }
    }

    fn open(&mut self) {
        if self.read_only {
            return;
        }
        if let Some(pending) = launch::open(self.ui.as_deref(), &self.client.name, self.read_only)
            && unsafe { win::SetTimer(self.hwnd, OPEN_TIMER, 100, null_mut()) } != 0
        {
            self.launches.push(pending);
        } else {
            self.warning(
                "打开主窗口失败",
                "无法启动或确认主程序，请检查 MechrevoControl.exe。",
            );
        }
    }

    fn check_launches(&mut self) {
        let mut failed = false;
        self.launches.retain(|pending| match pending.result() {
            Some(ok) => {
                failed |= !ok;
                false
            }
            None => true,
        });
        if self.launches.is_empty() {
            unsafe {
                win::KillTimer(self.hwnd, OPEN_TIMER);
            }
        }
        if failed {
            self.warning(
                "打开主窗口失败",
                "未收到主窗口显示确认，请检查程序版本或稍后重试。",
            );
        }
    }

    fn power(&mut self) {
        if self.reload_attempt == 0
            && self.settings.auto
            && let Some(rates) = &mut self.rates
            && let Some(ac) = session::ac()
        {
            rates.observe(ac);
        }
    }
    fn reload(&mut self) {
        unsafe {
            win::KillTimer(self.hwnd, RELOAD_TIMER);
        }
        match self.settings.reload(self.settings_path.as_deref()) {
            Err(_) => {
                if let Some(rates) = &mut self.rates {
                    rates.cancel_auto();
                }
                if let Some(&delay) = RELOAD_DELAYS.get(self.reload_attempt)
                    && unsafe { win::SetTimer(self.hwnd, RELOAD_TIMER, delay, null_mut()) } != 0
                {
                    self.reload_attempt += 1;
                    return;
                }
                self.reload_attempt = RELOAD_DELAYS.len();
                self.warning("设置重载失败", "暂缓自动刷新率切换，请检查设置文件。");
                return;
            }
            Ok(changed) => {
                self.reload_attempt = 0;
                if changed && let Some(rates) = &mut self.rates {
                    rates.set_auto(self.settings.auto, session::ac);
                }
            }
        }
        if !self.settings.osd {
            self.osd.hide();
        }
        self.sync_menu();
    }

    fn sync_menu(&mut self) {
        if let Some(menu) = &mut self.menu {
            menu.session(self.lock.active(), self.settings.osd);
        }
    }

    fn set_lock(&mut self, target: bool, requested: bool) {
        if self.read_only {
            return;
        }
        let ok = self.lock.set(target, self.read_only);
        let active = self.lock.active();
        let published = self.signals.publish_hook(active, requested).is_ok();
        self.sync_menu();
        if ok && published {
            self.show(Card::hotkey(
                "winKeyLock",
                Some(if active { "on" } else { "off" }),
            ))
        } else {
            self.show(Card::message("Win 键锁", "切换失败"))
        }
    }

    fn command(&mut self, cmd: Command) {
        match cmd {
            Command::Open => self.open(),
            Command::Reload => {
                self.reload_attempt = 0;
                self.reload();
            }
            Command::Lock(target) => self.set_lock(target, true),
        }
    }

    fn choose(&mut self, choice: Choice) {
        match choice {
            Choice::Open => self.open(),
            Choice::Exit => self.client.stop.set(),
            Choice::Osd => {
                if self
                    .settings
                    .toggle_osd(self.settings_path.as_deref(), self.read_only)
                    .is_err()
                {
                    self.show(Card::message("OSD 提示", "无法保存设置"));
                    return;
                }
                if !self.read_only {
                    self.signals.notify();
                }
                if self.settings.osd {
                    self.show(Card::message("OSD 提示", "已开启"))
                } else {
                    self.osd.hide()
                }
            }
            _ if self.read_only => {}
            Choice::Control(c) => {
                if !self.client.submit(c) {
                    self.updates.notify();
                }
            }
            Choice::Rate(hz) => {
                if let Some(rates) = &mut self.rates {
                    rates.manual(hz);
                }
            }
            Choice::Lock(target) => self.set_lock(target, false),
        }
    }
    fn prepare(&mut self) -> Option<Handle> {
        if self.menu.is_some() {
            return None;
        }
        self.client.refresh();
        let mut menu = Popup::new(self.read_only, self.lock.active(), self.settings.osd)?;
        let (d, busy) = self.client.view();
        menu.update(&d, busy);
        let h = menu.handle();
        self.menu = Some(menu);
        Some(h)
    }
}
impl Drop for App {
    fn drop(&mut self) {
        drop(std::mem::take(&mut self.lock));
        let _ = self.signals.active.publish(false);
        self.osd.hide();
        unsafe {
            win::KillTimer(self.hwnd, RELOAD_TIMER);
            win::KillTimer(self.hwnd, OPEN_TIMER);
            win::KillTimer(self.hwnd, RETRY);
            Shell_NotifyIconW(2, &icon_data(self.hwnd));
        }
    }
}

// Worker notifications share one outstanding message. The fallback event
// participates in the outer wait even when PostMessage's queue is full.
struct Updates {
    hwnd: Hwnd,
    posted: AtomicBool,
    fallback: Event,
}
impl Updates {
    fn notify(&self) {
        self.post(|| unsafe { win::PostMessageW(self.hwnd, UPDATE, 0, 0) != 0 });
    }
    fn post(&self, send: impl FnOnce() -> bool) {
        if !self.posted.swap(true, Ordering::AcqRel) && !send() {
            self.fallback.set();
        }
    }
}

const REDRAW: u32 = 1;
const REINSTALL: u32 = 2;
const POWER_CHANGED: u32 = 4;
const TICK: u32 = 8;
const RETRY_ICON: u32 = 16;
const OPEN_UI: u32 = 32;
const CHECK_OPEN: u32 = 64;
const RETRY_RELOAD: u32 = 128;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Command {
    Open,
    Reload,
    Lock(bool),
}

fn commands(signals: &Signals) -> [(&Event, Command); 4] {
    [
        (&signals.open, Command::Open),
        (&signals.reload, Command::Reload),
        (&signals.on, Command::Lock(true)),
        (&signals.off, Command::Lock(false)),
    ]
}

fn poll_menu(signals: &Signals, mut handle: impl FnMut(Command)) {
    for (event, cmd) in commands(signals) {
        if event.wait(0) {
            handle(cmd);
        }
    }
}

// Thread-local flags are independent of the RefCell borrow. Nested window
// procedures only add work, which the outermost caller drains after releasing it.
thread_local! {
    static APP:RefCell<Option<App>>=const{RefCell::new(None)};
    static TASKBAR:Cell<u32>=const{Cell::new(0)};
    static PENDING:Cell<u32>=const{Cell::new(0)};
}
fn with_app<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> {
    APP.with(|cell| cell.try_borrow_mut().ok()?.as_mut().map(f))
}
fn defer(flags: u32) {
    PENDING.set(PENDING.get() | flags);
    drain();
}
fn drain() {
    while PENDING.get() != 0 {
        if with_app(|a| {
            let flags = PENDING.replace(0);
            if flags & REINSTALL != 0 {
                a.installed_tip = None;
            }
            if flags & CHECK_OPEN != 0 {
                a.check_launches();
            }
            if flags & RETRY_RELOAD != 0 && a.reload_attempt > 0 {
                a.reload();
            }
            if flags & POWER_CHANGED != 0 {
                a.power();
            }
            if flags & REDRAW != 0 {
                a.changed();
            } else if flags & (REINSTALL | RETRY_ICON) != 0 {
                a.update();
            }
            if flags & TICK != 0 {
                a.osd.tick();
            }
            if flags & OPEN_UI != 0 {
                a.mouse_open();
            }
        })
        .is_none()
        {
            break;
        }
    }
}
extern "system" fn window_proc(hwnd: Hwnd, id: u32, w: usize, l: isize) -> isize {
    match id {
        CLOSE | 0x16 if id == CLOSE || w != 0 => unsafe {
            EndMenu();
            PostQuitMessage(0);
        },
        0x218 if w == 0x0a => {
            defer(POWER_CHANGED);
            return 1;
        }
        POWER => defer(POWER_CHANGED),
        TRAY if w == 1 && l == 0x205 => {
            if let Some(Some(menu)) = with_app(App::prepare) {
                drain();
                // The modal loop cannot wait on the stop handle directly.
                let selected = unsafe {
                    if win::SetTimer(hwnd, MENU_TIMER, 100, null_mut()) == 0 {
                        0
                    } else {
                        let choice = menu::track(hwnd, menu);
                        win::KillTimer(hwnd, MENU_TIMER);
                        choice
                    }
                };
                with_app(|a| {
                    if let Some(choice) = a.menu.take().and_then(|p| p.choice(selected))
                        && !a.client.stop.wait(0)
                    {
                        a.choose(choice);
                    }
                });
            }
            drain();
        }
        TRAY if w == 1 && matches!(l, 0x202 | 0x203) => defer(OPEN_UI),
        UPDATE => defer(REDRAW),
        0x113 if w == MENU_TIMER => {
            with_app(|a| {
                if a.client.stop.wait(0) {
                    unsafe {
                        EndMenu();
                    }
                    return;
                }
                poll_menu(&a.signals.clone(), |cmd| a.command(cmd));
                if a.updates.fallback.wait(0) {
                    defer(REDRAW);
                }
            });
            drain();
        }
        0x113 if w == OPEN_TIMER => defer(CHECK_OPEN),
        0x113 if w == RELOAD_TIMER => defer(RETRY_RELOAD),
        0x113 if w == osd::TIMER => defer(TICK),
        0x113 if w == RETRY => defer(RETRY_ICON),
        _ if id >= 0xc000 && TASKBAR.get() == id => defer(REINSTALL),
        _ => return unsafe { DefWindowProcW(hwnd, id, w, l) },
    }
    0
}

struct Window(Hwnd);
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            win::DestroyWindow(self.0);
        }
    }
}

fn window() -> io::Result<Window> {
    unsafe {
        SetProcessDPIAware();
        let name = wide("MechrevoControl.Tray.Window");
        let class = WindowClass {
            style: 0,
            proc: window_proc,
            class_extra: 0,
            window_extra: 0,
            instance: win::GetModuleHandleW(null()),
            icon: null_mut(),
            cursor: null_mut(),
            background: null_mut(),
            menu: null(),
            name: name.as_ptr(),
        };
        let taskbar = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        if taskbar == 0 || RegisterClassW(&class) == 0 {
            return Err(io::Error::last_os_error());
        }
        // Invisible zero-size top-level popup receives shell and power broadcasts.
        let hwnd = win::CreateWindowExW(
            0x80,
            name.as_ptr(),
            null(),
            0x80000000,
            0,
            0,
            0,
            0,
            0,
            null_mut(),
            class.instance,
            null_mut(),
        );
        if hwnd == 0 {
            return Err(io::Error::last_os_error());
        }
        TASKBAR.set(taskbar);
        Ok(Window(hwnd))
    }
}

fn pump(stop: &Event, fallback: &Event, signals: &Signals) -> io::Result<()> {
    let controls = commands(signals);
    let [open, reload, on, off] = controls.map(|(event, _)| event.raw());
    let events = [stop.raw(), open, reload, on, off, fallback.raw()];
    let mut msg = Msg::default();
    loop {
        // QS_ALLINPUT | MWMO_INPUTAVAILABLE, always checking stop first.
        match unsafe {
            MsgWaitForMultipleObjectsEx(events.len() as u32, events.as_ptr(), u32::MAX, 0x04ff, 4)
        } {
            0 => return Ok(()),
            i @ 1..=4 => {
                with_app(|a| a.command(controls[i as usize - 1].1));
                drain();
            }
            5 => defer(REDRAW),
            6 => unsafe {
                // Bound the batch so a continuously full queue cannot starve stop.
                for _ in 0..32 {
                    if PeekMessageW(&mut msg, 0, 0, 0, 1) == 0 {
                        break;
                    }
                    if msg.id == 0x12 {
                        return Ok(());
                    }
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            },
            _ => return Err(io::Error::last_os_error()),
        }
    }
}

fn join_display(worker: std::thread::JoinHandle<()>) {
    // A driver commit can synchronously broadcast WM_DISPLAYCHANGE to us.
    // Continue servicing sent messages while joining, after removing App.
    let handle = worker.as_raw_handle();
    let mut msg = Msg::default();
    unsafe {
        while MsgWaitForMultipleObjectsEx(1, &handle, u32::MAX, 0x0040, 4) == 1 {
            PeekMessageW(&mut msg, 0, 0, 0, 0x0040 << 16);
        }
    }
    let _ = worker.join();
}

pub fn run(
    cfg: Config,
    settings_path: Option<PathBuf>,
    stop: Event,
    signals: Signals,
) -> io::Result<()> {
    let (settings, retry_load) = Settings::load(settings_path.as_deref());
    let signals = Arc::new(signals);
    let client = Arc::new(Client::new(cfg.pipe, cfg.no_writes, stop)?);
    let window = window()?;
    let hwnd = window.0;
    let updates = Arc::new(Updates {
        hwnd,
        posted: AtomicBool::new(false),
        fallback: Event::new(false, None)?,
    });
    let rates = if cfg.no_writes {
        None
    } else {
        let ui = updates.clone();
        Some(Rates::new(move || ui.notify())?)
    };
    let bg = client.clone();
    let ui = updates.clone();
    let worker = std::thread::Builder::new()
        .name("hotkeys".into())
        .spawn(move || {
            bg.run(|| ui.notify());
            if unsafe { win::PostMessageW(hwnd, CLOSE, 0, 0) } == 0 {
                bg.stop.set();
            }
        })?;
    let mut app = App {
        hwnd,
        updates: updates.clone(),
        installed_tip: None,
        ui: cfg.ui,
        last_open: None,
        launches: Vec::new(),
        reload_attempt: 0,
        read_only: cfg.no_writes,
        settings,
        settings_path,
        signals: signals.clone(),
        rates,
        client: client.clone(),
        osd: Osd::default(),
        lock: WinLock::default(),
        menu: None,
    };
    if let Some(rates) = &mut app.rates {
        rates.set_auto(app.settings.auto, session::ac);
    }
    app.update();
    if retry_load {
        app.reload();
    }
    if cfg.demo {
        app.osd.show(
            hwnd,
            Card::hotkey("keyboardBacklight", Some("high")),
            app.settings.duration,
            app.settings.light,
        )
    }
    APP.set(Some(app));
    drain();
    let result = signals
        .ready(true)
        .and_then(|_| pump(&client.stop, &updates.fallback, &signals));
    let _ = signals.ready(false);
    client.stop.set();
    let mut app = APP.take();
    let display = app.as_mut().and_then(|a| a.rates.as_mut()?.shutdown());
    drop(app);
    if let Some(display) = display {
        join_display(display);
    }
    let _ = worker.join();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn mock_signals() -> Signals {
        let event = |manual| Event::new(manual, None).unwrap();
        Signals {
            open: event(false),
            reload: event(false),
            on: event(false),
            off: event(false),
            ack: event(false),
            host: None,
            active: event(true),
            frontend: String::new(),
        }
    }
    #[test]
    fn modal_timer_consumes_the_same_commands_as_the_main_loop() {
        let signals = mock_signals();
        let mut seen = Vec::new();
        signals.open.set();
        signals.reload.set();
        signals.on.set();
        poll_menu(&signals, |cmd| seen.push(cmd));
        signals.off.set();
        poll_menu(&signals, |cmd| seen.push(cmd));
        poll_menu(&signals, |_| panic!("command replayed"));
        assert_eq!(
            seen,
            [
                Command::Open,
                Command::Reload,
                Command::Lock(true),
                Command::Lock(false)
            ]
        );
    }
    #[test]
    fn coalesced_updates_fall_back_to_waitable_signal() {
        let updates = Updates {
            hwnd: 0,
            posted: AtomicBool::new(false),
            fallback: Event::new(false, None).unwrap(),
        };
        updates.post(|| false);
        updates.post(|| panic!("duplicate update"));
        assert!(updates.fallback.wait(0));
        updates.posted.store(false, Ordering::Release);
        updates.post(|| true);
        assert!(!updates.fallback.wait(0));
    }
    #[test]
    fn reentrant_notifications_remain_independently_pending() {
        APP.with(|cell| {
            let _guard = cell.borrow_mut();
            TASKBAR.set(0xc001);
            for id in [UPDATE, POWER, UPDATE, 0xc001] {
                window_proc(0, id, 0, 0);
            }
            assert_eq!(PENDING.replace(0), REDRAW | POWER_CHANGED | REINSTALL);
        });
    }
    #[test]
    fn display_worker_shutdown_does_not_require_a_window_message() {
        let mut rates = Rates::new(|| panic!("idle worker notified")).unwrap();
        join_display(rates.shutdown().unwrap());
    }
    #[test]
    fn signalled_shutdown_wins_even_with_a_pending_update() {
        let stop = Event::new(true, None).unwrap();
        let update = Event::new(false, None).unwrap();
        update.set();
        stop.set();
        let signals = mock_signals();
        signals.open.set();
        pump(&stop, &update, &signals).unwrap();
        assert!(signals.open.wait(0));
        assert!(update.wait(0));
    }
    #[test]
    fn launch_error_uses_a_shell_warning_independent_of_osd_preferences() {
        let n = warning_data(42, "打开主窗口失败", "未收到主窗口显示确认");
        assert_eq!((n.hwnd, n.id, n.flags, n.info_flags), (42, 1, 0x10, 2));
        assert_eq!(n.title, wide_field("打开主窗口失败"));
        assert_eq!(n.info, wide_field("未收到主窗口显示确认"));
    }

    #[test]
    fn tooltip_keeps_complete_utf16_characters() {
        for len in [125, 126, 127, 128] {
            let buf = wide_field::<128>(&format!("{}😀中", "a".repeat(len)));
            let n = buf.iter().position(|x| *x == 0).unwrap();
            assert!(n <= 127 && String::from_utf16(&buf[..n]).is_ok());
        }
    }
    #[test]
    fn tooltip_distinguishes_zero_from_unavailable() {
        let mut d = Device::default();
        assert!(describe(&d).contains("不可用"));
        d.watts = Some(0.0);
        assert!(describe(&d).contains("0.0 W"))
    }
}
