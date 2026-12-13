use crate::protocol::{Control, Device, Intent, Mode};
use crate::session::Display;
use crate::win::{Handle, Hwnd, Point, wide};
use std::ptr::null;

#[link(name = "user32")]
unsafe extern "system" {
    fn CreatePopupMenu() -> Handle;
    fn DestroyMenu(menu: Handle) -> i32;
    fn AppendMenuW(menu: Handle, flags: u32, id: usize, text: *const u16) -> i32;
    fn ModifyMenuW(menu: Handle, item: u32, flags: u32, id: usize, text: *const u16) -> i32;
    fn SetMenuDefaultItem(menu: Handle, id: u32, position: i32) -> i32;
    fn TrackPopupMenu(
        menu: Handle,
        flags: u32,
        x: i32,
        y: i32,
        reserved: i32,
        hwnd: Hwnd,
        rect: *const crate::win::Rect,
    ) -> u32;
    fn GetCursorPos(pos: *mut Point) -> i32;
    fn SetForegroundWindow(hwnd: Hwnd) -> i32;
}

pub enum Choice {
    Open,
    Control(Intent),
    Rate(u32),
    Lock(bool),
    Osd,
    Exit,
}
const FIRST_HZ: usize = 100;
const OPEN: u32 = 1;
const CURRENT: u32 = 2;
const BALANCED: u32 = 3;
const PERFORMANCE: u32 = 4;
const SMART: u32 = 5;
const DAILY: u32 = 6;
const LOCK: u32 = 7;
const OSD: u32 = 8;
const EXIT: u32 = 9;
fn flags(checked: bool, enabled: bool) -> u32 {
    (if checked { 8 } else { 0 }) | (if enabled { 0 } else { 1 })
}
struct Menu(Handle);
impl Menu {
    fn new() -> Option<Self> {
        let h = unsafe { CreatePopupMenu() };
        (!h.is_null()).then(|| Self(h))
    }
    fn item(&self, id: usize, title: &str, flags: u32) -> bool {
        unsafe { AppendMenuW(self.0, flags, id, wide(title).as_ptr()) != 0 }
    }
    fn separator(&self) {
        unsafe {
            AppendMenuW(self.0, 0x800, 0, null());
        }
    }
    fn change(&self, id: u32, title: &str, flags: u32) -> bool {
        unsafe { ModifyMenuW(self.0, id, flags, id as usize, wide(title).as_ptr()) != 0 }
    }
}
impl Drop for Menu {
    fn drop(&mut self) {
        unsafe {
            DestroyMenu(self.0);
        }
    }
}

pub struct Popup {
    root: Menu,
    display: Display,
    read_only: bool,
    presented: Device,
    locked: bool,
}
impl Popup {
    pub fn new(read_only: bool, locked: bool, osd: bool) -> Option<Self> {
        let root = Menu::new()?;
        if read_only {
            root.item(OPEN as usize, "打开主窗口（只读观察模式下禁用）", 1);
        } else {
            root.item(OPEN as usize, "打开主窗口", 0);
            unsafe {
                SetMenuDefaultItem(root.0, OPEN, 0);
            }
        }
        root.item(CURRENT as usize, "当前档位：未知", 1);
        root.separator();
        root.item(BALANCED as usize, "平衡模式", 1);
        root.item(PERFORMANCE as usize, "性能模式", 1);
        root.separator();
        root.item(SMART as usize, "智能选档（Smart）", 1);
        root.item(DAILY as usize, "日用流畅（Daily Smooth）", 1);
        root.separator();
        let display = Display::read();
        let rates = Menu::new()?;
        for (i, &hz) in display.rates.iter().enumerate() {
            let current = display.current == Some(hz);
            rates.item(
                FIRST_HZ + i,
                &format!("{hz} Hz"),
                flags(current, !read_only && !current),
            );
        }
        if root.item(
            rates.0 as usize,
            "屏幕刷新率",
            0x10 | flags(false, !read_only && !display.rates.is_empty()),
        ) {
            // DestroyMenu on the root recursively owns attached submenus.
            std::mem::forget(rates);
        }
        root.item(LOCK as usize, "Win 键锁", flags(locked, !read_only));
        root.separator();
        root.item(OSD as usize, "启用本应用 OSD 提示", flags(osd, true));
        root.separator();
        root.item(EXIT as usize, "退出", 0);
        Some(Self {
            root,
            display,
            read_only,
            presented: Device::default(),
            locked,
        })
    }

    pub fn session(&mut self, locked: bool, osd: bool) {
        if self
            .root
            .change(LOCK, "Win 键锁", flags(locked, !self.read_only))
        {
            self.locked = locked;
        }
        self.root
            .change(OSD, "启用本应用 OSD 提示", flags(osd, true));
    }

    pub fn update(&mut self, d: &Device, busy: bool) {
        let mode = mode_label(d);
        let title = if busy {
            format!("当前档位：{mode}（处理中）")
        } else {
            format!("当前档位：{mode}")
        };
        let mut shown = self.root.change(CURRENT, &title, 1);
        let can = |c| !self.read_only && !busy && d.permits(c);
        for (id, m, title) in [
            (BALANCED, Mode::Balanced, "平衡模式"),
            (PERFORMANCE, Mode::Performance, "性能模式"),
        ] {
            shown &= self.root.change(
                id,
                title,
                flags(d.display_mode() == Some(m), can(Control::Mode(m))),
            );
        }
        let smart = d.smart == Some(true);
        let daily = d.daily == Some(true);
        shown &= self.root.change(
            SMART,
            "智能选档（Smart）",
            flags(smart, can(Control::Smart(!smart))),
        );
        shown &= self.root.change(
            DAILY,
            "日用流畅（Daily Smooth）",
            flags(daily, can(Control::Daily(!daily))),
        );
        self.presented = if busy || !shown {
            Device::default()
        } else {
            d.clone()
        };
    }
    pub fn handle(&self) -> Handle {
        self.root.0
    }
    pub fn choice(&self, id: u32) -> Option<Choice> {
        if self.read_only && !matches!(id, OSD | EXIT) {
            return None;
        }
        let d = &self.presented;
        Some(match id {
            OPEN => Choice::Open,
            BALANCED => Choice::Control(d.intent(Control::Mode(Mode::Balanced))?),
            PERFORMANCE => Choice::Control(d.intent(Control::Mode(Mode::Performance))?),
            SMART => Choice::Control(d.intent(Control::Smart(!d.smart?))?),
            DAILY => Choice::Control(d.intent(Control::Daily(!d.daily?))?),
            LOCK => Choice::Lock(!self.locked),
            OSD => Choice::Osd,
            EXIT => Choice::Exit,
            _ => Choice::Rate(
                *self
                    .display
                    .rates
                    .get((id as usize).checked_sub(FIRST_HZ)?)?,
            ),
        })
    }
}
pub fn mode_label(d: &Device) -> String {
    let mode = d.display_mode().map_or("未知", Mode::label);
    if d.online() {
        mode.into()
    } else if d.stale() {
        format!("{mode}（服务离线，数据已过期）")
    } else {
        "服务离线".into()
    }
}

pub fn track(hwnd: Hwnd, menu: Handle) -> u32 {
    let mut p = Point::default();
    unsafe {
        if GetCursorPos(&mut p) == 0 {
            return 0;
        }
        SetForegroundWindow(hwnd);
        let id = TrackPopupMenu(menu, 0x182, p.x, p.y, 0, hwnd, null());
        if crate::win::PostMessageW(hwnd, 0, 0, 0) == 0 {
            // If the focus workaround cannot be queued, restore focus directly.
            SetForegroundWindow(hwnd);
        }
        id
    }
}
