//! One disposable, windowless Slint renderer. The tray never waits for process
//! creation or pipe I/O on its window thread, including during a modal menu.
use super::{BLUE, Card, GREEN, INDIGO, ORANGE, Size};
use crate::win;
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::task::Poll;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_millis(600);

fn arguments(card: &Card, dpi: i32) -> [String; 6] {
    let tone = match card.accent {
        BLUE => "1",
        ORANGE => "2",
        GREEN => "3",
        INDIGO => "4",
        _ => "0",
    };
    [
        "--render-osd".into(),
        dpi.to_string(),
        tone.into(),
        card.level.map_or(-1, i32::from).to_string(),
        card.title.into(),
        card.status.clone(),
    ]
}

fn command(tray: &Path, args: [String; 6]) -> Option<Command> {
    // Never consult --ui-exe, PATH or a shell. Even in observation mode this
    // sibling receives only display data and no pipe or activation token.
    if !tray.is_absolute() {
        return None;
    }
    let mut cmd = Command::new(tray.with_file_name("MechrevoControl.exe"));
    cmd.current_dir(tray.parent()?)
        .args(args)
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    Some(cmd)
}

fn read_pixels(stdout: impl Read, length: usize) -> Option<Vec<u8>> {
    // Read one extra byte to distinguish an exact frame from trailing output.
    let mut bytes = Vec::with_capacity(length + 1);
    stdout
        .take(length as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    let (pixels, remainder) = bytes.as_chunks::<4>();
    let valid = bytes.len() == length
        && remainder.is_empty()
        && pixels
            .iter()
            .all(|&[b, g, r, a]| b <= a && g <= a && r <= a)
        && pixels.iter().any(|p| p[3] > 0)
        && pixels.iter().any(|p| p[3] == 0);
    valid.then_some(bytes)
}

struct Process {
    child: Child,
    pixels: Receiver<Vec<u8>>,
}

impl Drop for Process {
    fn drop(&mut self) {
        // Child::drop alone would leave a timed-out process running. Closing
        // its write end also unblocks the reader. Never signal a process by PID.
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
        }
    }
}

pub(super) struct Job {
    started: Instant,
    launched: Receiver<Process>,
    process: Option<Process>,
}

impl Job {
    pub(super) fn start(card: &Card, dpi: i32) -> Option<Self> {
        let args = arguments(card, dpi);
        let length = Size::at(dpi).bytes();
        let started = Instant::now();
        let (send, launched) = mpsc::channel();
        std::thread::Builder::new()
            .name("osd".into())
            .spawn(move || {
                let tray = std::env::current_exe().ok()?;
                let mut cmd = command(&tray, args)?;
                if started.elapsed() >= TIMEOUT || !matches!(win::elevated(), Ok(false)) {
                    return None;
                }
                let (tx, pixels) = mpsc::channel();
                let mut process = Process {
                    child: cmd.spawn().ok()?,
                    pixels,
                };
                let stdout = process.child.stdout.take()?;
                // A cancelled job drops the handle here, even if startup was slow.
                send.send(process).ok()?;
                tx.send(read_pixels(stdout, length)?).ok()
            })
            .ok()?;
        Some(Self {
            started,
            launched,
            process: None,
        })
    }

    pub(super) fn poll(&mut self) -> Poll<Option<Vec<u8>>> {
        if self.started.elapsed() >= TIMEOUT {
            return Poll::Ready(None);
        }
        if self.process.is_none() {
            match self.launched.try_recv() {
                Ok(p) => self.process = Some(p),
                Err(TryRecvError::Empty) => return Poll::Pending,
                Err(TryRecvError::Disconnected) => return Poll::Ready(None),
            }
        }
        let p = self.process.as_mut().unwrap();
        match p.child.try_wait() {
            Ok(None) => Poll::Pending,
            Ok(Some(status)) if status.success() => match p.pixels.try_recv() {
                Ok(bytes) => Poll::Ready(Some(bytes)),
                Err(TryRecvError::Empty) => Poll::Pending,
                Err(TryRecvError::Disconnected) => Poll::Ready(None),
            },
            _ => Poll::Ready(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_sibling_and_exact_arguments() {
        let tray = Path::new(r"C:\Program Files\机械革命\MechrevoTray.exe");
        let cmd = command(
            tray,
            arguments(&Card::hotkey("refreshRate", Some("120 Hz")), 144),
        )
        .unwrap();
        assert_eq!(
            cmd.get_program(),
            r"C:\Program Files\机械革命\MechrevoControl.exe"
        );
        assert_eq!(cmd.get_current_dir(), tray.parent());
        assert!(
            cmd.get_args()
                .eq(["--render-osd", "144", "1", "-1", "刷新率切换键", "120 Hz"])
        );
        for (card, tone, level) in [
            (Card::hotkey("fnLock", None), "0", "-1"),
            (Card::hotkey("keyboardBacklight", Some("off")), "0", "0"),
            (Card::hotkey("keyboardBacklight", Some("low")), "1", "1"),
            (Card::hotkey("keyboardBacklight", Some("high")), "3", "2"),
            (
                Card::hotkey("performanceMode", Some("performance")),
                "2",
                "-1",
            ),
            (Card::message("日用流畅", "已开启"), "4", "-1"),
        ] {
            let args = arguments(&card, 96);
            assert_eq!(&args[2..4], [tone, level]);
            assert!(command(Path::new("tray.exe"), args).is_none());
        }
    }

    #[test]
    fn only_one_complete_premultiplied_frame_is_accepted() {
        let frame = [0, 0, 0, 0, 9, 10, 20, 20];
        assert_eq!(read_pixels(&frame[..], 8).unwrap(), frame);
        for bad in [
            &frame[..7],
            &[0, 0, 0, 0, 9, 10, 20, 20, 1],
            &[0; 8],
            &[255; 8],
            &[0, 0, 0, 0, 8, 9, 21, 20],
        ] {
            assert!(read_pixels(bad, 8).is_none());
        }
    }

    #[test]
    fn timeout_and_cancelled_start_fail_closed() {
        let (tx, launched) = mpsc::channel();
        let mut job = Job {
            started: Instant::now(),
            launched,
            process: None,
        };
        assert_eq!(job.poll(), Poll::Pending);
        job.started -= TIMEOUT;
        assert_eq!(job.poll(), Poll::Ready(None));
        drop(tx);
        job.started = Instant::now();
        assert_eq!(job.poll(), Poll::Ready(None));
    }
}
