//! Top-down 32-bit DIBs. Pixels are premultiplied BGRA on little-endian Windows.
use crate::win::{Handle, Rect, layout, wide};
use std::ptr::null_mut;

#[repr(C)]
#[derive(Default)]
struct BitmapInfo {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bits: u16,
    compression: u32,
    image: u32,
    x: i32,
    y: i32,
    used: u32,
    important: u32,
    color: u32,
}
layout!(
    BitmapInfo,
    44,
    4,
    size = 0,
    width = 4,
    height = 8,
    planes = 12,
    bits = 14,
    compression = 16,
    color = 40
);
#[repr(C)]
struct IconInfo {
    icon: i32,
    x: u32,
    y: u32,
    mask: Handle,
    color: Handle,
}
layout!(
    IconInfo,
    32,
    8,
    icon = 0,
    x = 4,
    y = 8,
    mask = 16,
    color = 24
);

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateDIBSection(
        dc: Handle,
        info: *const BitmapInfo,
        usage: u32,
        bits: *mut Handle,
        section: Handle,
        offset: u32,
    ) -> Handle;
    fn CreateCompatibleDC(dc: Handle) -> Handle;
    fn DeleteDC(dc: Handle) -> i32;
    fn SelectObject(dc: Handle, obj: Handle) -> Handle;
    fn DeleteObject(obj: Handle) -> i32;
    fn CreateBitmap(w: i32, h: i32, planes: u32, bits: u32, data: *const u8) -> Handle;
    fn CreateFontW(
        height: i32,
        width: i32,
        esc: i32,
        angle: i32,
        weight: i32,
        italic: u32,
        under: u32,
        strike: u32,
        charset: u32,
        out: u32,
        clip: u32,
        quality: u32,
        pitch: u32,
        face: *const u16,
    ) -> Handle;
    fn SetBkMode(dc: Handle, mode: i32) -> i32;
    fn SetTextColor(dc: Handle, rgb: u32) -> u32;
    fn GdiFlush() -> i32;
}
#[link(name = "user32")]
unsafe extern "system" {
    fn CreateIconIndirect(info: *const IconInfo) -> Handle;
    fn DestroyIcon(icon: Handle) -> i32;
    fn DrawTextW(dc: Handle, text: *const u16, count: i32, rect: *mut Rect, flags: u32) -> i32;
}
struct Object(Handle);
impl Drop for Object {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                DeleteObject(self.0);
            }
        }
    }
}
struct Dc(Handle);
impl Dc {
    fn destroy(&mut self) -> bool {
        if !self.0.is_null() && unsafe { DeleteDC(self.0) } == 0 {
            return false;
        }
        self.0 = null_mut();
        true
    }
}
impl Drop for Dc {
    fn drop(&mut self) {
        self.destroy();
    }
}

pub struct Dib {
    dc: Dc,
    bitmap: Object,
    old: Handle,
    bits: *mut u32,
    len: usize,
}
impl Dib {
    pub fn new(w: i32, h: i32) -> Option<Self> {
        if !(1..=4096).contains(&w) || !(1..=4096).contains(&h) {
            return None;
        }
        unsafe {
            let dc = Dc(CreateCompatibleDC(null_mut()));
            if dc.0.is_null() {
                return None;
            }
            let info = BitmapInfo {
                size: 40,
                width: w,
                height: -h,
                planes: 1,
                bits: 32,
                ..Default::default()
            };
            let mut bits = null_mut();
            let bitmap = Object(CreateDIBSection(dc.0, &info, 0, &mut bits, null_mut(), 0));
            if bitmap.0.is_null() || bits.is_null() {
                return None;
            }
            // 32 bpp makes every row DWORD aligned, without any padding.
            // Initialize the allocation before Rust ever forms a pixel slice.
            let len = (w * h) as usize;
            std::ptr::write_bytes(bits.cast::<u32>(), 0, len);
            let old = SelectObject(dc.0, bitmap.0);
            if old.is_null() || old as isize == -1 {
                return None;
            }
            Some(Self {
                dc,
                bitmap,
                old,
                bits: bits.cast(),
                len,
            })
        }
    }
    pub fn dc(&self) -> Handle {
        self.dc.0
    }
    pub fn pixels(&mut self) -> &mut [u32] {
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, self.len)
        }
    }
    // Create an antialiased grayscale mask. Ordinary GDI text does not write
    // usable alpha, so the card compositor converts coverage to premultiplied pixels.
    pub fn text(&mut self, s: &str, height: i32, weight: i32, mut rect: Rect) -> Option<()> {
        let s = wide(s);
        unsafe {
            let mut font = Object(CreateFontW(
                -height,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                1,
                0,
                0,
                4,
                0,
                wide("Microsoft YaHei UI").as_ptr(),
            ));
            if font.0.is_null() {
                return None;
            }
            let dc = self.dc();
            let old = SelectObject(dc, font.0);
            if old.is_null() || old as isize == -1 {
                return None;
            }
            SetBkMode(dc, 1);
            SetTextColor(dc, 0xffffff);
            // DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS
            DrawTextW(dc, s.as_ptr(), -1, &mut rect, 0x8824);
            if SelectObject(dc, old) != font.0 {
                if !self.abort_dc() {
                    font.0 = null_mut();
                }
                return None;
            }
        }
        Some(())
    }
    // Never delete a potentially selected object. If even DeleteDC fails,
    // leave its objects to process teardown.
    fn abort_dc(&mut self) -> bool {
        self.old = null_mut();
        let destroyed = self.dc.destroy();
        if !destroyed {
            self.bitmap.0 = null_mut();
        }
        destroyed
    }
    fn deselect(&mut self) -> bool {
        if self.old.is_null() {
            return false;
        }
        if unsafe { SelectObject(self.dc.0, self.old) } != self.bitmap.0 {
            self.abort_dc();
            return false;
        }
        self.old = null_mut();
        true
    }
}
impl Drop for Dib {
    fn drop(&mut self) {
        self.deselect();
    }
}

pub fn argb(rgb: u32, a: u32) -> u32 {
    let channel = |shift: u32| (((rgb >> shift) & 255) * a + 127) / 255;
    (a << 24) | (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

fn badge(x: usize, y: usize, color: u32) -> u32 {
    // Supersample the circular edge and the four strokes of the M.
    let (mut circle, mut ink) = (0, 0);
    for dy in 0..4 {
        for dx in 0..4 {
            let px = (x * 8 + dx * 2 + 1) as i32 - 128;
            let py = (y * 8 + dy * 2 + 1) as i32 - 128;
            if px * px + py * py <= 124 * 124 {
                circle += 1;
                let u = px.abs();
                if ((48..=74).contains(&u) && (-55..=60).contains(&py))
                    || (u <= 66 && (-60..=23).contains(&py) && (py + u - 7).abs() <= 17)
                {
                    ink += 1;
                }
            }
        }
    }
    let channel = |shift: u32| ((circle - ink) * ((color >> shift) & 255) + ink * 255 + 8) / 16;
    (((circle * 255 + 8) / 16) << 24) | (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

pub const SKY: u32 = 0x219fea;
pub const AMBER: u32 = 0xee891d;
pub const GRAY: u32 = 0x788392;
pub struct Icon(Handle);
impl Icon {
    pub fn handle(&self) -> Handle {
        self.0
    }
    pub fn create(color: u32) -> Option<Self> {
        let mut dib = Dib::new(32, 32)?;
        for (i, pixel) in dib.pixels().iter_mut().enumerate() {
            *pixel = badge(i % 32, i / 32, color);
        }
        if !dib.deselect() {
            return None;
        }
        let mask = Object(unsafe { CreateBitmap(32, 32, 1, 1, [0u8; 128].as_ptr()) });
        if mask.0.is_null() {
            return None;
        }
        let info = IconInfo {
            icon: 1,
            x: 0,
            y: 0,
            mask: mask.0,
            color: dib.bitmap.0,
        };
        let h = unsafe { CreateIconIndirect(&info) };
        (!h.is_null()).then(|| Self(h))
    }
}
impl Drop for Icon {
    fn drop(&mut self) {
        unsafe {
            DestroyIcon(self.0);
        }
    }
}

#[cfg(test)]
pub(crate) static GDI_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn new_dib_is_initialized_before_its_first_read() {
        let _guard = GDI_TEST.lock().unwrap();
        for (w, h) in [(1, 1), (17, 7), (32, 32)] {
            let mut dib = Dib::new(w, h).unwrap();
            assert_eq!(dib.pixels(), vec![0; (w * h) as usize]);
            assert!(dib.deselect());
            assert!(!dib.deselect());
        }
        assert!(Dib::new(4097, 1).is_none());
        assert!(Dib::new(1, 0).is_none());
    }
    #[test]
    fn failed_bitmap_restore_retires_dc_and_prevents_icon_creation() {
        let _guard = GDI_TEST.lock().unwrap();
        let mut dib = Dib::new(8, 8).unwrap();
        // A bitmap still selected in another DC cannot be selected here.
        let other = Dib::new(8, 8).unwrap();
        dib.old = other.bitmap.0;
        assert!(!dib.deselect());
        assert!(dib.dc().is_null());
        assert!(!dib.deselect());
    }
    #[test]
    fn badge_edges_and_alpha() {
        assert_eq!(badge(0, 0, SKY), 0);
        assert_eq!(badge(16, 9, SKY), 0xff000000 | SKY);
        assert_eq!(badge(8, 16, GRAY), 0xffffffff);
        assert_eq!(argb(0xffffff, 128), 0x80808080);
        for i in 0..1024 {
            let [b, g, r, a] = badge(i % 32, i / 32, AMBER).to_le_bytes();
            assert!(b <= a && g <= a && r <= a)
        }
    }
}
