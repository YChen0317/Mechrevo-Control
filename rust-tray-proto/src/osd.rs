use crate::gdi::{Dib, argb};
use crate::win::{self, Handle, Hwnd, Point, Rect, layout, wide};
use std::ptr::{null, null_mut};
use std::time::Instant;

pub const TIMER: usize = 1;
const FADE: u32 = 180;
const BLUE: u32 = 0x66c2ff;
const GREEN: u32 = 0x51dfb1;
const ORANGE: u32 = 0xffb55b;
const MUTED: u32 = 0xa2b0c6;
const UNKNOWN: &str = "已收到按键，状态未知";

pub struct Card {
    title: &'static str,
    status: String,
    accent: u32,
    level: Option<u8>,
}
impl Card {
    pub fn message(title: &'static str, status: impl Into<String>) -> Self {
        Self {
            title,
            status: status.into(),
            accent: BLUE,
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
            ("fnLock" | "winKeyLock", "on") => ("已锁定", BLUE, None),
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
    fn SystemParametersInfoW(action: u32, param: u32, out: *mut Rect, flags: u32) -> i32;
    fn GetDpiForSystem() -> u32;
    fn SetWindowPos(hwnd: Hwnd, after: Hwnd, x: i32, y: i32, w: i32, h: i32, flags: u32) -> i32;
}

fn composite(rgb: u32, coverage: u32) -> u32 {
    // White/gray glyph coverage over the translucent #141A24 surface.
    let fg = argb(rgb, coverage);
    fg + argb(0x141a24, (255 - coverage) * 237 / 255)
}

fn render(card: &Card, scale: i32) -> Option<(Dib, Size)> {
    let px = |n: i32| (n * scale + 48) / 96;
    let (w, h) = (px(296), px(88));
    let mut dib = Dib::new(w, h)?;
    let line = |y1, y2| Rect {
        left: px(30),
        top: px(y1),
        right: w - px(16),
        bottom: px(y2),
    };
    dib.text(card.title, px(14), 500, line(10, 36))?;
    dib.text(&card.status, px(20), 600, line(36, 76))?;
    let r = px(18);
    for (i, pixel) in dib.pixels().iter_mut().enumerate() {
        let (x, y) = (i as i32 % w, i as i32 / w);
        let dx = (r - x.min(w - 1 - x)).max(0);
        let dy = (r - y.min(h - 1 - y)).max(0);
        let dist = dx * dx + dy * dy;
        let glyph = *pixel & 255;
        *pixel = if dist > (r - 1) * (r - 1) {
            let coverage = (r as f32 + 0.5 - (dist as f32).sqrt()).clamp(0., 1.);
            argb(0x141a24, (237. * coverage) as u32)
        } else if (px(13)..px(17)).contains(&x) && (px(20)..px(68)).contains(&y) {
            argb(card.accent, 255)
        } else if let Some(level) = card.level
            && x >= px(178)
            && x < px(277)
            && (px(53)..px(59)).contains(&y)
            && (x - px(178)) % px(34) < px(28)
        {
            let idx = (x - px(178)) / px(34);
            argb(
                if idx <= i32::from(level) {
                    card.accent
                } else {
                    0x384252
                },
                255,
            )
        } else {
            composite(if y < px(36) { 0xb9c7dc } else { 0xf6f9ff }, glyph)
        };
    }
    Some((dib, Size { w, h }))
}

struct Frame {
    hwnd: Hwnd,
    owner: Hwnd,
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
                self.hwnd,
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
    fn timer(&self, ms: u32) -> bool {
        unsafe { win::SetTimer(self.owner, TIMER, ms, null_mut()) != 0 }
    }
}
impl Drop for Frame {
    fn drop(&mut self) {
        unsafe {
            win::KillTimer(self.owner, TIMER);
            win::DestroyWindow(self.hwnd);
        }
    }
}

#[derive(Default)]
pub struct Osd(Option<Frame>);
impl Osd {
    pub fn hide(&mut self) {
        self.0 = None;
    }
    pub fn show(&mut self, owner: Hwnd, card: Card, duration: u32) {
        self.hide();
        let mut area = Rect::default();
        if unsafe { SystemParametersInfoW(48, 0, &mut area, 0) } == 0 {
            return;
        }
        let scale = unsafe { GetDpiForSystem() }.clamp(96, 384) as i32;
        let Some((dib, size)) = render(&card, scale) else {
            return;
        };
        let pos = Point {
            x: area.left + (area.right - area.left - size.w) / 2,
            y: area.bottom - size.h - 64 * scale / 96,
        };
        // WS_EX_LAYERED | TRANSPARENT | TOPMOST | TOOLWINDOW | NOACTIVATE
        let ex = 0x80000 | 0x20 | 8 | 0x80 | 0x08000000;
        let hwnd = unsafe {
            win::CreateWindowExW(
                ex,
                wide("STATIC").as_ptr(),
                null(),
                0x80000000,
                pos.x,
                pos.y,
                size.w,
                size.h,
                0,
                null_mut(),
                win::GetModuleHandleW(null()),
                null_mut(),
            )
        };
        if hwnd == 0 {
            return;
        }
        let frame = Frame {
            hwnd,
            owner,
            dib,
            size,
            pos,
            start: Instant::now(),
            duration,
        };
        // SHOWWINDOW | NOACTIVATE | NOMOVE | NOSIZE. A caller's hidden startup
        // flags must not suppress the first OSD.
        if frame.draw(255)
            && frame.timer(duration - FADE)
            && unsafe { SetWindowPos(hwnd, -1, 0, 0, 0, 0, 0x53) } != 0
        {
            self.0 = Some(frame);
        }
    }
    pub fn tick(&mut self) {
        let Some(f) = &self.0 else { return };
        let left = u128::from(f.duration).saturating_sub(f.start.elapsed().as_millis());
        if left > u128::from(FADE) {
            if !f.timer(left as u32 - FADE) {
                self.hide()
            }
            return;
        } // stale timer after a rapid replacement
        let t = left as f32 / FADE as f32;
        let alpha = (255. * t * t * (3. - 2. * t)) as u8;
        if alpha == 0 || !f.draw(alpha) || !f.timer(16) {
            self.hide()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            let (mut dib, size) =
                render(&Card::hotkey("keyboardBacklight", Some("high")), scale).unwrap();
            let pixels = dib.pixels();
            assert_eq!(pixels[0], 0);
            assert_eq!(pixels.len(), (size.w * size.h) as usize);
            assert!(pixels.contains(&0xfff6f9ff));
            assert!(pixels.contains(&0xff51dfb1));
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
    fn translucent_background_and_opaque_glyph() {
        assert_eq!(composite(0xffffff, 0), argb(0x141a24, 237));
        assert_eq!(composite(0xffffff, 255), 0xffffffff);
    }
}
