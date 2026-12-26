use crate::gdi::Dib;
use crate::surface::{self, AMBER as ORANGE, EMERALD as GREEN, GRAY as MUTED, INDIGO, SKY as BLUE};
use crate::win::{self, Handle, Hwnd, Point, Rect, layout, wide};
use std::ptr::{null, null_mut};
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

fn render(card: &Card, scale: i32, light: bool) -> Option<(Dib, Size)> {
    use surface::{PAD_TOP, PAD_X};
    let px = |n: i32| (n * scale + 48) / 96;
    let (w, h) = (px(surface::CANVAS_W), px(surface::CANVAS_H));
    let mut dib = Dib::new(w, h)?;
    let right = if card.level.is_some() {
        surface::LEVEL_X - 10
    } else {
        surface::WIDTH - 16
    };
    let line = |y1, y2| Rect {
        left: px(PAD_X + 34),
        top: px(PAD_TOP + y1),
        right: px(PAD_X + right),
        bottom: px(PAD_TOP + y2),
    };
    dib.text(card.title, px(12), 500, line(13, 31))?;
    dib.text(
        &card.status,
        px(18),
        700,
        line(33, surface::STATUS_CENTER + 14),
    )?;
    surface::shade(dib.pixels(), w, scale, card.accent, card.level, light);
    Some((dib, Size { w, h }))
}

fn position(area: Rect, size: &Size, scale: i32) -> Point {
    // Anchor the visible card, excluding the transparent shadow margin.
    Point {
        x: area.left + (area.right - area.left - size.w) / 2,
        y: area.bottom - size.h - ((64 - surface::PAD_BOTTOM) * scale + 48) / 96,
    }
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
    pub fn show(&mut self, owner: Hwnd, card: Card, duration: u32, light: bool) {
        self.hide();
        let mut area = Rect::default();
        if unsafe { SystemParametersInfoW(48, 0, &mut area, 0) } == 0 {
            return;
        }
        let scale = unsafe { GetDpiForSystem() }.clamp(96, 384) as i32;
        let Some((dib, size)) = render(&card, scale, light) else {
            return;
        };
        let pos = position(area, &size, scale);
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
        let draw = |scale, light| {
            let (mut dib, size) = render(
                &Card::hotkey("keyboardBacklight", Some("high")),
                scale,
                light,
            )
            .unwrap();
            let pixels = dib.pixels();
            assert_eq!(pixels[0], 0);
            assert_eq!(pixels.len(), (size.w * size.h) as usize);
            assert!(pixels.contains(&if light { 0xff0f172a } else { 0xfff1f5f9 }));
            assert!(pixels.contains(&if light { 0xff059669 } else { 0xff10b981 }));
            for pixel in pixels {
                let [b, g, r, a] = pixel.to_le_bytes();
                assert!(b <= a && g <= a && r <= a);
            }
            let _icon = crate::gdi::Icon::create(crate::gdi::SKY).unwrap();
        };
        // Warm up GDI and both font sizes before taking the baseline.
        let scales = [96, 144, 192, 288, 384];
        for scale in scales {
            draw(scale, false)
        }
        let before = counts();
        for light in [true, false] {
            for scale in scales {
                draw(scale, light)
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
    fn position_keeps_visible_card_centered_and_above_taskbar() {
        for dpi in [96, 120, 144, 168, 192, 240, 288, 384] {
            let area = Rect {
                left: 48,
                top: 0,
                right: 2880,
                bottom: 1700,
            };
            let size = Size {
                w: 336 * dpi / 96,
                h: 124 * dpi / 96,
            };
            let pos = position(area, &size, dpi);
            assert_eq!(pos.x + size.w / 2, (48 + 2880) / 2);
            assert_eq!(pos.y + (16 + 76) * dpi / 96, 1700 - 64 * dpi / 96);
        }
    }
}
