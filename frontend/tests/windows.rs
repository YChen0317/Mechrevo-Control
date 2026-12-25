#![cfg(windows)]
// All test objects use randomised local names. No calls to real radios, audio,
// displays, HKCU Run, or the production service are made by these tests.
use mechrevo_control::{
    device::{self, Rpc},
    entry::Options,
    native::{
        kernel::{self, Event, Instance, Lock},
        pipe::{self, Pipe},
    },
    protocol::*,
};
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{BufRead, BufReader, Write},
    os::windows::io::FromRawHandle,
    sync::{Arc, atomic::AtomicU64, mpsc},
    thread,
    time::Duration,
};
use windows::{
    Win32::{Foundation::*, Storage::FileSystem::*, System::Pipes::*},
    core::HSTRING,
};

fn options() -> Options {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let id = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    Options::parse([
        format!("--pipe=MechrevoWindow.Test.{}.{id}", std::process::id()),
        format!("--open-token={}-{id}", std::process::id()),
    ])
    .unwrap()
}
fn server(opt: &Options, run: impl FnOnce(File) + Send + 'static) -> thread::JoinHandle<()> {
    let name = HSTRING::from(format!(r"\\.\pipe\{}", opt.pipe));
    let (tx, rx) = mpsc::sync_channel(1);
    let worker = thread::spawn(move || {
        let h = unsafe {
            CreateNamedPipeW(
                &name,
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                65536,
                4096,
                0,
                None,
            )
        };
        assert!(!h.is_invalid());
        let file = unsafe { File::from_raw_handle(h.0) };
        tx.send(()).unwrap();
        if let Err(e) = unsafe { ConnectNamedPipe(h, None) } {
            assert_eq!(e.code(), ERROR_PIPE_CONNECTED.to_hresult());
        }
        run(file);
    });
    rx.recv_timeout(Duration::from_secs(3)).unwrap();
    worker
}
fn snapshot() -> Value {
    json!({"instanceId":"00000000-0000-4000-8000-000000000001","revision":1,"deviceGeneration":1,"timestamp":"2026-01-01T00:00:00Z","mode":"balanced","policy":"manual","smartOnBattery":false,"dailySmooth":false})
}
fn reply(stream: &mut BufReader<File>, method: &str, result: Value) {
    let mut data = String::new();
    stream.read_line(&mut data).unwrap();
    assert!(data.ends_with('\n') && !data.ends_with("\r\n") && data.len() <= 4096);
    let req = decode(data.as_bytes()).unwrap();
    assert_eq!(req["method"], method);
    let response = json!({"v":1,"requestId":req["requestId"],"result":result});
    writeln!(stream.get_mut(), "{response}").unwrap();
}
#[test]
fn same_pipe_preflight_and_postflight() {
    let opt = options();
    let stop = Event::new(true, None).unwrap();
    let worker = server(&opt, |socket| {
        let mut f = BufReader::new(socket);
        reply(
            &mut f,
            "getCapabilities",
            json!({"mode":{"readable":true,"writable":true,"values":["balanced","performance"]}}),
        );
        reply(&mut f, "getSnapshot", snapshot());
        reply(&mut f, "setPerformanceMode", json!({"mode":"performance"}));
        let mut after = snapshot();
        after["revision"] = json!(2);
        after["mode"] = json!("performance");
        reply(&mut f, "getSnapshot", after);
        let _ = f.read_line(&mut String::new());
    });
    let result = pipe::write(
        &opt,
        &stop,
        Control::Mode(Mode::Performance),
        &Snapshot::parse(snapshot()).unwrap(),
        &AtomicU64::new(1),
        1,
    );
    assert_eq!(result.unwrap().mode, Some(Mode::Performance));
    worker.join().unwrap();
}
#[test]
fn lost_reply_does_not_reconnect() {
    let opt = options();
    let stop = Event::new(true, None).unwrap();
    let worker = server(&opt, |socket| {
        let mut f = BufReader::new(socket);
        reply(
            &mut f,
            "getCapabilities",
            json!({"dailySmooth":{"readable":true,"writable":true,"values":[]}}),
        );
        reply(&mut f, "getSnapshot", snapshot());
        let mut line = String::new();
        f.read_line(&mut line).unwrap();
        assert_eq!(decode(line.as_bytes()).unwrap()["method"], "setDailySmooth");
    });
    assert!(
        pipe::write(
            &opt,
            &stop,
            Control::Daily(true),
            &Snapshot::parse(snapshot()).unwrap(),
            &AtomicU64::new(0),
            0
        )
        .is_err()
    );
    worker.join().unwrap();
}
#[test]
fn cancelled_read_drains_overlapped() {
    let opt = options();
    let stop = Arc::new(Event::new(true, None).unwrap());
    let cancel = stop.clone();
    let worker = server(&opt, move |mut f| {
        f.write_all(b"{").unwrap();
        thread::sleep(Duration::from_millis(80));
        cancel.set();
        let _ = BufReader::new(f).read_line(&mut String::new());
    });
    let mut pipe = Pipe::connect(&opt.pipe, &stop).unwrap();
    assert!(pipe.line(1500).is_err());
    drop(pipe);
    worker.join().unwrap();
}
#[test]
fn broken_stream_can_be_reopened() {
    let opt = options();
    let stop = Event::new(true, None).unwrap();
    for i in 0..2 {
        let worker = server(&opt, move |mut f| {
            if i == 0 {
                f.write_all(b"partial").unwrap();
                return;
            }
            let mut f = BufReader::new(f);
            reply(&mut f, "subscribeStatus", json!({"subscribed":true}));
            let s = snapshot();
            let event =
                json!({"v":1,"instanceId":s["instanceId"],"revision":1,"event":"status","data":s});
            writeln!(f.get_mut(), "{event}").unwrap();
            let _ = f.read_line(&mut String::new());
        });
        let mut pipe = Pipe::connect(&opt.pipe, &stop).unwrap();
        if i == 0 {
            assert!(pipe.line(1200).is_err())
        } else {
            assert_eq!(pipe.call(Call::Status).unwrap()["subscribed"], true);
            assert!(matches!(
                Frame::parse(pipe.line(1200).unwrap()),
                Ok(Frame::Status(_))
            ));
        }
        drop(pipe);
        worker.join().unwrap();
    }
}
#[test]
fn hotkey_heartbeat_and_hotkey_share_revision() {
    let opt = options();
    let stop = Event::new(true, None).unwrap();
    let worker = server(&opt, |f| {
        let mut f = BufReader::new(f);
        reply(&mut f, "subscribeHotkey", json!({"subscribed":true}));
        let id = "00000000-0000-4000-8000-000000000001";
        let beat = json!({"v":1,"event":"hotkeyHeartbeat","instanceId":id,"revision":2,"data":{"available":true}});
        let key = json!({"v":1,"event":"hotkey","instanceId":id,"revision":2,"data":{"id":format!("{id}:2"),"timestamp":mechrevo_control::clock::now(),"code":33,"state":"low","action":"keyboardBacklight"}});
        writeln!(f.get_mut(), "{beat}\n{key}").unwrap();
        let _ = f.read_line(&mut String::new());
    });
    let mut pipe = Pipe::connect(&opt.pipe, &stop).unwrap();
    assert_eq!(pipe.call(Call::Hotkeys).unwrap()["subscribed"], true);
    let mut tracker = device::RevisionTracker::default();
    tracker.status(&Snapshot::parse(snapshot()).unwrap(), true);
    let Frame::Heartbeat(id, true) = Frame::parse(pipe.line(1200).unwrap()).unwrap() else {
        panic!()
    };
    assert_eq!(tracker.heartbeat(&id), device::Update::Apply);
    let Frame::Hotkey(_, rev, _) = Frame::parse(pipe.line(1200).unwrap()).unwrap() else {
        panic!()
    };
    assert_eq!(tracker.key(&id, rev), device::Update::Apply);
    drop(pipe);
    worker.join().unwrap();
}
#[test]
fn win_key_ignores_incorrect_ack_and_clears_opposite_request() {
    let opt = options();
    let stop = Event::new(true, None).unwrap();
    let make = |name: &str, manual| Event::new(manual, Some(&opt.tray(name))).unwrap();
    let ready = make("HostReady", true);
    ready.set();
    let active = Arc::new(make("WinKeyActive", true));
    let ack = Arc::new(make("WinKeyAck", false));
    let on = make("WinKeyOn", false);
    let off = make("WinKeyOff", false);
    off.set();
    ack.set();
    let (answer, mark) = (ack.clone(), active.clone());
    let worker = thread::spawn(move || {
        assert!(on.wait(1400));
        answer.set();
        thread::sleep(Duration::from_millis(80));
        mark.set();
        answer.set();
    });
    kernel::request_key(&opt, true, &stop).unwrap();
    assert!(!off.wait(0));
    assert_eq!(kernel::win_key(&opt), Some(true));
    worker.join().unwrap();
    ready.reset();
    assert!(kernel::request_key(&opt, false, &stop).is_err());
}
#[test]
fn single_instance_activation_and_open_confirmation() {
    let opt = options();
    let first = Instance::claim(&opt).unwrap().unwrap();
    let opened = Event::new(false, Some(&opt.opened().unwrap())).unwrap();
    let activate = first.clone();
    let worker = thread::spawn(move || {
        assert!(activate.activate.wait(2000));
        activate.activated.set();
    });
    assert!(Instance::claim(&opt).unwrap().is_none());
    Instance::opened(&opt);
    assert!(opened.wait(0));
    worker.join().unwrap();
    first.closing.set();
    drop(first);
    assert!(Instance::claim(&opt).unwrap().is_some());
}
#[test]
fn other_endpoint_cannot_queue_a_write() {
    let opt = options();
    let name = opt.write_mutex();
    let _owner = Lock::acquire(&name, 0).unwrap();
    thread::spawn(move || assert!(Lock::acquire(&name, 0).is_err()))
        .join()
        .unwrap();
}
