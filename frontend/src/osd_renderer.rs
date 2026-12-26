//! Private tray protocol. Render one Slint frame into the inherited stdout
//! pipe, without creating a native window, entering winit or claiming an instance.
use super::{Osd, Overlay};
use slint::{
    ComponentHandle, PhysicalSize, SharedPixelBuffer, SharedString,
    platform::{
        self, Platform, WindowAdapter, WindowEvent,
        software_renderer::{MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType},
    },
};
use std::{
    error::Error,
    ffi::{OsStr, OsString},
    io::{self, Write},
    ops::RangeInclusive,
    rc::Rc,
};

fn number(arg: &OsStr, range: RangeInclusive<i32>) -> Option<i32> {
    let text = arg.to_str()?;
    let n: i32 = text.parse().ok()?;
    (range.contains(&n) && text == n.to_string()).then_some(n)
}

fn label(arg: &OsStr, limit: usize) -> Option<SharedString> {
    let text = arg.to_str()?;
    (!text.trim().is_empty() && text.chars().count() <= limit && !text.contains(char::is_control))
        .then(|| text.into())
}

fn parse(args: &[OsString]) -> Option<(u32, Osd)> {
    let [dpi, tone, level, title, status] = args else {
        return None;
    };
    Some((
        number(dpi, 96..=384)? as u32,
        Osd {
            tone: number(tone, 0..=4)?,
            level: number(level, -1..=2)?,
            title: label(title, 32)?,
            value: label(status, 128)?,
        },
    ))
}

struct Offscreen(Rc<MinimalSoftwareWindow>);
impl Platform for Offscreen {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

fn draw(dpi: u32, data: Osd, mut output: impl Write) -> Result<(), Box<dyn Error>> {
    let px = |logical: u32| (logical * dpi + 48) / 96;
    let size = PhysicalSize::new(px(288), px(76));
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    platform::set_platform(Box::new(Offscreen(window.clone())))?;
    let overlay = Overlay::new()?;
    overlay.set_data(data);
    overlay.show()?;
    window.dispatch_event(WindowEvent::ScaleFactorChanged {
        scale_factor: dpi as f32 / 96.0,
    });
    window.set_size(size);
    platform::update_timers_and_animations();
    window.request_redraw();
    let mut pixels = SharedPixelBuffer::<PremultipliedRgbaColor>::new(size.width, size.height);
    if !window.draw_if_needed(|renderer| {
        renderer.render(pixels.make_mut_slice(), size.width as usize);
    }) {
        return Err("OSD frame unavailable".into());
    }
    overlay.hide()?;

    // UpdateLayeredWindow expects top-down premultiplied BGRA. The Slint
    // buffer already contains alpha-weighted channels, so just swap R and B.
    for p in pixels.make_mut_slice() {
        std::mem::swap(&mut p.red, &mut p.blue);
    }
    output.write_all(pixels.as_bytes())?;
    output.flush()?;
    Ok(())
}

pub(super) fn run(args: impl Iterator<Item = OsString>) -> Result<(), Box<dyn Error>> {
    #[cfg(windows)]
    mechrevo_control::native::kernel::check_token(false)?;
    let (dpi, data) = parse(&args.take(6).collect::<Vec<_>>()).ok_or("invalid OSD request")?;
    draw(dpi, data, io::stdout().lock())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renderer_accepts_only_one_bounded_frame_request() {
        let args = ["144", "3", "2", "键盘背光", "高亮"].map(OsString::from);
        let (dpi, card) = parse(&args).unwrap();
        assert_eq!((dpi, card.tone, card.level), (144, 3, 2));
        assert_eq!(
            (card.title.as_str(), card.value.as_str()),
            ("键盘背光", "高亮")
        );
        assert!(parse(&args[..4]).is_none());
        let mut extra = args.to_vec();
        extra.push("--allow-elevated".into());
        assert!(parse(&extra).is_none());
        for (i, bad) in [
            (0, "95"),
            (0, "385"),
            (0, "1.5"),
            (0, "+96"),
            (0, "096"),
            (1, "-1"),
            (1, "5"),
            (2, "-2"),
            (2, "3"),
            (2, "-0"),
            (3, ""),
            (4, " "),
            (4, "one\ntwo"),
        ] {
            let mut invalid = args.clone();
            invalid[i] = bad.into();
            assert!(parse(&invalid).is_none(), "argument {i} accepted {bad:?}");
        }
        for (i, len) in [(3, 33), (4, 129)] {
            let mut invalid = args.clone();
            invalid[i] = "字".repeat(len).into();
            assert!(parse(&invalid).is_none());
        }
        assert!(parse(&["96", "0", "-1", "触摸板", "状态未知"].map(OsString::from)).is_some());
        assert!(parse(&["384", "4", "0", "键盘背光", "已关闭"].map(OsString::from)).is_some());
    }

    // Each child has its own Slint platform. Use a fresh thread for the same
    // isolation in tests, including when the dashboard test runs concurrently.
    fn frame(dpi: u32, level: i32) -> Vec<u8> {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let data = Osd {
                title: "键盘背光".into(),
                value: "高亮".into(),
                level,
                tone: 3,
            };
            draw(dpi, data, &mut bytes).unwrap();
            bytes
        })
        .join()
        .unwrap()
    }

    #[test]
    fn software_osd_uses_scaled_premultiplied_bgra_with_transparent_corners() {
        for (dpi, w, h) in [
            (96, 288, 76),
            (120, 360, 95),
            (132, 396, 105), // 104.5 physical pixels high, rounded up
            (144, 432, 114),
            (168, 504, 133),
            (192, 576, 152),
            (384, 1152, 304),
        ] {
            let bytes = frame(dpi, 2);
            assert_eq!(bytes.len(), w * h * 4);
            let pixels = bytes.as_chunks::<4>().0;
            for corner in [0, w - 1, w * (h - 1), w * h - 1] {
                assert_eq!(pixels[corner], [0; 4]);
            }
            assert!(pixels.iter().all(|[b, g, r, a]| b <= a && g <= a && r <= a));
            assert!(pixels.iter().filter(|p| (1..255).contains(&p[3])).count() > w * h / 2);
            // A teal highlight confirms that red and blue are in DIB order.
            assert!(
                pixels
                    .iter()
                    .any(|&[b, g, r, a]| a > 220 && g > 175 && b > 140 && r < 125)
            );
        }
        for (level, lit) in [(0, 0), (1, 2), (2, 3)] {
            let bytes = frame(96, level);
            for i in 0..3 {
                let center = 4 * (288 * 38 + 201 + 27 * i);
                assert_eq!(bytes[center + 1] > 160, i < lit, "level {level}, bar {i}");
            }
        }
        assert!(
            frame(96, -1) != frame(96, 0),
            "unknown level must hide the bars"
        );
    }
}
