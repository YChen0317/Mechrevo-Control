#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#[cfg(windows)]
mod live;
mod osd_renderer;
#[cfg(test)]
mod render_tests;
mod view;
use mechrevo_control::{entry::Options, prefs::Change, protocol::Result};
use slint::{ComponentHandle, Timer, TimerMode};
use std::{cell::RefCell, rc::Rc, time::Duration};
use view::View;

slint::slint! {
    #[edition = "1.19"]
    export { Ui, Action, Status, Metrics, Dock, OptionsView, Osd, Tile } from "../ui/state.slint";
    export { Dashboard } from "../ui/dashboard.slint";
    export { Overlay } from "../ui/osd.slint";
}
struct Controller {
    view: View,
    osd: Timer,
    #[cfg(windows)]
    live: live::Live,
}
impl Controller {
    fn toast(&self, app: &Dashboard, data: Osd) {
        if !self.view.opt.demo && !self.view.prefs.osd {
            return;
        }
        app.global::<Ui>().set_osd(data);
        let weak = app.as_weak();
        self.osd.start(
            TimerMode::SingleShot,
            Duration::from_millis(self.view.prefs.duration.into()),
            move || {
                if let Some(app) = weak.upgrade() {
                    app.global::<Ui>().set_osd(Osd::default())
                }
            },
        );
    }
    fn action(&mut self, app: &Dashboard, a: Action, n: i32) {
        let v = &mut self.view;
        if a == Action::Report && !v.opt.diagnostic {
            #[cfg(windows)]
            {
                v.report = mechrevo_control::native::shell::export(&v.report_text()).map_or_else(
                    |e| format!("导出失败 · {e}"),
                    |path| path.display().to_string(),
                );
            }
            #[cfg(not(windows))]
            {
                v.report = "请在 Windows 上导出报告。".into();
            }
            return;
        }
        if a == Action::Scene && v.opt.demo {
            v.select(n as usize);
            app.global::<Ui>().set_osd(Osd::default());
            return;
        }
        if a == Action::Hotkey && v.opt.demo {
            if let Some(key) = v.demo.hotkey(&mut v.device, n as usize) {
                self.toast(app, view::osd(&key));
            }
            return;
        }
        if let Some(c) = v.control(a) {
            if v.opt.demo {
                let result = v.demo.apply(&mut v.device, c);
                v.device.failed = result.is_err();
                v.device.feedback = result.err().unwrap_or_else(|| "设置已更新".into());
            } else {
                #[cfg(windows)]
                self.live.write(v, c);
            }
            return;
        }
        if let Some(cmd) = v.command(a) {
            if v.opt.demo {
                v.session.apply_confirmed(cmd);
            } else {
                #[cfg(windows)]
                self.live.command(v, cmd);
            }
            return;
        }
        let p = &v.prefs;
        let change = match a {
            Action::Theme => Some(Change::Light(!p.light)),
            Action::Frequency => Some(Change::Frequency(!p.frequency)),
            Action::Duration if matches!(n, 1200 | 1800 | 2500) => Some(Change::Duration(n as u32)),
            Action::Osd => Some(Change::Osd(!p.osd)),
            Action::CloseTray if !v.opt.hosted(v.session.tray) && !v.opt.isolated() => {
                Some(Change::Close(!p.close_to_tray))
            }
            Action::AutoHz if v.enable() => Some(Change::AutoHz(!p.auto_hz)),
            _ => None,
        };
        if let Some(change) = change {
            if a != Action::Theme && !v.enable() {
                return;
            }
            if v.opt.isolated() || !v.enable() {
                v.prefs.local(change)
            } else {
                #[cfg(windows)]
                self.live.preference(v, change);
            }
            if !v.prefs.osd {
                app.global::<Ui>().set_osd(Osd::default());
            }
            #[cfg(windows)]
            if a == Action::Theme {
                mechrevo_control::native::window::style(app.window(), v.prefs.light);
            }
            return;
        }
        if v.opt.demo {
            if a == Action::Refresh {
                if v.device.online() && v.device.failed {
                    v.device.failed = false;
                    v.device.feedback.clear();
                }
                v.demo.advance(&mut v.device, &mut v.history);
            }
            if a == Action::SessionRefresh {
                v.message = "演示数据已刷新".into();
            }
            #[cfg(windows)]
            return;
        }
        #[cfg(windows)]
        self.live.other(v, a);
    }
}
fn run() -> Result<()> {
    let options = Options::parse(std::env::args().skip(1))?;
    #[cfg(windows)]
    let (instance, _apartment) = {
        use mechrevo_control::native::{self, kernel};
        kernel::check_token(options.diagnostic)?;
        let Some(instance) = kernel::Instance::claim(&options)? else {
            kernel::Instance::opened(&options);
            return Ok(());
        };
        (instance, native::Apartment::enter(true)?)
    };
    #[cfg(not(windows))]
    if !options.demo {
        return Err("Live control requires Windows. Use --demo.".into());
    }
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .renderer_name("software".into())
        .select()
        .map_err(|e| e.to_string())?;
    let app = Dashboard::new().map_err(|e| e.to_string())?;
    let ui = app.global::<Ui>();
    let demo = options.demo;
    let controller = Rc::new(RefCell::new(Controller {
        view: View::new(options),
        osd: Timer::default(),
        #[cfg(windows)]
        live: live::Live::new(&app, instance)?,
    }));
    #[cfg(windows)]
    live::install(&app, &controller)?;
    controller.borrow_mut().view.init(&app);
    let weak = app.as_weak();
    let actions = controller.clone();
    ui.on_action(move |action, value| {
        if let Some(app) = weak.upgrade() {
            let mut owner = actions.borrow_mut();
            owner.action(&app, action, value);
            owner.view.render(&app);
        }
    });
    let timer = Timer::default();
    let weak = app.as_weak();
    let state = controller.clone();
    timer.start(TimerMode::Repeated, Duration::from_secs(2), move || {
        if let Some(app) = weak.upgrade() {
            let mut owner = state.borrow_mut();
            if demo {
                let v = &mut owner.view;
                v.demo.advance(&mut v.device, &mut v.history);
                v.render(&app);
            } else {
                #[cfg(windows)]
                owner.tick();
            }
        }
    });
    app.show().map_err(|e| e.to_string())?;
    #[cfg(windows)]
    let _ready = live::wait_for_hwnd(&app, &controller);
    let result = slint::run_event_loop().map_err(|e| e.to_string());
    #[cfg(windows)]
    controller.borrow().live.stop();
    result
}
fn main() {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|arg| arg == "--render-osd") {
        if osd_renderer::run(args).is_err() {
            std::process::exit(1);
        }
        return;
    }
    if let Err(msg) = run() {
        #[cfg(windows)]
        mechrevo_control::native::window::alert(&msg);
        #[cfg(not(windows))]
        eprintln!("{msg}");
        std::process::exit(1)
    }
}
