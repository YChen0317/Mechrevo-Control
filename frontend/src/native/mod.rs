mod audio;
pub mod display;
pub mod kernel;
mod monitor;
pub mod pipe;
pub mod radio;
pub mod shell;
pub mod window;

use crate::{
    entry::Options,
    protocol::Result,
    session::{Command, Session, Switch},
};
use std::{marker::PhantomData, rc::Rc};
use windows::Win32::System::WinRT::*;

pub struct Apartment(PhantomData<Rc<()>>);
impl Apartment {
    pub fn enter(ui: bool) -> Result<Self> {
        unsafe {
            RoInitialize(if ui {
                RO_INIT_SINGLETHREADED
            } else {
                RO_INIT_MULTITHREADED
            })
        }
        .map_err(kernel::err)?;
        Ok(Self(PhantomData))
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}

pub fn read_session(opt: &Options, details: bool, stop: &kernel::Event) -> Result<Session> {
    let _apartment = Apartment::enter(false)?;
    let mut session = Session::default();
    if opt.demo {
        return Err("演示通道不访问本机".into());
    }
    display::read(&mut session);
    audio::read(&mut session);
    session.brightness = monitor::read();
    if stop.wait(0) {
        return Err("已退出".into());
    }
    session.camera = monitor::camera();
    radio::read(&mut session, details, &|| !stop.wait(0));
    session.startup = shell::startup();
    session.tray = kernel::ready(opt);
    session.win_locked = kernel::win_key(opt);
    Ok(session)
}
pub fn write_session(
    opt: &Options,
    cmd: Command,
    expected: &Session,
    consent: Option<radio::Consent>,
    stop: &kernel::Event,
    valid: &dyn Fn() -> bool,
) -> Result<Command> {
    if opt.isolated() || stop.wait(0) || !valid() {
        return Err("请求已取消或当前为只读模式".into());
    }
    let _apartment = Apartment::enter(false)?;
    match cmd {
        Command::Brightness(v) => {
            return monitor::set(v, expected.brightness, valid).map(Command::Brightness);
        }
        Command::Display(hz, auto) => {
            if auto.is_some() && (opt.window_only || kernel::ready(opt)) {
                return Err("刷新率已由托盘管理".into());
            }
            display::set(hz, expected, auto, valid)
        }
        Command::Set(kind @ (Switch::Wifi | Switch::Bluetooth), v) => radio::set(
            kind,
            v,
            expected.toggled(kind),
            consent.ok_or("缺少无线电访问许可")?,
            valid,
        ),
        Command::Set(Switch::WinKey, v) => {
            if kernel::win_key(opt) != Some(!v) || !valid() {
                return Err("托盘或 Win 键状态已改变".into());
            }
            kernel::request_key(opt, v, stop)
        }
        Command::Set(Switch::Startup, v) => shell::set_startup(v, expected.startup, valid),
        Command::Volume(_) | Command::Set(Switch::Speaker | Switch::Mic, _) => {
            audio::set(cmd, expected, valid)
        }
    }?;
    Ok(cmd)
}
