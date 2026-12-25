//! CPU rasterisation. Keep missing samples as gaps, never introduce a zero.
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::collections::VecDeque;

#[derive(Default, Clone, PartialEq)]
pub struct History(VecDeque<Option<f32>>);
impl History {
    pub fn push(&mut self, watts: Option<f64>) {
        if self.0.len() == 60 {
            self.0.pop_front();
        }
        self.0.push_back(
            watts
                .filter(|w| w.is_finite() && (0.0..=10000.).contains(w))
                .map(|w| w as f32),
        );
    }
    pub fn range(&self) -> Option<(usize, f32, f32)> {
        let mut values = self.0.iter().flatten().copied();
        let first = values.next()?;
        Some(values.fold((1, first, first), |(n, lo, hi), v| {
            (n + 1, lo.min(v), hi.max(v))
        }))
    }
    pub fn scale(&self) -> f32 {
        self.range()
            .map_or(34., |(_, _, hi)| 34f32.max((hi * 1.15).ceil()))
    }
    pub fn y(&self, value: f32) -> f32 {
        0.92 - value / self.scale() * 0.82
    }
    pub fn image(&self, performance: bool, light: bool) -> Image {
        Image::from_rgba8_premultiplied(self.pixels(688, 164, performance, light))
    }
    pub fn pixels(
        &self,
        width: u32,
        height: u32,
        performance: bool,
        light: bool,
    ) -> SharedPixelBuffer<Rgba8Pixel> {
        let w = width.clamp(32, 4096);
        let h = height.clamp(32, 2048);
        let mut buf = SharedPixelBuffer::new(w, h);
        let pixels = buf.make_mut_bytes();
        let rgb = match (performance, light) {
            (false, false) => [56, 189, 248],
            (false, true) => [2, 132, 199],
            (true, false) => [245, 158, 11],
            (true, true) => [217, 119, 6],
        };
        let mut blend = |x: i32, y: i32, color: [u8; 3], opacity: f32| {
            if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
                return;
            }
            let i = 4 * (y as usize * w as usize + x as usize);
            let a = opacity.clamp(0., 1.);
            for (j, c) in color.into_iter().chain([255]).enumerate() {
                pixels[i + j] = (pixels[i + j] as f32 * (1. - a) + c as f32 * a).round() as u8;
            }
        };
        for value in [30., 17.] {
            let y = self.y(value) * h as f32;
            let base = if light {
                [71, 85, 105]
            } else {
                [148, 163, 184]
            };
            for x in 0..w as i32 {
                if x % 16 < 8 {
                    blend(x, y as i32, base, 0.23 * (1. - y.fract()));
                    blend(x, y as i32 + 1, base, 0.23 * y.fract());
                }
            }
        }
        let n = self.0.len();
        if n == 0 {
            return buf;
        }
        let x_last = w as f32 - 12.;
        let step = (x_last - 4.) / (n.saturating_sub(1).max(1) as f32);
        let mut prev: Option<f32> = None;
        let scale = self.scale();
        let ordinate = |v: f32| (0.92 - v / scale * 0.82) * h as f32;
        // Monotone cubic interpolation: bounded between samples, including abrupt plateaus.
        let slope = |a: f32, b: f32| {
            if a * b <= 0. {
                0.
            } else {
                2. * a * b / (a + b)
            }
        };
        let mut curve = vec![None; w as usize];
        for (x, point) in curve
            .iter_mut()
            .enumerate()
            .take(x_last as usize + 1)
            .skip(4)
        {
            let t = (x as f32 - 4.) / step;
            let i = (t.floor() as usize).min(n.saturating_sub(2));
            let Some(a) = self.0[i] else { continue };
            let Some(b) = self.0.get(i + 1).copied().flatten() else {
                continue;
            };
            let p = self
                .0
                .get(i.wrapping_sub(1))
                .copied()
                .flatten()
                .unwrap_or(a);
            let q = self.0.get(i + 2).copied().flatten().unwrap_or(b);
            let u = (t - i as f32).clamp(0., 1.);
            let power = a
                + (b - a) * u * u * (3. - 2. * u)
                + u * (1. - u) * ((1. - u) * slope(a - p, b - a) - u * slope(b - a, q - b));
            let y = ordinate(power);
            *point = Some(y);
            for yi in y.ceil() as i32..h as i32 {
                let amt = 1. - (yi as f32 - y) / (h as f32 - y).max(1.);
                blend(x as i32, yi, rgb, 0.02 + 0.32 * amt);
            }
        }
        for (x, &y) in curve.iter().enumerate() {
            if let Some(y) = y {
                let a = prev.unwrap_or(y);
                let dy = y - a;
                let min = y.min(a).floor() as i32 - 3;
                let max = y.max(a).ceil() as i32 + 3;
                // Distance to a one-pixel segment keeps the line weight even at steep slopes.
                for xi in x as i32 - 3..=x as i32 + 2 {
                    for yi in min..=max {
                        let dx = xi as f32 - x as f32 + 1.;
                        let t = ((dx + (yi as f32 - a) * dy) / (1. + dy * dy)).clamp(0., 1.);
                        let d = (dx - t).hypot(yi as f32 - a - t * dy);
                        blend(xi, yi, rgb, (2.2 - d).clamp(0., 1.) * 0.84);
                    }
                }
            }
            prev = y;
        }
        for (i, val) in self.0.iter().enumerate() {
            let Some(v) = val else { continue };
            let last = i == n - 1;
            if !last && (i > 0 && self.0[i - 1].is_some() || self.0[i + 1].is_some()) {
                continue;
            }
            let cx = if last { x_last } else { 4. + step * i as f32 };
            let cy = ordinate(*v);
            for y in cy as i32 - 12..=cy as i32 + 12 {
                for x in cx as i32 - 12..=cx as i32 + 12 {
                    let d = (x as f32 - cx).hypot(y as f32 - cy);
                    if last && d < 12. {
                        blend(x, y, rgb, (1. - d / 12.) * 0.46)
                    }
                    blend(x, y, rgb, if last { 6. - d } else { 2.5 - d });
                }
            }
        }
        buf
    }
}
