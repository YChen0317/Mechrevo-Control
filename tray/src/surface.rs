//! CPU-only OSD compositing. A DIB contains a grayscale glyph mask on entry
//! and premultiplied BGRA on return. There are no GDI objects per shape.
pub const SKY: u32 = 0x38bdf8;
pub const AMBER: u32 = 0xf59e0b;
pub const GRAY: u32 = 0x6e809b;
pub const EMERALD: u32 = 0x10b981;
pub const INDIGO: u32 = 0x818cf8;
pub const BACKGROUND: u32 = 0x0e131d;
pub const WIDTH: i32 = 288;
pub const HEIGHT: i32 = 76;

pub fn argb(rgb: u32, a: u32) -> u32 {
    let channel = |shift: u32| (((rgb >> shift) & 255) * a + 127) / 255;
    (a << 24) | (channel(16) << 16) | (channel(8) << 8) | channel(0)
}
pub fn composite(rgb: u32, coverage: u32) -> u32 {
    argb(rgb, coverage) + argb(BACKGROUND, (255 - coverage) * 240 / 255)
}

// Positive distance inside the rounded rectangle, measured at the pixel centre.
fn inside(x: f32, y: f32, w: f32, h: f32, radius: f32) -> f32 {
    let dx = x.min(w - x);
    let dy = y.min(h - y);
    if dx >= radius || dy >= radius {
        return dx.min(dy);
    }
    radius - ((radius - dx).powi(2) + (radius - dy).powi(2)).sqrt()
}
pub fn shade(pixels: &mut [u32], width: i32, dpi: i32, accent: u32, level: Option<u8>) {
    let scale = dpi as f32 / 96.;
    let alpha = |d: f32| ((d * scale + 0.5).clamp(0., 1.) * 255.).round() as u32;
    for (i, pixel) in pixels.iter_mut().enumerate() {
        let x = (i as i32 % width) as f32 / scale + 0.5 / scale;
        let y = (i as i32 / width) as f32 / scale + 0.5 / scale;
        let edge = inside(x, y, WIDTH as f32, HEIGHT as f32, 16.);
        *pixel = if edge < 1.5 {
            let border = alpha(edge) - alpha(edge - 1.);
            argb(0x31405a, border) + argb(BACKGROUND, alpha(edge - 1.) * 240 / 255)
        } else if y < 2.5 && (16.0..272.).contains(&x) {
            composite(0x94a3b8, alpha(2. - y) / 6)
        } else if x < 20. {
            composite(accent, alpha(inside(x - 13., y - 18., 4., 40., 2.)))
        } else if let Some(level) = level
            && (198.0..271.).contains(&x)
            && (44.0..52.).contains(&y)
        {
            let n = ((x - 198.) / 25.).floor() as u8;
            let coverage = alpha(inside(x - 199. - f32::from(n) * 25., y - 45., 20., 6., 3.));
            composite(
                if level > 0 && n <= level {
                    accent
                } else {
                    0x31405a
                },
                coverage,
            )
        } else {
            composite(if y < 32. { 0x94a3b8 } else { 0xf1f5f9 }, *pixel & 255)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frame_blends_cleanly_at_common_dpi_values() {
        for dpi in [96, 120, 144, 168, 192, 240, 288, 384] {
            let w = WIDTH * dpi / 96;
            let mut pixels = vec![0; (w * HEIGHT * dpi / 96) as usize];
            shade(&mut pixels, w, dpi, EMERALD, Some(2));
            assert_eq!(pixels[0], 0);
            assert_eq!(pixels[144 * (dpi as usize) / 96], 0xff31405a);
            assert!(pixels.contains(&argb(BACKGROUND, 240)));
            assert!(pixels.contains(&0xff10b981));
            assert!(pixels.iter().any(|p| (1..239).contains(&(p >> 24))));
            for color in pixels {
                let [b, g, r, a] = color.to_le_bytes();
                assert!(r <= a && g <= a && b <= a);
            }
        }
    }
    #[test]
    fn three_rounded_segments_and_accent_match_the_confirmed_level() {
        for (level, accent) in [GRAY, SKY, EMERALD].into_iter().enumerate() {
            let mut pixels = vec![0; (WIDTH * HEIGHT) as usize];
            shade(&mut pixels, WIDTH, 96, accent, Some(level as u8));
            let at = |x, y| pixels[(y * WIDTH + x) as usize];
            assert_eq!(at(13, 25), argb(accent, 255));
            assert_ne!(at(13, 18), argb(accent, 255));
            for n in 0..3 {
                let x = 199 + n * 25;
                let expected = if n < [0, 2, 3][level] {
                    accent
                } else {
                    0x31405a
                };
                assert_eq!(at(x + 10, 48), argb(expected, 255));
                assert_ne!(at(x, 45), argb(expected, 255));
            }
        }
    }
}
