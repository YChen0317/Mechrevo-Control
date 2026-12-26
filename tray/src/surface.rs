//! CPU-only OSD compositing. A DIB contains a grayscale glyph mask on entry
//! and premultiplied BGRA on return. There are no GDI objects per shape.
pub const SKY: u32 = 0x38bdf8;
pub const AMBER: u32 = 0xf59e0b;
pub const GRAY: u32 = 0x6e809b;
pub const EMERALD: u32 = 0x10b981;
pub const INDIGO: u32 = 0x818cf8;

pub const WIDTH: i32 = 288;
pub const HEIGHT: i32 = 76;
pub const PAD_X: i32 = 24;
pub const PAD_TOP: i32 = 16;
pub const PAD_BOTTOM: i32 = 32;
pub const CANVAS_W: i32 = WIDTH + 2 * PAD_X;
pub const CANVAS_H: i32 = HEIGHT + PAD_TOP + PAD_BOTTOM;
pub const LEVEL_X: i32 = 200;
pub const STATUS_CENTER: i32 = 47;

struct Palette {
    background: u32,
    opacity: u32,
    border: u32,
    highlight: u32,
    title: u32,
    status: u32,
    shadow: f32,
}

const DARK: Palette = Palette {
    background: 0x0e131d,
    opacity: 240,
    border: 0x31405a,
    highlight: 23,
    title: 0x94a3b8,
    status: 0xf1f5f9,
    shadow: 115.,
};
const LIGHT: Palette = Palette {
    background: 0xf8fafc,
    opacity: 246,
    border: 0xcbd5e1,
    highlight: 224,
    title: 0x475569,
    status: 0x0f172a,
    shadow: 46.,
};

fn light_accent(accent: u32) -> u32 {
    match accent {
        SKY => 0x0284c7,
        AMBER => 0xd97706,
        EMERALD => 0x059669,
        INDIGO => 0x4f46e5,
        _ => 0x64748b,
    }
}

pub fn argb(rgb: u32, a: u32) -> u32 {
    let channel = |shift: u32| (((rgb >> shift) & 255) * a + 127) / 255;
    (a << 24) | (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

// Positive distance inside the rounded rectangle, measured at the pixel centre.
pub fn inside(x: f32, y: f32, w: f32, h: f32, radius: f32) -> f32 {
    let dx = x.min(w - x);
    let dy = y.min(h - y);
    if dx >= radius || dy >= radius {
        return dx.min(dy);
    }
    radius - ((radius - dx).powi(2) + (radius - dy).powi(2)).sqrt()
}

pub fn shade(
    pixels: &mut [u32],
    width: i32,
    dpi: i32,
    accent: u32,
    level: Option<u8>,
    light: bool,
) {
    let (p, accent) = if light {
        (LIGHT, light_accent(accent))
    } else {
        (DARK, accent)
    };
    let scale = dpi as f32 / 96.;
    let alpha = |d: f32| ((d * scale + 0.5).clamp(0., 1.) * 255.).round() as u32;
    let composite = |rgb, coverage| {
        argb(rgb, coverage) + argb(p.background, (255 - coverage) * p.opacity / 255)
    };
    for (i, pixel) in pixels.iter_mut().enumerate() {
        let x = ((i as i32 % width) as f32 + 0.5) / scale - PAD_X as f32;
        let y = ((i as i32 / width) as f32 + 0.5) / scale - PAD_TOP as f32;
        let card = |y| inside(x, y, WIDTH as f32, HEIGHT as f32, 16.);
        let edge = card(y);
        *pixel = if edge < 1.5 || y < 2.5 {
            // A second rounded rectangle, displaced eight pixels down. Its
            // quadratic falloff reaches zero at all four canvas edges.
            let outer = alpha(edge);
            let shadow = if outer < 255 {
                let t = ((PAD_X as f32 + card(y - 8.)) / PAD_BOTTOM as f32).clamp(0., 1.);
                (p.shadow * t * t).round() as u32 * (255 - outer) / 255
            } else {
                0
            };
            let inner = alpha(edge - 1.);
            let highlight = alpha(2. - y).min(inner) * p.highlight / 255;
            argb(0, shadow)
                + argb(p.border, outer - inner)
                + argb(0xffffff, highlight)
                + argb(p.background, (inner - highlight) * p.opacity / 255)
        } else if x < 21. {
            composite(accent, alpha(inside(x - 16., y - 18., 4., 40., 2.)))
        } else if let Some(level) = level
            && ((LEVEL_X - 1) as f32..(LEVEL_X + 71) as f32).contains(&x)
            && (y - STATUS_CENTER as f32).abs() <= 4.
        {
            let dx = x - LEVEL_X as f32;
            let n = ((dx + 1.) / 25.).floor() as u8;
            let coverage = alpha(inside(
                dx - f32::from(n) * 25.,
                y - (STATUS_CENTER - 3) as f32,
                20.,
                6.,
                3.,
            ));
            composite(if n <= level { accent } else { p.border }, coverage)
        } else {
            composite(if y < 32. { p.title } else { p.status }, *pixel & 255)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadow_decays_to_transparent_and_every_pixel_is_premultiplied() {
        for (light, p) in [(false, DARK), (true, LIGHT)] {
            for dpi in [96, 120, 144, 168, 192, 240, 288, 384] {
                let w = CANVAS_W * dpi / 96;
                let h = CANVAS_H * dpi / 96;
                let mut pixels = vec![0; (w * h) as usize];
                shade(&mut pixels, w, dpi, EMERALD, Some(2), light);
                let at = |y| pixels[(y * w + w / 2) as usize];
                let top = PAD_TOP * dpi / 96;
                let bottom = (PAD_TOP + HEIGHT) * dpi / 96;
                assert_eq!(at(top), argb(p.border, 255));
                assert_eq!(at(0), 0);
                assert_eq!(at(h - 1), 0);
                assert!(at(top - 1) > 0 && at(top - 1) < at(bottom));
                let mut previous = p.shadow as u32;
                for y in bottom..h {
                    let a = at(y) >> 24;
                    assert!(a <= previous && at(y) == argb(0, a));
                    previous = a;
                }
                assert!(pixels.contains(&argb(p.background, p.opacity)));
                assert!(pixels.contains(&argb(if light { 0x059669 } else { EMERALD }, 255)));
                for color in pixels {
                    let [b, g, r, a] = color.to_le_bytes();
                    assert!(r <= a && g <= a && b <= a);
                }
            }
        }
    }

    #[test]
    fn title_status_and_top_highlight_follow_the_theme() {
        for (light, p) in [(false, DARK), (true, LIGHT)] {
            let mut pixels = vec![0; (CANVAS_W * CANVAS_H) as usize];
            let index = |y| ((PAD_TOP + y) * CANVAS_W + PAD_X + 50) as usize;
            pixels[index(18)] = 255;
            pixels[index(47)] = 255;
            shade(&mut pixels, CANVAS_W, 96, INDIGO, None, light);
            assert_eq!(pixels[index(18)], argb(p.title, 255));
            assert_eq!(pixels[index(47)], argb(p.status, 255));
            assert_ne!(pixels[index(1)], pixels[index(2)]);
            assert_eq!(pixels[index(2)], argb(p.background, p.opacity));
        }
    }

    #[test]
    fn three_rounded_segments_and_accent_match_the_confirmed_level() {
        for light in [false, true] {
            for (level, accent) in [GRAY, SKY, EMERALD].into_iter().enumerate() {
                let mut pixels = vec![0; (CANVAS_W * CANVAS_H) as usize];
                shade(&mut pixels, CANVAS_W, 96, accent, Some(level as u8), light);
                let at = |x, y| pixels[((PAD_TOP + y) * CANVAS_W + PAD_X + x) as usize];
                let (p, accent) = if light {
                    (LIGHT, light_accent(accent))
                } else {
                    (DARK, accent)
                };
                assert_eq!(at(16, 25), argb(accent, 255));
                assert_ne!(at(16, 18), argb(accent, 255));
                assert_eq!(at(280, 47), argb(p.background, p.opacity));
                for n in 0..3 {
                    let x = 200 + n * 25;
                    let expected = if n as usize <= level {
                        accent
                    } else {
                        p.border
                    };
                    assert_eq!(at(x + 10, 47), argb(expected, 255));
                    assert_ne!(at(x, 44), argb(expected, 255));
                    assert_eq!(at(x + 22, 47), argb(p.background, p.opacity));
                }
            }
        }
    }
}
