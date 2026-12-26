//! Interactive diagnostic client. It has no local firmware setter.
use crate::{
    daily::valid_guid,
    json::Json,
    pipe::{Event, Pipe},
    policy::Mode,
    protocol, service,
    win::{self, Library, Ptr, wide},
    wmi::{InvokeError, Wmi},
};
use std::{
    fs::OpenOptions,
    io::{self, Write},
    path::PathBuf,
    ptr::null_mut,
    time::{Duration, Instant},
};

struct Client {
    pipe: Pipe,
    stop: Event,
    bytes: Vec<u8>,
}
fn invalid() -> io::Error {
    io::Error::other("Unexpected or unconfirmed service response")
}
impl Client {
    fn open() -> io::Result<Self> {
        Ok(Self {
            pipe: Pipe::client()?,
            stop: Event::new()?,
            bytes: Vec::new(),
        })
    }
    fn receive(&mut self, deadline: Instant) -> io::Result<Json> {
        loop {
            if let Some(i) = self.bytes.iter().position(|&b| b == b'\n') {
                if i > 65536 {
                    return Err(invalid());
                }
                let j = Json::parse(&self.bytes[..i]).ok_or_else(invalid)?;
                self.bytes.drain(..=i);
                if j.get("v") != &Json::from(1u32) {
                    return Err(invalid());
                }
                return Ok(j);
            }
            if self.bytes.len() > 65536 {
                return Err(invalid());
            }
            let mut buf = [0; 4096];
            let n = self.pipe.read(&self.stop, &mut buf, Some(deadline))?;
            if n == 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            self.bytes.extend_from_slice(&buf[..n]);
        }
    }
    fn request(&mut self, method: &str, mode: Option<Mode>, log: &mut String) -> io::Result<Json> {
        let id = win::instance()?;
        let mut request = Json::object([
            ("v", 1u32.into()),
            ("requestId", id.as_str().into()),
            ("method", method.into()),
        ]);
        if let Some(m) = mode {
            request.set("mode", m.name())
        }
        self.pipe.line(&self.stop, request.to_string())?;
        let response = self
            .receive(Instant::now() + Duration::from_secs(if mode.is_some() { 10 } else { 6 }))?;
        log.push_str(&format!("{method} {response}\n"));
        if response.get("requestId").text() != Some(&id)
            || response.has("event")
            || response.has("error")
            || !matches!(response.get("result"), Json::Object(_))
        {
            return Err(invalid());
        }
        Ok(response.get("result").clone())
    }
}
fn same_device(a: &Json, b: &Json) -> bool {
    a.get("instanceId").text().is_some_and(valid_guid)
        && a.get("instanceId") == b.get("instanceId")
        && a.get("deviceGeneration").number::<u64>().is_some()
        && a.get("deviceGeneration") == b.get("deviceGeneration")
}
fn revision(row: &Json) -> io::Result<u64> {
    row.get("revision").number().ok_or_else(invalid)
}
fn mode(row: &Json) -> io::Result<Mode> {
    Mode::parse(row.get("mode").text()).ok_or_else(invalid)
}
fn fresh(log: &mut String) -> io::Result<Json> {
    let mut c = Client::open()?;
    if c.request("subscribeStatus", None, log)?
        .get("subscribed")
        .bool()
        != Some(true)
    {
        return Err(invalid());
    }
    let deadline = Instant::now() + Duration::from_secs(12);
    let mut first = None;
    while Instant::now() < deadline {
        let frame = c.receive(deadline)?;
        let row = frame.get("data");
        if frame.get("event").text() != Some("status")
            || frame.get("revision") != row.get("revision")
            || frame.get("instanceId") != row.get("instanceId")
            || row.get("timestamp").text().is_none()
        {
            return Err(invalid());
        }
        if let Some(ref baseline) = first {
            if !same_device(baseline, row) {
                return Err(invalid());
            }
            if revision(row)? > revision(baseline)?
                && row.get("timestamp") != baseline.get("timestamp")
            {
                log.push_str(&format!("Live status {frame}\n"));
                return Ok(row.clone());
            }
        } else {
            first = Some(row.clone())
        }
    }
    Err(io::ErrorKind::TimedOut.into())
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateMutexW(sa: Ptr, initial: i32, name: *const u16) -> Ptr;
    fn WaitForSingleObject(handle: Ptr, ms: u32) -> u32;
    fn ReleaseMutex(handle: Ptr) -> i32;
    fn CloseHandle(handle: Ptr) -> i32;
}
struct Lock(Ptr);
impl Drop for Lock {
    fn drop(&mut self) {
        unsafe {
            ReleaseMutex(self.0);
            CloseHandle(self.0);
        }
    }
}
fn lock() -> io::Result<Lock> {
    let name = wide(r"Local\MechrevoControl.ControlWrite.mechrevo.control.v1");
    unsafe {
        let handle = CreateMutexW(null_mut(), 0, name.as_ptr());
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        if !matches!(WaitForSingleObject(handle, 0), 0 | 128) {
            CloseHandle(handle);
            return Err(io::Error::other("Another control write is running"));
        }
        Ok(Lock(handle))
    }
}
fn preflight(baseline: &Json, require_ac: bool, log: &mut String) -> io::Result<(Client, Json)> {
    let mut c = Client::open()?;
    if c.request("getCapabilities", None, log)?
        .get("mode")
        .get("writable")
        .bool()
        != Some(true)
    {
        return Err(invalid());
    }
    let before = c.request("getSnapshot", None, log)?;
    if !same_device(baseline, &before)
        || revision(&before)? < revision(baseline)?
        || mode(&before)? != mode(baseline)?
        || (require_ac && before.get("ac").bool() != Some(true))
        || before.get("dailySmooth").bool() != Some(false)
        || before.get("policy").text() != Some("manual")
    {
        return Err(invalid());
    }
    Ok((c, before))
}
fn set((mut c, before): (Client, Json), target: Mode, log: &mut String) -> io::Result<()> {
    if mode(&c.request("setPerformanceMode", Some(target), log)?)? != target {
        return Err(invalid());
    }
    let after = c.request("getSnapshot", None, log)?;
    if !same_device(&before, &after)
        || mode(&after)? != target
        || after.get("dailySmooth").bool() != Some(false)
        || after.get("policy").text() != Some("manual")
        || revision(&after)? <= revision(&before)?
    {
        return Err(invalid());
    }
    Ok(())
}
fn switch(log: &mut String) -> io::Result<()> {
    println!(
        "Connect AC, use manual policy, turn Daily Smooth off, then type SWITCH to test and restore the firmware mode."
    );
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    if line.trim_end_matches(['\r', '\n']) != "SWITCH" {
        log.push_str("Cancelled.\n");
        return Ok(());
    }
    let _lock = lock()?;
    let baseline = fresh(log)?;
    let original = mode(&baseline)?;
    if baseline.get("ac").bool() != Some(true)
        || baseline.get("dailySmooth").bool() != Some(false)
        || baseline.get("policy").text() != Some("manual")
    {
        return Err(io::Error::other(
            "Requires AC, manual policy and Daily Smooth off.",
        ));
    }
    let alternate = match original {
        Mode::Balanced => Mode::Performance,
        Mode::Performance => Mode::Balanced,
    };
    log.push_str(&format!(
        "Starting mode: {}. Test target: {}.\n",
        original.name(),
        alternate.name()
    ));
    // A failed preflight cannot have changed the device. Never undo another
    // application's independent change by entering the restoration path.
    let prepared = preflight(&baseline, true, log)?;
    let attempted = set(prepared, alternate, log);
    if let Err(e) = &attempted {
        log.push_str(&format!("Test change not confirmed ({e}). No replay.\n"))
    }
    std::thread::sleep(Duration::from_secs(2));
    let restore = (|| {
        let mut live = fresh(log)?;
        if !same_device(&baseline, &live) {
            return Err(invalid());
        }
        if mode(&live)? != original {
            let prepared = preflight(&live, false, log)?;
            set(prepared, original, log)?;
            live = fresh(log)?;
        }
        if !same_device(&baseline, &live) || mode(&live)? != original {
            return Err(invalid());
        }
        Ok(())
    })();
    if restore.is_err() {
        log.push_str(&format!(
            "RESTORE NOT CONFIRMED. Check the device and restore {} manually.\n",
            original.name()
        ));
    } else {
        log.push_str(&format!("Original mode confirmed: {}\n", original.name()));
    }
    log.push_str(&format!(
        "Service switch test passed={}\n",
        attempted.is_ok() && restore.is_ok()
    ));
    restore.and(attempted)
}
fn report(log: &str) -> io::Result<PathBuf> {
    type Desktop = unsafe extern "system" fn(Ptr, i32, Ptr, u32, *mut u16) -> i32;
    let dll = Library::system("shell32.dll").ok_or_else(invalid)?;
    let folder: Desktop = unsafe { dll.proc(c"SHGetFolderPathW") }.ok_or_else(invalid)?;
    let mut path = [0u16; 260];
    if unsafe { folder(null_mut(), 0x10, null_mut(), 0, path.as_mut_ptr()) } != 0 {
        return Err(invalid());
    }
    let n = path.iter().position(|&v| v == 0).ok_or_else(invalid)?;
    let out = PathBuf::from(String::from_utf16(&path[..n]).map_err(io::Error::other)?).join(
        format!("Mechrevo-{}.txt", win::timestamp().replace(':', "-")),
    );
    let mut f = OpenOptions::new().create_new(true).write(true).open(&out)?;
    f.write_all(log.as_bytes())?;
    f.sync_all()?;
    Ok(out)
}
pub fn run(test: bool) -> io::Result<()> {
    let mut log = format!("MechrevoCheck {} | IPC v1\n", protocol::VERSION);
    let result = if test {
        switch(&mut log)
    } else {
        log.push_str(&format!(
            "Service: {}\n",
            service::query()
                .map(str::to_owned)
                .unwrap_or_else(|e| e.to_string())
        ));
        Client::open().and_then(|mut client| {
            for name in ["getCapabilities", "getSnapshot"] {
                client.request(name, None, &mut log)?;
            }
            Ok(())
        })
    };
    let stop = Event::new()?;
    let wmi = Wmi::start(&stop);
    let describe = |result: Option<Result<&str, InvokeError>>| match result {
        Some(Ok(mode)) => mode.to_owned(),
        Some(Err(error)) => format!("unavailable ({error})"),
        None => "unavailable (WMI startup failed)".to_owned(),
    };
    let independent = describe(wmi.as_ref().map(Wmi::diagnostic_mode));
    let oem = describe(wmi.as_ref().map(Wmi::diagnostic_oem_mode));
    drop(wmi);
    log.push_str(&format!(
        "Independent WMI root/wmi (current user) GetPowerPlanMode: {independent}\nOEM read-only mode OemWMIfun (03 09): {oem}\n"
    ));
    crate::report::finish(
        test,
        result,
        log,
        io::stdin().lock(),
        io::stdout().lock(),
        report,
    )
}
