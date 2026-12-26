mod renderer;

use crate::gdi::Dib;
use crate::surface::{self, AMBER as ORANGE, EMERALD as GREEN, GRAY as MUTED, INDIGO, SKY as BLUE};
use crate::win::{self, Handle, Hwnd, Point, Rect, layout, wide};
use std::ptr::{null, null_mut};
use std::task::Poll;
use std::time::Instant;

pub const TIMER: usize = 1;
const FADE: u32 = 180;
const UNKNOWN: &str = "已收到按键，状态未知";

pub struct Card {
    title: &'static str,
    status: String,
    accent: u32,
    level: Option<u8>,
}
impl Card {
    pub fn message(title: &'static str, status: impl Into<String>) -> Self {
        let status = status.into();
        let accent = match (title, status.as_str()) {
            ("日用流畅", _) => INDIGO,
            (_, "智能选档" | "已开启") => GREEN,
            (_, s) if s.contains("失败") || s.contains("未确认") => MUTED,
            _ => BLUE,
        };
        Self {
            title,
            status,
            accent,
            level: None,
        }
    }
    pub fn hotkey(action: &str, state: Option<&str>) -> Self {
        let s = state.unwrap_or_default();
        let title = match action {
            "touchpad" => "触摸板",
            "keyboardBacklight" => "键盘背光",
            "performanceMode" => "性能档位",
            "fnLock" => "Fn 锁定",
            "microphoneMute" => "麦克风静音键",
            "refreshRate" => "刷新率切换键",
            "winKeyLock" => "Win 键锁",
            _ => "固件热键",
        };
        let (text, accent, level) = match (action, s) {
            ("touchpad", "on") => ("已开启", GREEN, None),
            ("touchpad", "off") => ("已关闭", ORANGE, None),
            ("keyboardBacklight", "off") => ("已关闭", MUTED, Some(0)),
            ("keyboardBacklight", "low") => ("半亮", BLUE, Some(1)),
            ("keyboardBacklight", "high") => ("高亮", GREEN, Some(2)),
            ("performanceMode", "balanced") => ("平衡", BLUE, None),
            ("performanceMode", "performance") => ("性能", ORANGE, None),
            ("fnLock" | "winKeyLock", "on") => ("已锁定", ORANGE, None),
            ("fnLock" | "winKeyLock", "off") => ("已解锁", MUTED, None),
            ("microphoneMute", "muted" | "on") => ("已静音", ORANGE, None),
            ("microphoneMute", "unmuted" | "off") => ("已开启", GREEN, None),
            ("refreshRate", v)
                if v.strip_suffix(" Hz")
                    .unwrap_or(v)
                    .parse::<u32>()
                    .is_ok_and(|n| n > 1) =>
            {
                (v, BLUE, None)
            }
            ("winKeyLock", _) => ("状态未知", MUTED, None),
            _ => (UNKNOWN, MUTED, None),
        };
        Self {
            title,
            status: text.to_owned(),
            accent,
            level,
        }
    }
}

#[repr(C)]
struct Size {
    w: i32,
    h: i32,
}
layout!(Size, 8, 4, w = 0, h = 4);

impl Size {
    fn at(dpi: i32) -> Self {
        let px = |n| (n * dpi + 48) / 96;
        Self {
            w: px(surface::WIDTH),
            h: px(surface::HEIGHT),
        }
    }
    fn bytes(&self) -> usize {
        (self.w * self.h * 4) as usize
    }
    fn position(&self, work: &Rect, dpi: i32) -> Point {
        let available = (work.bottom - work.top - self.h).max(0);
        Point {
            x: work.left + (work.right - work.left - self.w).max(0) / 2,
            y: work.top + (available - 64 * dpi / 96).max(0),
        }
    }
}

#[repr(C)]
#[derive(Default)]
struct MonitorInfo {
    size: u32,
    screen: Rect,
    work: Rect,
    flags: u32,
}
layout!(
    MonitorInfo,
    40,
    4,
    size = 0,
    screen = 4,
    work = 20,
    flags = 36
);

#[repr(C)]
struct Blend {
    op: u8,
    flags: u8,
    alpha: u8,
    format: u8,
}
layout!(Blend, 4, 1, op = 0, flags = 1, alpha = 2, format = 3);
#[link(name = "user32")]
unsafe extern "system" {
    fn UpdateLayeredWindow(
        hwnd: Hwnd,
        dest: Handle,
        pos: *const Point,
        size: *const Size,
        src: Handle,
        offset: *const Point,
        key: u32,
        blend: *const Blend,
        flags: u32,
    ) -> i32;
    fn GetForegroundWindow() -> Hwnd;
    fn MonitorFromWindow(hwnd: Hwnd, flags: u32) -> Handle;
    fn GetMonitorInfoW(monitor: Handle, info: *mut MonitorInfo) -> i32;
    fn GetDpiForWindow(hwnd: Hwnd) -> u32;
    fn SetWindowTextW(hwnd: Hwnd, text: *const u16) -> i32;
    fn SetWindowPos(hwnd: Hwnd, after: Hwnd, x: i32, y: i32, w: i32, h: i32, flags: u32) -> i32;
}

// Native fallback for restricted diagnostics, a missing sibling or a failed render.
fn fallback(card: &Card, scale: i32) -> Option<Dib> {
    let px = |n: i32| (n * scale + 48) / 96;
    let Size { w, h } = Size::at(scale);
    let mut dib = Dib::new(w, h)?;
    let line = |y1, y2| Rect {
        left: px(30),
        top: px(y1),
        right: w - px(16),
        bottom: px(y2),
    };
    dib.text(card.title, px(13), 500, line(7, 32))?;
    dib.text(&card.status, px(19), 600, line(32, 65))?;
    surface::shade(dib.pixels(), w, scale, card.accent, card.level);
    Some(dib)
}

struct Target {
    hwnd: Hwnd,
    work: Rect,
    dpi: i32,
}
impl Target {
    fn foreground() -> Option<Self> {
        let mut monitor = MonitorInfo {
            size: size_of::<MonitorInfo>() as u32,
            ..Default::default()
        };
        // Create the hidden popup on the actual destination monitor first.
        // Its own DPI is correct even when the foreground app is DPI-unaware.
        let hwnd = unsafe {
            let handle = MonitorFromWindow(GetForegroundWindow(), 1); // MONITOR_DEFAULTTOPRIMARY
            if GetMonitorInfoW(handle, &mut monitor) == 0 {
                return None;
            }
            let work = &monitor.work;
            win::CreateWindowExW(
                // WS_EX_LAYERED | TRANSPARENT | TOPMOST | TOOLWINDOW | NOACTIVATE
                0x80000 | 0x20 | 8 | 0x80 | 0x08000000,
                wide("STATIC").as_ptr(),
                null(),
                0x80000000, // WS_POPUP, initially hidden
                work.left + (work.right - work.left) / 2,
                work.top + (work.bottom - work.top) / 2,
                1,
                1,
                0,
                null_mut(),
                win::GetModuleHandleW(null()),
                null_mut(),
            )
        };
        if hwnd == 0 {
            return None;
        }
        let dpi = unsafe { GetDpiForWindow(hwnd) }.clamp(96, 384) as i32;
        Some(Self {
            hwnd,
            work: monitor.work,
            dpi,
        })
    }
}
impl Drop for Target {
    fn drop(&mut self) {
        unsafe {
            win::DestroyWindow(self.hwnd);
        }
    }
}

struct Frame {
    target: Target,
    dib: Dib,
    size: Size,
    pos: Point,
    start: Instant,
    duration: u32,
}
impl Frame {
    fn draw(&self, alpha: u8) -> bool {
        let blend = Blend {
            op: 0,
            flags: 0,
            alpha,
            format: 1,
        };
        unsafe {
            UpdateLayeredWindow(
                self.target.hwnd,
                null_mut(),
                &self.pos,
                &self.size,
                self.dib.dc(),
                &Point::default(),
                0,
                &blend,
                2,
            ) != 0
        }
    }
}

struct Request {
    card: Card,
    duration: u32,
}
struct Pending {
    request: Request,
    target: Target,
    job: renderer::Job,
}

pub struct Osd {
    owner: Hwnd,
    diagnostic: bool,
    pending: Option<Pending>,
    next: Option<Request>,
    frame: Option<Frame>,
}
impl Osd {
    pub fn new(owner: Hwnd, diagnostic: bool) -> Self {
        Self {
            owner,
            diagnostic,
            pending: None,
            next: None,
            frame: None,
        }
    }
    fn timer(&self, ms: u32) -> bool {
        unsafe { win::SetTimer(self.owner, TIMER, ms, null_mut()) != 0 }
    }
    pub fn hide(&mut self) {
        unsafe {
            win::KillTimer(self.owner, TIMER);
        }
        self.next = None;
        self.pending = None;
        self.frame = None;
    }
    pub fn show(&mut self, card: Card, duration: u32) {
        let request = Request { card, duration };
        // Bound a burst to one in-flight renderer and the most recent request.
        // Its predecessor is discarded even if its frame eventually succeeds.
        if self.pending.is_some() {
            self.next = Some(request);
        } else {
            self.start(request);
        }
    }
    fn start(&mut self, request: Request) {
        self.hide();
        let Some(target) = Target::foreground() else {
            return;
        };
        // --allow-elevated forbids all launches, even under a normal token.
        if !self.diagnostic
            && let Some(job) = renderer::Job::start(&request.card, target.dpi)
            && self.timer(16)
        {
            self.pending = Some(Pending {
                request,
                target,
                job,
            });
        } else {
            self.present(request, target, None);
        }
    }
    fn present(&mut self, request: Request, target: Target, pixels: Option<Vec<u8>>) {
        let size = Size::at(target.dpi);
        let pos = size.position(&target.work, target.dpi);
        let (dib, title) = if let Some(bytes) = pixels {
            let Some(mut dib) = Dib::new(size.w, size.h) else {
                return;
            };
            for (dst, src) in dib.pixels().iter_mut().zip(bytes.as_chunks::<4>().0) {
                *dst = u32::from_le_bytes(*src);
            }
            (dib, "MechrevoControl.SlintOSD")
        } else {
            let Some(dib) = fallback(&request.card, target.dpi) else {
                return;
            };
            (dib, "MechrevoControl.FallbackOSD")
        };
        let hwnd = target.hwnd;
        let frame = Frame {
            target,
            dib,
            size,
            pos,
            start: Instant::now(),
            duration: request.duration,
        };
        // SHOWWINDOW | NOACTIVATE | NOMOVE | NOSIZE. A caller's hidden startup
        // flags must not suppress the first OSD. Never activate or call ShowWindow.
        if unsafe { SetWindowTextW(hwnd, wide(title).as_ptr()) } != 0
            && frame.draw(255)
            && self.timer(request.duration.saturating_sub(FADE))
            && unsafe { SetWindowPos(hwnd, -1, 0, 0, 0, 0, 0x53) } != 0
        {
            self.frame = Some(frame);
        } else {
            self.hide();
        }
    }
    pub fn tick(&mut self) {
        if let Some(p) = &mut self.pending {
            let Poll::Ready(pixels) = p.job.poll() else {
                return;
            };
            let Pending {
                request,
                target,
                job,
            } = self.pending.take().unwrap();
            drop(job);
            unsafe {
                win::KillTimer(self.owner, TIMER);
            }
            if let Some(next) = self.next.take() {
                self.start(next);
            } else {
                self.present(request, target, pixels);
            }
            return;
        }
        let Some(f) = &self.frame else { return };
        let left = u128::from(f.duration).saturating_sub(f.start.elapsed().as_millis());
        if left > u128::from(FADE) {
            if !self.timer(left as u32 - FADE) {
                self.hide()
            }
            return;
        } // stale timer after a rapid replacement
        let t = left as f32 / FADE as f32;
        let alpha = (255. * t * t * (3. - 2. * t)) as u8;
        if alpha == 0 || !f.draw(alpha) || !self.timer(16) {
            self.hide()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_physical_pixels_and_negative_monitor_coordinates() {
        let work = Rect {
            left: -1920,
            top: -120,
            right: 0,
            bottom: 920,
        };
        for (dpi, w, h) in [
            (96, 288, 76),
            (120, 360, 95),
            (132, 396, 105),
            (144, 432, 114),
            (168, 504, 133),
            (192, 576, 152),
            (384, 1152, 304),
        ] {
            let size = Size::at(dpi);
            assert_eq!((size.w, size.h), (w, h));
            assert_eq!(size.bytes(), (w * h * 4) as usize);
            let pos = size.position(&work, dpi);
            assert_eq!(pos.x + w / 2, -960);
            assert_eq!(pos.y + h, 920 - 64 * dpi / 96);
        }
        let pos = Size::at(384).position(
            &Rect {
                left: -800,
                top: -240,
                right: 0,
                bottom: 0,
            },
            384,
        );
        assert_eq!((pos.x, pos.y), (-800, -240));
    }

    // Exercise the compositor entirely in memory. No window or physical display.
    #[test]
    fn offscreen_cards_and_icons_release_gdi_objects() {
        let _guard = crate::gdi::GDI_TEST.lock().unwrap();
        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetGuiResources(process: Handle, kind: u32) -> u32;
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> Handle;
        }
        let counts = || unsafe {
            [
                GetGuiResources(GetCurrentProcess(), 0),
                GetGuiResources(GetCurrentProcess(), 1),
            ]
        };
        let draw = |scale| {
            let size = Size::at(scale);
            let mut dib =
                fallback(&Card::hotkey("keyboardBacklight", Some("high")), scale).unwrap();
            let pixels = dib.pixels();
            assert_eq!(pixels[0], 0);
            assert_eq!(pixels.len(), (size.w * size.h) as usize);
            assert!(pixels.contains(&0xfff1f5f9));
            assert!(pixels.contains(&0xff10b981));
            for pixel in pixels {
                let [b, g, r, a] = pixel.to_le_bytes();
                assert!(b <= a && g <= a && r <= a);
            }
            let _icon = crate::gdi::Icon::create(crate::gdi::SKY).unwrap();
        };
        // Warm up GDI and both font sizes before taking the baseline.
        for scale in [96, 144] {
            draw(scale)
        }
        let before = counts();
        for _ in 0..8 {
            for scale in [96, 144] {
                draw(scale)
            }
        }
        assert_eq!(counts(), before);
    }

    #[test]
    fn all_unknown_states_are_explicit() {
        for action in [
            "touchpad",
            "keyboardBacklight",
            "performanceMode",
            "fnLock",
            "microphoneMute",
            "refreshRate",
            "winKeyLock",
        ] {
            for state in [None, Some("???")] {
                let c = Card::hotkey(action, state);
                assert!(c.status.contains("状态未知"));
                assert_eq!(c.level, None);
            }
        }
    }
    #[test]
    fn labels_and_confirmed_states() {
        for (action, state, title, text) in [
            ("touchpad", "off", "触摸板", "已关闭"),
            ("touchpad", "on", "触摸板", "已开启"),
            ("performanceMode", "balanced", "性能档位", "平衡"),
            ("performanceMode", "performance", "性能档位", "性能"),
            ("fnLock", "on", "Fn 锁定", "已锁定"),
            ("winKeyLock", "off", "Win 键锁", "已解锁"),
            ("microphoneMute", "muted", "麦克风静音键", "已静音"),
            ("microphoneMute", "unmuted", "麦克风静音键", "已开启"),
            ("refreshRate", "120 Hz", "刷新率切换键", "120 Hz"),
        ] {
            let c = Card::hotkey(action, Some(state));
            assert_eq!((c.title, c.status.as_str()), (title, text))
        }
    }
    #[test]
    fn three_backlight_steps() {
        for (i, (s, text)) in [("off", "已关闭"), ("low", "半亮"), ("high", "高亮")]
            .into_iter()
            .enumerate()
        {
            let c = Card::hotkey("keyboardBacklight", Some(s));
            assert_eq!((c.status.as_str(), c.level), (text, Some(i as u8)));
        }
    }
    #[test]
    fn message_accents() {
        assert_eq!(Card::message("日用流畅", "已开启").accent, INDIGO);
        assert_eq!(Card::message("选档策略", "智能选档").accent, GREEN);
        assert_eq!(
            Card::hotkey("performanceMode", Some("performance")).accent,
            ORANGE
        );
        assert_eq!(Card::hotkey("performanceMode", None).accent, MUTED);
    }
    #[test]
    fn translucent_background_and_opaque_glyph() {
        use crate::surface::{argb, composite};
        assert_eq!(composite(0xffffff, 0), argb(0x0e131d, 240));
        assert_eq!(composite(0xffffff, 255), 0xffffffff);
    }
}
