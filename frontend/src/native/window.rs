use slint::{
    Window,
    winit_030::{
        WinitWindowAccessor,
        winit::raw_window_handle::{HasWindowHandle, RawWindowHandle},
    },
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Dwm::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, PCWSTR, w},
};

fn hwnd(window: &Window) -> Option<HWND> {
    window
        .with_winit_window(|w| match w.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(raw) => Some(HWND(raw.hwnd.get() as *mut _)),
            _ => None,
        })
        .flatten()
}
fn icon() -> Option<HICON> {
    let module = unsafe { GetModuleHandleW(None) }.ok()?;
    unsafe {
        LoadIconW(
            Some(HINSTANCE(module.0)),
            PCWSTR(std::ptr::without_provenance(1)),
        )
    }
    .ok()
}
fn color(rgb: u32) -> u32 {
    (rgb >> 16) | (rgb & 0xff00) | ((rgb & 0xff) << 16)
}
pub fn style(window: &Window, light: bool) -> bool {
    let Some(h) = hwnd(window) else { return false };
    unsafe {
        for (attr, value) in [
            (DWMWA_USE_IMMERSIVE_DARK_MODE, u32::from(!light)),
            (DWMWA_WINDOW_CORNER_PREFERENCE, 2u32),
            (
                DWMWA_CAPTION_COLOR,
                color(if light { 0xf3f5f8 } else { 0x1d2026 }),
            ),
            (
                DWMWA_BORDER_COLOR,
                color(if light { 0xdfe3e9 } else { 0x3b4049 }),
            ),
        ] {
            // Older Windows builds may not implement individual preferences.
            let _ = DwmSetWindowAttribute(h, attr, (&raw const value).cast(), 4);
        }
        if let Some(icon) = icon() {
            for which in [ICON_BIG, ICON_SMALL] {
                SendMessageW(
                    h,
                    WM_SETICON,
                    Some(WPARAM(which as usize)),
                    Some(LPARAM(icon.0 as isize)),
                );
            }
        }
        IsWindowVisible(h).as_bool()
    }
}
pub fn alert(msg: &str) {
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(msg),
            w!("机械革命控制台"),
            MB_ICONWARNING | MB_OK,
        );
    }
}
const CALLBACK: u32 = WM_APP + 0x317;
fn data(h: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: h,
        uID: 317,
        ..Default::default()
    }
}
fn remove(h: HWND) {
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &data(h));
        let _ = RemoveWindowSubclass(h, Some(tray_proc), 317);
    }
}
fn show(h: HWND) -> bool {
    remove(h);
    unsafe {
        let _ = ShowWindow(h, SW_RESTORE);
        let _ = SetForegroundWindow(h);
        IsWindowVisible(h).as_bool()
    }
}
unsafe extern "system" fn tray_proc(
    h: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if msg == CALLBACK {
        match l.0 as u32 {
            WM_LBUTTONUP => {
                show(h);
            }
            WM_RBUTTONUP => {
                remove(h);
                let _ = slint::quit_event_loop();
            }
            _ => (),
        }
        return LRESULT(0);
    }
    if msg == WM_NCDESTROY {
        remove(h)
    }
    unsafe { DefSubclassProc(h, msg, w, l) }
}
pub fn activate(window: &Window) -> bool {
    window.set_minimized(false);
    hwnd(window).is_some_and(show)
}
/// Only explicit standalone opt-in can keep a window alive. A failed icon
/// registration must never leave an unreachable process behind.
pub fn park(window: &Window) -> bool {
    let (Some(h), Some(icon)) = (hwnd(window), icon()) else {
        return false;
    };
    let mut nid = data(h);
    nid.hIcon = icon;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = CALLBACK;
    for (dst, src) in nid
        .szTip
        .iter_mut()
        .zip("机械革命控制台 · 左键显示，右键退出".encode_utf16())
    {
        *dst = src
    }
    unsafe {
        if !SetWindowSubclass(h, Some(tray_proc), 317, 0).as_bool() {
            return false;
        }
        if !Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
            let _ = RemoveWindowSubclass(h, Some(tray_proc), 317);
            return false;
        }
        let _ = ShowWindow(h, SW_HIDE);
    }
    true
}
