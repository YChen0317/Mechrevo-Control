use super::*;
use crate::win;
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::fs::OpenOptionsExt;

struct Fixture {
    hub: Arc<Hub>,
    name: String,
    threads: Vec<thread::JoinHandle<()>>,
}
impl Fixture {
    fn start(allow: bool) -> Self {
        Self::with_interval(allow, Duration::from_millis(40))
    }
    fn with_interval(allow: bool, interval: Duration) -> Self {
        let instance = win::instance().unwrap();
        let name = format!("Mechrevo.Control.Native.Test.{instance}");
        let hub = Arc::new(Hub::new(instance).unwrap());
        let cfg = Config {
            pipe: name.clone(),
            allow_non_interactive: allow,
        };
        let pipe = Pipe::create(&name, true).unwrap();
        let mut threads = vec![];
        let sampler = hub.clone();
        threads.push(thread::spawn(move || {
            sampler.sample_loop(interval, |id, rev| {
                Some(Json::object([
                    ("instanceId", id.into()),
                    ("revision", rev.into()),
                    ("serviceVersion", protocol::VERSION.into()),
                    ("timestamp", Json::Str(win::timestamp())),
                    ("ac", false.into()),
                    ("fan1Raw", 0u32.into()),
                ]))
            })
        }));
        let watchdog = hub.clone();
        threads.push(thread::spawn(move || {
            if !watchdog.stop.wait(8000) {
                watchdog.shutdown();
            }
        }));
        let listener = hub.clone();
        threads.push(thread::spawn(move || {
            listen(&listener, &cfg, pipe, 50).unwrap()
        }));
        {
            let s = hub.state.lock().unwrap();
            let (s, _) = hub
                .changed
                .wait_timeout_while(s, Duration::from_secs(3), |s| s.snapshot.is_none())
                .unwrap();
            assert_eq!(s.revision, 1);
        }
        Self { hub, name, threads }
    }
    fn connect(&self) -> Client {
        self.connect_with_qos(0x10000)
    }
    fn connect_with_qos(&self, qos: u32) -> Client {
        let start = Instant::now();
        loop {
            let mut options = OpenOptions::new();
            // PipeAccessRights.ReadWrite | Synchronize; SECURITY_IDENTIFICATION
            let f = options
                .access_mode(0x12019b)
                .security_qos_flags(qos)
                .open(format!(r"\\.\pipe\{}", self.name));
            match f {
                Ok(f) => return Client(BufReader::new(f)),
                Err(e)
                    if matches!(e.raw_os_error(), Some(2 | 231))
                        && start.elapsed() < Duration::from_secs(3) =>
                {
                    thread::sleep(Duration::from_millis(5))
                }
                Err(e) => panic!("client open failed: {e}"),
            }
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.hub.shutdown();
        for t in self.threads.drain(..) {
            let result = t.join();
            if !thread::panicking() {
                result.unwrap()
            }
        }
    }
}
struct Client(BufReader<File>);
impl Client {
    fn send(&mut self, bytes: &[u8]) {
        self.0.get_mut().write_all(bytes).unwrap();
    }
    fn line(&mut self) -> Json {
        let mut line = String::new();
        self.0.read_line(&mut line).unwrap();
        assert!(
            line.ends_with('\n') && !line.contains('\r') && !line.starts_with('\u{feff}'),
            "{line:?}"
        );
        let j = Json::parse(line.as_bytes()).unwrap();
        assert_eq!(j.get("v"), &Json::from(1u32));
        j
    }
    fn request(&mut self, method: &str) -> Json {
        self.send(format!("{{\"v\":1,\"requestId\":\"雪\",\"method\":\"{method}\"}}\n").as_bytes());
        let j = self.line();
        assert_eq!(j.get("requestId").text(), Some("雪"), "{j}");
        j
    }
}

#[test]
fn disconnect_releases_status_without_a_new_snapshot() {
    let server = Fixture::with_interval(true, Duration::from_secs(60));
    let mut client = server.connect();
    client.request("subscribeStatus");
    let s = server.hub.state.lock().unwrap();
    let (s, _) = server
        .hub
        .changed
        .wait_timeout_while(s, Duration::from_secs(2), |s| s.revision < 2)
        .unwrap();
    assert_eq!(s.active_status_subscribers, 1);
    assert_eq!(s.revision, 2);
    drop(s);
    while client.line().get("revision") != &Json::from(2u32) {}
    drop(client);
    let s = server.hub.state.lock().unwrap();
    let (s, _) = server
        .hub
        .changed
        .wait_timeout_while(s, Duration::from_secs(3), |s| {
            s.active_status_subscribers != 0
        })
        .unwrap();
    assert_eq!(s.revision, 2);
    assert_eq!((s.active_status_subscribers, s.subscriptions), (0, 0));
    drop(s);
    // Resubscribe during the same idle wait. Even with a 60 s interval the
    // new first subscriber must wake the sampler again.
    let mut client = server.connect();
    client.request("subscribeStatus");
    let s = server.hub.state.lock().unwrap();
    let (s, _) = server
        .hub
        .changed
        .wait_timeout_while(s, Duration::from_secs(2), |s| s.revision < 3)
        .unwrap();
    assert_eq!(s.revision, 3);
}

#[test]
fn busy_pipe_creation_recovers_and_first_instance_is_exclusive() {
    let id = win::instance().unwrap();
    let name = format!("Mechrevo.Control.Native.Test.{id}");
    let hub = Arc::new(Hub::new(id).unwrap());
    let mut pipes = vec![Pipe::create(&name, true).unwrap()];
    assert!(Pipe::create(&name, true).is_err());
    while pipes.len() < MAX_CONNECTIONS {
        pipes.push(Pipe::create(&name, false).unwrap());
    }
    assert!(matches!(Pipe::create(&name, false), Err(e) if transient(&e)));
    let retry_hub = hub.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    let worker = thread::spawn(move || {
        let _ = tx.send(create_pipe(&retry_hub, &name, false));
    });
    let early = rx.recv_timeout(Duration::from_millis(80));
    drop(pipes.pop());
    let recovered = rx.recv_timeout(Duration::from_secs(2));
    hub.shutdown();
    worker.join().unwrap();
    assert!(matches!(
        early,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
    ));
    recovered.unwrap().unwrap();
    assert!(!transient(&io::Error::from_raw_os_error(5)));
}

#[test]
fn listener_recovers_after_early_client_disconnect() {
    let id = win::instance().unwrap();
    let name = format!("Mechrevo.Control.Native.Test.{id}");
    let hub = Arc::new(Hub::new(id).unwrap());
    let cfg = Config {
        pipe: name.clone(),
        allow_non_interactive: true,
    };
    let first = Pipe::create(&name, true).unwrap();
    let mut server = Fixture {
        hub: hub.clone(),
        name,
        threads: vec![],
    };
    drop(server.connect());
    server.threads.push(thread::spawn(move || {
        listen(&hub, &cfg, first, 50).unwrap()
    }));
    let reply = server.connect().request("getSnapshot");
    assert_eq!(reply.get("error").get("code").text(), Some("Busy"));
}

#[test]
fn both_subscription_kinds_share_a_quota_and_leave_rpc_slots() {
    let server = Fixture::with_interval(true, Duration::from_secs(60));
    let mut streams = Vec::new();
    for i in 0..MAX_SUBSCRIPTIONS {
        let mut c = server.connect();
        let method = if i % 2 == 0 {
            "subscribeStatus"
        } else {
            "subscribeHotkey"
        };
        assert_eq!(
            c.request(method).get("result").get("subscribed"),
            &true.into()
        );
        streams.push(c);
    }
    for method in ["subscribeStatus", "subscribeHotkey"] {
        assert_eq!(
            server
                .connect()
                .request(method)
                .get("error")
                .get("code")
                .text(),
            Some("Busy")
        );
    }
    let mut rpcs = Vec::new();
    for _ in MAX_SUBSCRIPTIONS..MAX_CONNECTIONS {
        let mut c = server.connect();
        assert_eq!(
            c.request("getSnapshot").get("result").get("fan1Raw"),
            &0u32.into()
        );
        rpcs.push(c);
    }
    assert_eq!(
        OpenOptions::new()
            .access_mode(0x12019b)
            .open(format!(r"\\.\pipe\{}", server.name))
            .unwrap_err()
            .raw_os_error(),
        Some(231)
    );
    drop(rpcs.pop());
    assert_eq!(
        server
            .connect()
            .request("getSnapshot")
            .get("result")
            .get("revision"),
        &2u32.into()
    );
}

#[test]
fn slow_frame_uses_one_deadline_across_reads() {
    let instance = win::instance().unwrap();
    let name = format!("Mechrevo.Control.Native.Test.{instance}");
    let hub = Arc::new(Hub::new(instance).unwrap());
    let mut pipe = Pipe::create(&name, true).unwrap();
    let server = Fixture {
        hub: hub.clone(),
        name,
        threads: vec![],
    };
    let (tx, rx) = std::sync::mpsc::channel();
    let worker = thread::spawn(move || {
        pipe.connect(&hub.stop).unwrap();
        let result = serve(&hub, pipe, true, 50, Duration::from_millis(400));
        let _ = tx.send(result);
    });
    let mut client = server.connect();
    client.request("getSnapshot");
    let started = Instant::now();
    for _ in 0..12 {
        if client.0.get_mut().write_all(b" ").is_err() {
            break;
        }
        if let Ok(result) = rx.recv_timeout(Duration::from_millis(60)) {
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
            assert!(started.elapsed() >= Duration::from_millis(390));
            worker.join().unwrap();
            return;
        }
    }
    assert_eq!(
        rx.recv_timeout(Duration::from_millis(100))
            .unwrap()
            .unwrap_err()
            .kind(),
        io::ErrorKind::TimedOut
    );
    worker.join().unwrap();
}

#[test]
fn anonymous_partial_input_is_denied_without_lf() {
    let server = Fixture::start(false);
    let mut client = server.connect_with_qos(0);
    client.send(b"{");
    assert_eq!(
        client.line().get("error").get("code").text(),
        Some("AccessDenied")
    );
}

#[test]
fn concurrent_rpc_and_both_streams() {
    let server = Fixture::start(true);
    let mut rpc = server.connect();
    let caps = rpc.request("getCapabilities");
    assert_eq!(caps.get("result").get("ac").get("writable"), &false.into());
    assert_eq!(
        rpc.request("getSnapshot").get("result").get("fan1Raw"),
        &0u32.into()
    );
    let mut hotkey = server.connect();
    assert_eq!(
        hotkey
            .request("subscribeHotkey")
            .get("result")
            .get("subscribed"),
        &true.into()
    );
    for _ in 0..2 {
        let heartbeat = hotkey.line();
        assert_eq!(heartbeat.get("event").text(), Some("hotkeyHeartbeat"));
        assert_eq!(heartbeat.get("data").get("available"), &false.into());
        assert_eq!(heartbeat.get("revision"), &0u32.into());
    }
    assert_eq!(server.hub.state.lock().unwrap().revision, 1);
    let mut status = server.connect();
    assert_eq!(
        status
            .request("subscribeStatus")
            .get("result")
            .get("subscribed"),
        &true.into()
    );
    let mut previous = 0;
    for _ in 0..3 {
        let event = status.line();
        assert_eq!(event.get("event").text(), Some("status"));
        assert_eq!(
            event.get("instanceId").text(),
            Some(server.hub.instance.as_str())
        );
        assert_eq!(event.get("instanceId"), event.get("data").get("instanceId"));
        assert_eq!(event.get("revision"), event.get("data").get("revision"));
        let rev = event.get("revision").to_string().parse::<u64>().unwrap();
        assert!(rev > previous);
        previous = rev;
    }
    assert_eq!(
        rpc.request("getSnapshot")
            .get("result")
            .get("serviceVersion")
            .text(),
        Some(protocol::VERSION)
    );
    assert_eq!(
        server.hub.state.lock().unwrap().active_status_subscribers,
        1
    );
    drop(status);
    let state = server.hub.state.lock().unwrap();
    let (state, _) = server
        .hub
        .changed
        .wait_timeout_while(state, Duration::from_secs(2), |s| {
            s.active_status_subscribers != 0
        })
        .unwrap();
    assert_eq!(state.active_status_subscribers, 0);
    let rev = state.revision;
    drop(state);
    thread::sleep(Duration::from_millis(130));
    assert_eq!(server.hub.state.lock().unwrap().revision, rev);
    // Ctrl+C path with accept, an idle RPC read and a heartbeat wait pending.
    drop(server);
}
#[test]
fn malformed_and_oversized_pipe_frames() {
    let server = Fixture::start(true);
    let mut rpc = server.connect();
    rpc.send(b"\xff\n{\n{\"v\":2,\"requestId\":\"1\",\"method\":\"getSnapshot\"}\n");
    for code in ["InvalidRequest", "InvalidRequest", "VersionMismatch"] {
        assert_eq!(rpc.line().get("error").get("code").text(), Some(code));
    }
    for m in [
        "setPerformanceMode",
        "setPerformancePolicy",
        "setDailySmooth",
    ] {
        assert_eq!(
            rpc.request(m).get("error").get("code").text(),
            Some("InvalidRequest")
        );
    }
    rpc.send(&[b' '; 4096]);
    rpc.send(b" \n");
    assert_eq!(
        rpc.line().get("error").get("code").text(),
        Some("InvalidRequest")
    );
}
#[test]
fn identification_uses_interactive_sid() {
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn CheckTokenMembership(token: win::Ptr, sid: win::Ptr, out: *mut i32) -> i32;
    }
    let mut sid = [1u8, 1, 0, 0, 0, 0, 0, 5, 4, 0, 0, 0];
    let mut member = 0;
    assert_ne!(
        unsafe { CheckTokenMembership(std::ptr::null_mut(), sid.as_mut_ptr().cast(), &mut member) },
        0
    );
    let server = Fixture::start(false);
    let mut rpc = server.connect();
    rpc.send(b"{\"v\":1,\"requestId\":\"1\",\"method\":\"getSnapshot\"}\n");
    let reply = rpc.line();
    if member != 0 {
        assert_eq!(
            reply.get("result").get("serviceVersion").text(),
            Some(protocol::VERSION),
            "{reply}"
        );
    } else {
        assert_eq!(reply.get("error").get("code").text(), Some("AccessDenied"));
    }
}

#[test]
fn private_pipe_refuses_every_valid_mutation() {
    let svc = Fixture::start(true);
    let mut c = svc.connect();
    for (method, args) in [
        ("setPerformanceMode", r#""mode":"performance""#),
        (
            "setPerformancePolicy",
            r#""policy":"smart","smartOnBattery":true"#,
        ),
        ("setDailySmooth", r#""enabled":true"#),
    ] {
        c.send(
            format!("{{\"v\":1,\"requestId\":\"x\",\"method\":\"{method}\",{args}}}\n").as_bytes(),
        );
        assert_eq!(
            c.line().get("error").get("code").text(),
            Some("CapabilityUnavailable")
        );
    }
    assert!(svc.hub.state.lock().unwrap().pending.is_none());
    assert_eq!(
        c.request("getSnapshot").get("result").get("revision"),
        &1u32.into()
    );
}
#[test]
fn hotkeys_are_live_not_replayed_and_end_removes_shadow() {
    let svc = Fixture::start(true);
    let t = {
        let mut s = svc.hub.state.lock().unwrap();
        s.verified = true;
        let t = s.events.start();
        s.events.ready(t);
        t
    };
    svc.hub.received(t, 0x20);
    let mut client = svc.connect();
    client.request("subscribeHotkey");
    let beat = client.line();
    assert_eq!(beat.get("event").text(), Some("hotkeyHeartbeat"));
    assert_eq!(beat.get("revision"), &1u32.into());
    assert_eq!(beat.get("data").get("available").bool(), Some(true));
    svc.hub.received(t, 0x22);
    let key = (0..10)
        .map(|_| client.line())
        .find(|j| j.get("event").text() == Some("hotkey"))
        .unwrap();
    assert_eq!(key.get("revision"), &2u32.into());
    assert_eq!(key.get("data").get("state").text(), Some("high"));
    assert_eq!(key.get("data").get("code"), &0x22u32.into());
    let mut rpc = svc.connect();
    let read = |c: &mut Client| {
        c.request("getSnapshot")
            .get("result")
            .get("keyboardBacklight")
            .clone()
    };
    assert_eq!(read(&mut rpc), Json::from("high"));
    svc.hub.ended(t);
    svc.hub.received(t, 0x21);
    assert_eq!(read(&mut rpc), Json::Null);
    assert!(
        (0..10)
            .map(|_| client.line())
            .any(|j| j.get("data").get("available").bool() == Some(false))
    );
}
#[test]
fn scm_power_transitions_retire_epoch_snapshot_and_pending_work() {
    let h = Hub::service().unwrap();
    let epoch = Arc::new(Event::new().unwrap());
    let token = {
        let mut s = h.state.lock().unwrap();
        s.epoch = Some(epoch.clone());
        s.verified = true;
        let token = s.events.start();
        s.events.ready(token);
        s.publish(Json::object([("mode", "balanced".into())]));
        token
    };
    h.received(token, 0x21);
    h.received(token, 0x31);
    for (i, suspended) in [true, false, false].into_iter().enumerate() {
        h.invalidate(suspended);
        h.received(token, 0x22);
        let s = h.state.lock().unwrap();
        assert_eq!(s.events.generation, i as u64 + 1);
        assert!(epoch.signaled());
        assert!(s.snapshot.is_none() && !s.verified && !s.events.live);
        assert!(s.events.keyboard.is_none() && s.events.touch.is_none());
        assert!(s.wake_sampler);
    }
}
#[test]
fn stop_interrupts_pending_accept_and_incomplete_frame() {
    let svc = Fixture::start(true);
    let mut c = svc.connect();
    c.send(br#"{"v":1,"requestId":"partial"#);
    let now = Instant::now();
    drop(svc);
    assert!(now.elapsed() < Duration::from_secs(3));
}
#[test]
fn exact_4096_byte_frame_across_reads_and_following_request() {
    let svc = Fixture::start(true);
    let mut c = svc.connect();
    let mut message = br#"{"v":1,"requestId":"boundary","method":"getSnapshot"}"#.to_vec();
    message.resize(4096, b' ');
    c.send(&message);
    c.send(b"\n");
    assert_eq!(c.line().get("requestId").text(), Some("boundary"));
    assert!(c.request("getSnapshot").has("result"));
}
#[test]
fn malformed_sensitive_fields_never_reach_device_worker() {
    let svc = Fixture::start(true);
    let mut c = svc.connect();
    for bad in [
        r#"{"v":1,"requestId":"1","method":"setDailySmooth","enabled":true,"enabled":false}"#,
        r#"{"v":1,"requestId":"2","method":"setPerformanceMode","mode":"Performance"}"#,
        r#"{"v":1,"requestId":"3","method":"setPerformancePolicy","policy":"smart","smartOnBattery":1}"#,
    ] {
        c.send(format!("{bad}\n").as_bytes());
        assert_eq!(
            c.line().get("error").get("code").text(),
            Some("InvalidRequest")
        );
    }
    assert!(svc.hub.state.lock().unwrap().pending.is_none());
}
