#![cfg(windows)]
//! Exercise the actual version-stamped products from Build-Release.ps1.
//! Random private endpoint, read-only backend, isolated diagnostic demo UI.
use mechrevo_control::{
    demo::{CORE, EXTRA, FIRMWARE},
    device::{self, Rpc},
    entry::Options,
    native::{
        kernel::{Event, signal},
        pipe::Pipe,
    },
    protocol::{Call, Frame, Snapshot},
};
use std::{
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

struct Product(Child);
impl Product {
    fn launch(relative: &str, args: &[String]) -> Self {
        let name = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
        let path = name
            .canonicalize()
            .expect("stamped native product is required");
        Self(
            Command::new(path)
                .args(args)
                .stdin(Stdio::null())
                .spawn()
                .expect("launch native product"),
        )
    }
    fn alive(&mut self) {
        assert!(
            self.0.try_wait().unwrap().is_none(),
            "child exited prematurely"
        );
    }
    fn exited_successfully(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(12);
        while Instant::now() < deadline {
            if let Some(status) = self.0.try_wait().unwrap() {
                assert!(status.success(), "unexpected exit status {status}");
                return;
            }
            thread::sleep(Duration::from_millis(30));
        }
        panic!("child did not exit");
    }
}
impl Drop for Product {
    fn drop(&mut self) {
        // Only the child launched here. Never enumerate or stop user processes.
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}
fn endpoint(kind: &str) -> String {
    format!(
        "MechrevoWindow.Test.{kind}.{}.{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    )
}

#[test]
fn stamped_native_service_accepts_frontend_rpc_and_both_streams_read_only() {
    let name = endpoint("Native");
    let mut svc = Product::launch("../backend/MechrevoCheck.exe", &[format!("--pipe={name}")]);
    let stop = Event::new(true, None).unwrap();
    let deadline = Instant::now() + Duration::from_secs(25);
    let connect = || {
        loop {
            match Pipe::connect(&name, &stop) {
                Ok(p) => return p,
                Err(e) => assert!(Instant::now() < deadline, "private pipe: {e}"),
            }
            thread::sleep(Duration::from_millis(50));
        }
    };
    let mut rpc = connect();
    let (initial, caps) = loop {
        svc.alive();
        match device::refresh(&mut rpc) {
            Ok(pair) => break pair,
            Err(e) => assert!(e == "Busy" && Instant::now() < deadline, "{e}"),
        }
        thread::sleep(Duration::from_millis(120));
    };
    assert_eq!(initial.service_version.as_deref(), Some("2.0.0"));
    assert_eq!(initial.device_generation, Some(0));
    assert_eq!(initial.keyboard_backlight, None);
    for (key, _) in CORE.into_iter().chain(EXTRA).chain(FIRMWARE) {
        assert!(caps.contains_key(key), "missing v1 feature {key}");
    }
    assert!(caps.values().all(|c| !c.writable));
    let mut status = connect();
    let mut hot = connect();
    assert_eq!(status.call(Call::Status).unwrap()["subscribed"], true);
    assert_eq!(hot.call(Call::Hotkeys).unwrap()["subscribed"], true);
    let Frame::Heartbeat(id, false) = Frame::parse(hot.line(3000).unwrap()).unwrap() else {
        panic!("expected a private, unavailable hotkey source");
    };
    assert_eq!(id, initial.instance_id);
    let mut revision = 0;
    for _ in 0..2 {
        let Frame::Status(s) = Frame::parse(status.line(10000).unwrap()).unwrap() else {
            panic!("expected a complete status frame");
        };
        assert!(s.same_device(&initial));
        assert!(s.revision >= initial.revision && s.revision > revision);
        revision = s.revision;
    }
    let last = Snapshot::parse(rpc.call(Call::Snapshot).unwrap()).unwrap();
    assert!(last.same_device(&initial) && last.revision >= revision);
    svc.alive();
}

#[test]
fn stamped_software_window_activates_and_exits_without_a_resident_copy() {
    let args = [
        "--demo".to_owned(),
        "--allow-elevated".to_owned(),
        format!("--pipe={}", endpoint("Demo")),
    ];
    let opt = Options::parse(args.clone()).unwrap();
    let start = || Product::launch("build/MechrevoControl.exe", &args);
    let mut window = start();
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        window.alive();
        if Event::open(&opt.frontend("V11"), false).is_some_and(|event| event.wait(0)) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the demo did not claim its own events"
        );
        thread::sleep(Duration::from_millis(40));
    }
    // The second invocation exits successfully only after an Activated signal
    // from a visible, restored real HWND in the first Slint event loop.
    start().exited_successfully();
    window.alive();
    measure_demo(window.0.id(), true);
    assert!(signal(&opt.frontend("Exit")));
    window.exited_successfully();
    measure_demo(window.0.id(), false);
    assert!(Event::open(&opt.frontend("V11"), false).is_none());
}

// Validate the owner's read-only sampler against a known, isolated PID. A
// hosted Server demo observation is not a Dove4 memory or launch assertion.
fn measure_demo(pid: u32, running: bool) {
    let script = r#"
        $ErrorActionPreference = 'Stop'
        $rows = @(& .\analysis\Measure-Native.ps1 -Samples 1)
        $demo = @($rows | Where-Object { $_.Component -eq 'Window' -and $_.ProcessId -eq [int]$env:DEMO_TEST_PID })
        if ($env:DEMO_TEST_RUNNING -eq 'true') {
            if ($demo.Count -ne 1 -or $demo[0].Status -ne 'Running' -or
                $demo[0].PrivateWorkingSetBytes -le 0 -or $demo[0].Threads -le 0 -or
                $demo[0].Handles -le 0 -or $null -ne $demo[0].LaunchToOpenedMs) { throw 'Missing demo counters' }
            $observed = $demo[0] | ConvertTo-Json -Compress
            if (!$observed.Contains('"LaunchToOpenedMs":null')) { throw 'Unavailable launch time must be JSON null' }
            Write-Host ('CI isolated demo only (not Dove4): ' + $observed)
        } elseif ($demo.Count -ne 0) { throw 'The demo PID was still present after exit.' }
    "#;
    let exit = Command::new("powershell.exe")
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap())
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
        ])
        .env("DEMO_TEST_PID", pid.to_string())
        .env("DEMO_TEST_RUNNING", running.to_string())
        .status()
        .unwrap();
    assert!(exit.success(), "PowerShell process sampler failed: {exit}");
}
