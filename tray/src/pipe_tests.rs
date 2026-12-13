//! Private, local-only mock server. Never open the installed service.
use super::*;
use crate::ipc::{Client, Notice};
use crate::protocol::{Control, Mode};
use std::sync::Arc;
use std::thread;

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoCreateGuid(id: *mut [u32; 4]) -> i32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateNamedPipeW(
        path: *const u16,
        open: u32,
        mode: u32,
        max: u32,
        out: u32,
        input: u32,
        timeout: u32,
        sa: Handle,
    ) -> Handle;
    fn ConnectNamedPipe(h: Handle, op: *mut Overlapped) -> i32;
}
fn name() -> String {
    let mut g = [0u32; 4];
    assert_eq!(unsafe { CoCreateGuid(&mut g) }, 0);
    format!(
        "MechrevoTray.Test.{:08x}{:08x}{:08x}{:08x}",
        g[0], g[1], g[2], g[3]
    )
}
fn server(name: &str, first: bool) -> Pipe {
    assert!(name.starts_with("MechrevoTray.Test."));
    let path = wide(format!(r"\\.\pipe\{name}"));
    let flags = 0x40000003 | if first { 0x80000 } else { 0 };
    let h = unsafe { CreateNamedPipeW(path.as_ptr(), flags, 8, 12, 8192, 8192, 1000, null_mut()) };
    Pipe::from_handle(unsafe { win::owned(h).unwrap() }).unwrap()
}
fn accept(p: &mut Pipe, stop: &Event, ms: u64) -> io::Result<()> {
    let result = unsafe {
        p.transfer(
            stop,
            Instant::now() + Duration::from_millis(ms),
            &mut None,
            |h, op| ConnectNamedPipe(h, op),
        )
    };
    match result {
        Err(e) if e.raw_os_error() == Some(535) => Ok(()),
        other => other.map(|_| ()),
    }
}
fn expect(p: &mut Pipe, stop: &Event, id: &str, method: &str) -> Json {
    let j = p.line(stop, 3000, None).unwrap();
    assert_eq!(j.get("method").text(), Some(method));
    assert_eq!(j.get("v").integer(), Some(1));
    assert_eq!(j.get("requestId").text(), Some(id));
    j
}
fn receive(p: &mut Pipe, stop: &Event, method: &str) {
    accept(p, stop, 3000).unwrap();
    expect(p, stop, "1", method);
}
fn reply(p: &mut Pipe, stop: &Event, id: &str, body: &str) {
    p.send(
        stop,
        format!("{{\"v\":1,\"requestId\":\"{id}\",\"result\":{body}}}\n").as_bytes(),
    )
    .unwrap()
}
fn pair(p: &mut Pipe, stop: &Event, caps: &str, snap: &str) {
    receive(p, stop, "getSnapshot");
    reply(p, stop, "1", snap);
    expect(p, stop, "2", "getCapabilities");
    reply(p, stop, "2", caps);
}
fn write(p: &mut Pipe, stop: &Event, row: &str, method: &str) -> Json {
    receive(p, stop, "getSnapshot");
    reply(p, stop, "1", row);
    expect(p, stop, "2", method)
}
fn submit(c: &Client, control: Control) -> bool {
    c.view().0.intent(control).is_some_and(|i| c.submit(i))
}
fn wait_until(mut check: impl FnMut() -> bool) {
    let start = Instant::now();
    while !check() {
        assert!(start.elapsed() < Duration::from_secs(3), "worker timed out");
        thread::sleep(Duration::from_millis(2));
    }
}
const SNAP: &str = r#"{"instanceId":"00000000-0000-4000-8000-000000000001","revision":42,"deviceGeneration":1,"timestamp":"2026-01-01T00:00:00Z","packageW":0,"mode":"balanced","policy":"manual","smartOnBattery":false,"dailySmooth":false}"#;
const CAPS: &str =
    r#"{"mode":{"writable":true},"policy":{"writable":true},"dailySmooth":{"writable":true}}"#;
struct Fixture {
    client: Arc<Client>,
    worker: Option<thread::JoinHandle<()>>,
    name: String,
    stream: Pipe,
    next: Pipe,
}
const UNAVAILABLE:&[u8]=b"{\"v\":1,\"requestId\":\"1\",\"error\":{\"code\":\"CapabilityUnavailable\",\"message\":\"no source\"}}\n";
const HEARTBEAT:&[u8]=b"{\"v\":1,\"event\":\"hotkeyHeartbeat\",\"instanceId\":\"00000000-0000-4000-8000-000000000001\",\"revision\":1,\"data\":{\"available\":false}}\n";

impl Fixture {
    fn start(read_only: bool) -> Self {
        Self::with_subscription(read_only, true)
    }
    fn with_subscription(read_only: bool, available: bool) -> Self {
        let name = name();
        let mut caps = server(&name, true);
        let client = Arc::new(
            Client::new(name.clone(), read_only, Event::new(true, None).unwrap()).unwrap(),
        );
        let worker = thread::spawn({
            let c = client.clone();
            move || c.run(|| {})
        });
        let stop = &client.stop;
        receive(&mut caps, stop, "getSnapshot");
        reply(&mut caps, stop, "1", SNAP);
        expect(&mut caps, stop, "2", "getCapabilities");
        let mut stream = server(&name, false);
        reply(&mut caps, stop, "2", CAPS);
        receive(&mut stream, stop, "subscribeHotkey");
        // Online must be published even before the subscription ack.
        assert!(client.view().0.online());
        let next = server(&name, false);
        if available {
            reply(&mut stream, stop, "1", r#"{"subscribed":true}"#);
            wait_until(|| client.view().0.hotkey_available);
        } else {
            stream.send(stop, UNAVAILABLE).unwrap();
        }
        Self {
            client,
            worker: Some(worker),
            name,
            stream,
            next,
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.client.stop.set();
        self.worker.take().unwrap().join().unwrap();
    }
}
#[test]
fn private_single_instance_and_named_shutdown() {
    let cfg = crate::Config::parse([format!("--pipe={}", name())]).unwrap();
    let (mutex, exit) = (cfg.name("Mutex"), cfg.name("Exit"));
    let first = crate::acquire(&mutex).unwrap().unwrap();
    assert!(crate::acquire(&mutex).unwrap().is_none());
    let other =
        crate::Config::parse([format!("--pipe={}", cfg.pipe.to_ascii_uppercase())]).unwrap();
    assert_eq!(
        crate::start(other).unwrap(),
        std::process::ExitCode::from(4)
    );
    let open = Event::new(false, Some(&cfg.name("Open"))).unwrap();
    let ready = Event::new(true, Some(&cfg.name("HostReady"))).unwrap();
    ready.set();
    for (args, elevated, expected) in [
        (vec!["--open"], false, 0),
        (vec!["--open", "--no-writes"], false, 4),
        (vec!["--open", "--allow-elevated"], true, 4),
        (vec![], false, 4),
    ] {
        let mut argv = vec![format!("--pipe={}", cfg.pipe.to_ascii_uppercase())];
        argv.extend(args.into_iter().map(String::from));
        let mut request = crate::Config::parse(argv).unwrap();
        assert!(request.authorize(elevated));
        assert_eq!(
            crate::start(request).unwrap(),
            std::process::ExitCode::from(expected)
        );
        assert_eq!(open.wait(0), expected == 0);
        assert!(!open.wait(0));
    }
    let stop = Event::new(true, Some(&exit)).unwrap();
    assert!(!stop.wait(0));
    Event::new(true, Some(&exit)).unwrap().set();
    assert!(stop.wait(100));
    drop(first);
    assert!(crate::acquire(&mutex).unwrap().is_some());
}
#[test]
fn busy_at_click_never_queues_behind_an_in_flight_refresh() {
    let mut f = Fixture::start(false);
    let c = &f.client;
    assert!(c.refresh());
    receive(&mut f.next, &c.stop, "getSnapshot");
    let guard = crate::ipc::ControlWrite::acquire(&f.name).unwrap().unwrap();
    thread::scope(|scope| {
        assert!(
            !scope
                .spawn(|| submit(c, Control::Daily(true)))
                .join()
                .unwrap()
        );
    });
    assert!(matches!(c.notices().front(), Some(Notice::Busy)));
    drop(guard);
    let mut next = server(&f.name, false);
    reply(&mut f.next, &c.stop, "1", SNAP);
    expect(&mut f.next, &c.stop, "2", "getCapabilities");
    reply(&mut f.next, &c.stop, "2", CAPS);
    assert!(accept(&mut next, &c.stop, 150).is_err());
    assert!(!c.view().1);
}

#[test]
fn control_write_contention_retires_intent_without_a_single_rpc() {
    let mut f = Fixture::start(false);
    let c = &f.client;
    let guard = crate::ipc::ControlWrite::acquire(&f.name.to_ascii_uppercase())
        .unwrap()
        .unwrap();
    assert!(submit(c, Control::Daily(true)));
    wait_until(|| !c.view().1);
    assert!(matches!(c.notices().front(), Some(Notice::Busy)));
    drop(guard);
    assert!(accept(&mut f.next, &c.stop, 100).is_err());
    assert!(c.view().0.online());
}
fn mode_event(rev: u64) -> String {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemTime(time: *mut [u16; 8]);
    }
    let mut t = [0; 8];
    thread::sleep(Duration::from_millis(20));
    unsafe { GetSystemTime(&mut t) };
    let [y, m, _, d, h, min, s, ms] = t;
    let id = "00000000-0000-4000-8000-000000000001";
    format!(
        r#"{{"v":1,"event":"hotkey","instanceId":"{id}","revision":{rev},"data":{{"id":"{id}:{rev}","timestamp":"{y:04}-{m:02}-{d:02}T{h:02}:{min:02}:{s:02}.{ms:03}Z","action":"performanceMode","state":"performance","code":66}}}}"#
    ) + "\n"
}
#[test]
fn private_stream_refresh_and_single_verified_write() {
    let mut f = Fixture::start(false);
    let c = &f.client;
    let stop = &c.stop;
    assert_eq!(c.view().0.watts, Some(0.0));
    let key = mode_event(1);
    f.stream.send(stop, &key.as_bytes()[..17]).unwrap();
    f.stream.send(stop, &key.as_bytes()[17..]).unwrap();
    wait_until(|| c.view().0.display_mode() == Some(Mode::Performance));
    assert_eq!(c.view().0.mode, Some(Mode::Balanced));
    assert!(c.refresh());
    receive(&mut f.next, stop, "getSnapshot");
    assert!(!c.refresh());
    let mut cmd = server(&f.name, false);
    let target = Control::Mode(Mode::Balanced);
    assert!(submit(c, target));
    assert!(!submit(c, Control::Smart(true)));
    reply(&mut f.next, stop, "1", SNAP);
    expect(&mut f.next, stop, "2", "getCapabilities");
    reply(&mut f.next, stop, "2", CAPS);
    let j = write(&mut cmd, stop, SNAP, "setPerformanceMode");
    assert!(
        crate::ipc::ControlWrite::acquire(&f.name)
            .unwrap()
            .is_none()
    );
    assert_eq!(j.get("mode").text(), Some("balanced"));
    // Queue another mode event on the streaming pipe while write RPC is blocked.
    f.stream.send(stop, mode_event(2).as_bytes()).unwrap();
    thread::sleep(Duration::from_millis(20));
    reply(&mut cmd, stop, "2", r#"{"mode":"balanced"}"#);
    wait_until(|| !c.view().1);
    // A following frame proves the worker processed the queued key.
    let marker = mode_event(3)
        .replace("performanceMode", "touchpad")
        .replace("performance", "on")
        .replace("\"code\":66", "\"code\":49");
    f.stream.send(stop, marker.as_bytes()).unwrap();
    let mut notices = std::collections::VecDeque::new();
    wait_until(|| {
        notices.extend(c.notices());
        notices
            .iter()
            .any(|n| matches!(n,Notice::Key(k) if k.action=="touchpad"))
    });
    assert_eq!(c.view().0.display_mode(), Some(Mode::Balanced));
    assert_eq!(notices.len(), 2);
    assert!(
        notices
            .iter()
            .any(|n| matches!(n,Notice::Write(t,true) if *t==target))
    );
}

#[test]
fn policy_and_daily_round_trip_keep_explicit_false() {
    let mut f = Fixture::start(false);
    let c = &f.client;
    let stop = &c.stop;
    assert!(submit(c, Control::Smart(true)));
    let j = write(&mut f.next, stop, SNAP, "setPerformancePolicy");
    assert_eq!(j.get("policy").text(), Some("smart"));
    assert_eq!(j.get("smartOnBattery").boolean(), Some(false));
    let mut daily = server(&f.name, false);
    reply(
        &mut f.next,
        stop,
        "2",
        r#"{"policy":"smart","smartOnBattery":false,"mode":"balanced"}"#,
    );
    wait_until(|| !c.view().1);
    assert_eq!(c.view().0.smart, Some(true));
    assert!(submit(c, Control::Daily(true)));
    let j = write(
        &mut daily,
        stop,
        &SNAP.replace("manual", "smart").replace(":42", ":43"),
        "setDailySmooth",
    );
    assert_eq!(j.get("enabled").boolean(), Some(true));
    let mut undo = server(&f.name, false);
    reply(&mut daily, stop, "2", r#"{"dailySmooth":true}"#);
    wait_until(|| !c.view().1);
    assert_eq!(
        (c.view().0.daily, c.view().0.smart),
        (Some(true), Some(false))
    );
    assert!(submit(c, Control::Daily(false)));
    let j = write(
        &mut undo,
        stop,
        &SNAP.replace("false}", "true}").replace(":42", ":44"),
        "setDailySmooth",
    );
    assert_eq!(j.get("enabled").boolean(), Some(false));
    reply(&mut undo, stop, "2", r#"{"dailySmooth":false}"#);
    wait_until(|| !c.view().1);
    assert_eq!(c.view().0.daily, Some(false));
}

#[test]
fn lost_write_reply_reconnects_without_replay() {
    let mut f = Fixture::start(false);
    let c = &f.client;
    let stop = &c.stop;
    assert!(submit(c, Control::Mode(Mode::Performance)));
    write(&mut f.next, stop, SNAP, "setPerformanceMode");
    let mut next = server(&f.name, false);
    accept(&mut next, stop, 8000).unwrap();
    expect(&mut next, stop, "1", "getSnapshot");
    assert!(!c.view().1);
    assert!(c.view().0.stale());
    assert_eq!(c.view().0.watts, Some(0.0));
    assert!(matches!(
        c.notices().front(),
        Some(Notice::Write(Control::Mode(Mode::Performance), false))
    ));
}

#[test]
fn refresh_revalidates_a_queued_toggle_before_sending() {
    let mut f = Fixture::start(false);
    let c = &f.client;
    let stop = &c.stop;
    let old = c.view().0.intent(Control::Smart(true)).unwrap();
    assert!(c.refresh());
    receive(&mut f.next, stop, "getSnapshot");
    assert!(c.submit(old.clone()));
    let mut idle = server(&f.name, false);
    reply(
        &mut f.next,
        stop,
        "1",
        &SNAP.replace("manual", "smart").replace(":42", ":43"),
    );
    expect(&mut f.next, stop, "2", "getCapabilities");
    reply(&mut f.next, stop, "2", CAPS);
    wait_until(|| !c.view().1);
    assert_eq!(c.view().0.smart, Some(true));
    assert!(!c.submit(old));
    assert!(matches!(
        c.notices().front(),
        Some(Notice::Write(Control::Smart(true), false))
    ));
    assert_eq!(
        accept(&mut idle, stop, 100).unwrap_err().kind(),
        ErrorKind::TimedOut
    );
}

#[test]
fn rejected_write_is_not_replayed_on_reconnect() {
    let mut f = Fixture::start(false);
    let c = &f.client;
    let stop = &c.stop;
    assert!(submit(c, Control::Mode(Mode::Performance)));
    let j = write(&mut f.next, stop, SNAP, "setPerformanceMode");
    assert_eq!(j.get("mode").text(), Some("performance"));
    let mut caps = server(&f.name, false);
    f.next.send(stop,b"{\"v\":1,\"requestId\":\"2\",\"error\":{\"code\":\"AccessDenied\",\"message\":\"denied\"}}\n").unwrap();
    wait_until(|| c.view().0.stale());
    assert!(matches!(c.notices().front(), Some(Notice::Write(_, false))));
    assert!(!submit(c, Control::Mode(Mode::Performance)));
    receive(&mut caps, stop, "getSnapshot");
    let mut stream = server(&f.name, false);
    reply(&mut caps, stop, "1", SNAP);
    expect(&mut caps, stop, "2", "getCapabilities");
    reply(&mut caps, stop, "2", CAPS);
    receive(&mut stream, stop, "subscribeHotkey");
    let mut idle = server(&f.name, false);
    reply(&mut stream, stop, "1", r#"{"subscribed":true}"#);
    wait_until(|| c.view().0.hotkey_available);
    assert_eq!(c.view().0.mode, Some(Mode::Balanced));
    assert_eq!(
        accept(&mut idle, stop, 100).unwrap_err().kind(),
        ErrorKind::TimedOut
    );
}
#[test]
fn preflight_rejects_drift_in_each_original_value_and_stale_rows() {
    for row in [
        SNAP.replace("manual", "smart").replace(":42", ":43"),
        SNAP.replace("false,", "true,").replace(":42", ":43"),
        SNAP.replace("false}", "true}").replace(":42", ":43"),
        SNAP.replace("balanced", "performance")
            .replace(":42", ":43"),
        SNAP.replace(":42", ":41"),
        SNAP.replace(":42", ":43")
            .replace("Generation\":1", "Generation\":2"),
        SNAP.replace("000001", "000002"),
        SNAP.replace("false,", "true,"),
    ] {
        let mut f = Fixture::start(false);
        let c = &f.client;
        let stop = &c.stop;
        let old = c.view().0.intent(Control::Smart(true)).unwrap();
        assert!(c.submit(old.clone()));
        receive(&mut f.next, stop, "getSnapshot");
        let mut resync = server(&f.name, false);
        reply(&mut f.next, stop, "1", &row);
        wait_until(|| !c.view().1);
        assert!(matches!(c.notices().front(), Some(Notice::Write(_, false))));
        assert!(!c.submit(old));
        assert!(f.next.line(stop, 200, None).is_err(), "write after {row}");
        if accept(&mut resync, stop, 50).is_ok() {
            expect(&mut resync, stop, "1", "getSnapshot");
        }
    }
}
#[test]
fn menu_reloads_caps_and_rechecks_after_generation_change() {
    let mut f = Fixture::start(false);
    let c = &f.client;
    let stop = &c.stop;
    let target = Control::Smart(true);
    assert!(c.refresh());
    pair(&mut f.next, stop, "{}", SNAP);
    wait_until(|| !c.view().0.permits(target));
    let mut next = server(&f.name, false);
    assert!(c.refresh());
    receive(&mut next, stop, "getSnapshot");
    reply(
        &mut next,
        stop,
        "1",
        &SNAP
            .replace("Generation\":1", "Generation\":2")
            .replace(":42", ":43"),
    );
    expect(&mut next, stop, "2", "getCapabilities");
    assert!(c.view().0.online());
    assert!(!submit(c, target));
    let mut recovery = server(&f.name, false);
    reply(&mut next, stop, "2", CAPS);
    wait_until(|| c.view().0.permits(target));
    receive(&mut recovery, stop, "subscribeHotkey");
}
#[test]
fn unavailable_subscription_retries_only_hotkeys_while_online() {
    let mut f = Fixture::with_subscription(false, false);
    let c = &f.client;
    let stop = &c.stop;
    receive(&mut f.next, stop, "subscribeHotkey");
    let d = c.view().0;
    assert!(d.online() && !d.hotkey_available);
    assert_eq!(d.watts, Some(0.0));
    assert!(d.permits(Control::Smart(true)));
    let mut cmd = server(&f.name, false);
    f.next.send(stop, UNAVAILABLE).unwrap();
    assert!(submit(c, Control::Daily(true)));
    write(&mut cmd, stop, SNAP, "setDailySmooth");
    reply(&mut cmd, stop, "2", r#"{"dailySmooth":true}"#);
    wait_until(|| !c.view().1);
    assert_eq!(c.view().0.daily, Some(true));
    assert!(c.view().0.online());
}
#[test]
fn unavailable_heartbeat_preserves_service_and_serves_refresh_during_backoff() {
    let mut f = Fixture::start(false);
    let c = &f.client;
    let stop = &c.stop;
    f.stream.send(stop, HEARTBEAT).unwrap();
    wait_until(|| !c.view().0.hotkey_available);
    assert!(c.view().0.online());
    assert!(c.refresh());
    pair(
        &mut f.next,
        stop,
        CAPS,
        &SNAP.replace(":42", ":43").replace("manual", "smart"),
    );
    wait_until(|| c.view().0.smart == Some(true));
    assert!(c.view().0.online() && !c.view().0.hotkey_available);
}
#[test]
fn disconnect_discards_undisplayed_keys_and_keeps_confirmed_snapshot() {
    let mut f = Fixture::start(false);
    let c = &f.client;
    f.stream.send(&c.stop, mode_event(1).as_bytes()).unwrap();
    wait_until(|| c.view().0.display_mode() == Some(Mode::Performance));
    f.stream = server(&f.name, false);
    wait_until(|| c.view().0.stale());
    assert_eq!(c.view().0.display_mode(), Some(Mode::Balanced));
    assert!(!c.view().0.permits(Control::Daily(true)));
    assert!(c.notices().is_empty());
}

#[test]
fn no_writes_does_not_open_a_control_pipe() {
    let mut f = Fixture::start(true);
    let mut writable = f.client.view().0;
    writable.caps = crate::protocol::Caps::parse(&Json::parse(CAPS.as_bytes()).unwrap());
    for command in [
        Control::Mode(Mode::Performance),
        Control::Smart(true),
        Control::Daily(true),
    ] {
        assert!(!submit(&f.client, command));
        assert!(!f.client.submit(writable.intent(command).unwrap()));
    }
    assert_eq!(
        accept(&mut f.next, &f.client.stop, 100).unwrap_err().kind(),
        ErrorKind::TimedOut
    );
}
#[test]
fn stale_preflight_resyncs_immediately_without_replaying_the_intent() {
    let mut f = Fixture::start(false);
    let c = &f.client;
    let stop = &c.stop;
    assert!(submit(c, Control::Daily(true)));
    receive(&mut f.next, stop, "getSnapshot");
    let mut sync = server(&f.name, false);
    reply(&mut f.next, stop, "1", &SNAP.replace(":42", ":41"));
    receive(&mut sync, stop, "getSnapshot");
    assert!(c.view().0.stale() && !c.view().1);
    assert!(!submit(c, Control::Daily(true)));
    let mut keys = server(&f.name, false);
    reply(&mut sync, stop, "1", &SNAP.replace(":42", ":43"));
    expect(&mut sync, stop, "2", "getCapabilities");
    reply(&mut sync, stop, "2", CAPS);
    receive(&mut keys, stop, "subscribeHotkey");
    let mut idle = server(&f.name, false);
    reply(&mut keys, stop, "1", r#"{"subscribed":true}"#);
    wait_until(|| c.view().0.hotkey_available);
    assert_eq!(c.view().0.daily, Some(false));
    assert!(matches!(
        c.notices().front(),
        Some(Notice::Write(Control::Daily(true), false))
    ));
    assert_eq!(
        accept(&mut idle, stop, 100).unwrap_err().kind(),
        ErrorKind::TimedOut
    );
}
#[test]
fn recovery_after_hotkey_outage_refreshes_before_showing_available() {
    let mut f = Fixture::with_subscription(false, false);
    let c = &f.client;
    let stop = &c.stop;
    receive(&mut f.next, stop, "subscribeHotkey");
    let mut sync = server(&f.name, false);
    reply(&mut f.next, stop, "1", r#"{"subscribed":true}"#);
    receive(&mut sync, stop, "getSnapshot");
    assert!(c.view().0.online() && !c.view().0.hotkey_available);
    reply(
        &mut sync,
        stop,
        "1",
        &SNAP.replace(":42", ":43").replace("manual", "smart"),
    );
    expect(&mut sync, stop, "2", "getCapabilities");
    reply(&mut sync, stop, "2", "{}");
    wait_until(|| c.view().0.hotkey_available);
    assert_eq!(c.view().0.smart, Some(true));
    assert!(!c.view().0.permits(Control::Smart(false)));
}
#[test]
fn timeout_cancels_pending_io_and_shutdown_interrupts_it() {
    let name = name();
    let mut server = server(&name, true);
    let stop = Event::new(true, None).unwrap();
    let mut p = Pipe::connect(&name).unwrap();
    accept(&mut server, &stop, 1000).unwrap();
    assert_eq!(
        p.line(&stop, 50, None).unwrap_err().kind(),
        ErrorKind::TimedOut
    );
    server.send(&stop, b"{}\n").unwrap();
    assert!(p.line(&stop, 2000, None).is_ok());
    stop.set();
    assert_eq!(
        p.line(&stop, 3000, None).unwrap_err().kind(),
        ErrorKind::Interrupted
    );
}
