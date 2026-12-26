use super::*;
use mechrevo_control::{
    entry::Options,
    protocol::{Hotkey, KEYS},
};
use slint::{
    LogicalPosition, Model, PhysicalSize, Rgb8Pixel, SharedPixelBuffer,
    platform::{
        self, Key, Platform, PointerEventButton, WindowAdapter, WindowEvent,
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    },
};
use std::{io::Write, path::PathBuf, rc::Rc};
struct Headless(Rc<MinimalSoftwareWindow>);
impl Platform for Headless {
    fn create_window_adapter(
        &self,
    ) -> std::result::Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

#[test]
fn software_dashboard() {
    let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    platform::set_platform(Box::new(Headless(win.clone()))).unwrap();
    let app = Dashboard::new().unwrap();
    let mut v = view::View::new(Options::parse(["--demo".to_owned()]).unwrap());
    v.init(&app);
    app.show().unwrap();
    let ui = app.global::<Ui>();
    let capture = std::env::var_os("MECHREVO_RENDER_DIR").map(PathBuf::from);
    for (w, h, page, light, scene) in [
        (960, 680, 0, false, 0),
        (960, 680, 0, true, 0),
        (960, 680, 0, false, 8),
        (960, 680, 0, true, 9),
        (1240, 880, 0, false, 0),
        (960, 680, 0, true, 1),
        (960, 680, 1, true, 0),
        (960, 680, 2, false, 0),
        (960, 680, 2, true, 0),
        (960, 680, 2, true, 8),
        (960, 680, 2, true, 9),
        (960, 680, 3, true, 0),
        (960, 680, 4, false, 0),
        (780, 560, 0, false, 0),
        (780, 560, 0, true, 2),
        (780, 560, 0, false, 3),
        (780, 560, 0, true, 6),
        (780, 560, 1, false, 0),
        (780, 560, 2, true, 0),
        (780, 560, 3, false, 0),
        (780, 560, 4, true, 7),
        (880, 620, 0, false, 0),
        (880, 620, 0, true, 1),
        (780, 560, 0, false, 7),
        (880, 620, 1, false, 0),
        (880, 620, 1, true, 6),
        (880, 740, 2, false, 0),
        (880, 620, 2, true, 0),
        (880, 740, 2, true, 1),
        (780, 560, 0, true, 4),
        // Hosted-window fixtures render with the demo data, without starting the live client.
        (960, 680, 0, true, 5),
        (780, 560, 3, true, 5),
        (780, 560, 0, false, 5),
    ] {
        win.set_size(PhysicalSize::new(w, h));
        ui.set_page(page);
        v.prefs.light = light;
        v.select(scene);
        if scene == 5 {
            v.opt.demo = false;
            v.session.tray = true;
        }
        if scene == 1 && page == 0 {
            let c = v.control(Action::Performance).unwrap();
            v.demo.apply(&mut v.device, c).unwrap();
            v.demo.advance(&mut v.device, &mut v.history);
        }
        if scene == 2 {
            let c = v.control(Action::Performance).unwrap();
            v.device.feedback = v.demo.apply(&mut v.device, c).unwrap_err();
            v.device.failed = true;
        }
        ui.set_osd(match (page, scene) {
            (2, 1 | 8 | 9) => {
                let key = match scene {
                    8 => 2,
                    9 => 3,
                    _ => 4,
                };
                view::osd(&v.demo.hotkey(&mut v.device, key).unwrap())
            }
            _ => Osd::default(),
        });
        v.render(&app);
        platform::update_timers_and_animations();
        let pressed = (w, h, page, light, scene) == (960, 680, 2, true, 0);
        let position = LogicalPosition::new(434., 153.);
        let button = PointerEventButton::Left;
        if pressed {
            app.window()
                .dispatch_event(WindowEvent::PointerMoved { position });
            app.window()
                .dispatch_event(WindowEvent::PointerPressed { position, button });
            platform::update_timers_and_animations();
        }
        win.request_redraw();
        let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(w, h);
        assert!(win.draw_if_needed(|r| {
            r.render(pixels.make_mut_slice(), w as usize);
        }));
        let bytes = pixels.as_bytes();
        assert!(
            bytes
                .as_chunks::<3>()
                .0
                .iter()
                .filter(|p| p[0].abs_diff(p[2]) > 30)
                .count()
                > 300
        );
        if let Some(dir) = &capture {
            std::fs::create_dir_all(dir).unwrap();
            let mut file =
                std::fs::File::create(dir.join(format!("page{page}-{w}-{h}-{scene}-{light}.ppm")))
                    .unwrap();
            write!(file, "P6\n{w} {h}\n255\n").unwrap();
            file.write_all(bytes).unwrap();
        }
        if pressed {
            app.window()
                .dispatch_event(WindowEvent::PointerReleased { position, button });
            app.window().dispatch_event(WindowEvent::PointerExited);
        }
        if matches!(scene, 2 | 3 | 4 | 6) {
            assert!(!ui.get_status().banner.is_empty());
            assert!(!ui.get_status().can_perform && !ui.get_status().can_balance);
            assert!(!ui.get_dock().can_lock && !ui.get_dock().can_auto && !ui.get_prefs().can_edit);
        }
        if scene == 2 {
            assert!(!ui.get_status().banner.contains("ReadbackMismatch"));
            assert!(ui.get_status().banner.contains("刷新"));
        }
        if scene == 5 {
            assert!(ui.get_status().subtitle.is_empty());
            assert_eq!(ui.get_status().connection, "已连接");
            assert!(!ui.get_prefs().caption.contains("OSD"));
        }
        if scene == 7 {
            assert_eq!(ui.get_metrics().watts, "0.0 W");
            assert_eq!(ui.get_metrics().mhz, "0 MHz");
            assert_eq!(ui.get_metrics().percent, "0%");
            assert_eq!(v.session.volume, Some(0));
            assert_eq!(v.session.brightness, Some(0));
            assert_eq!(ui.get_metrics().rate, "0.0 W 未充电");
            assert!(ui.get_metrics().firmware.contains("触摸板 关闭"));
            for i in [0, 1, 2, 4] {
                assert_eq!(ui.get_sensors().row_data(i).unwrap().value, "0");
            }
        }
        if scene == 6 {
            assert_eq!(ui.get_metrics().watts, "不可用");
            assert_eq!(ui.get_metrics().mhz, "不可用");
            assert_eq!(v.session.volume, None);
            assert_eq!(v.session.brightness, None);
            assert_eq!(ui.get_metrics().percent, "不可用");
            for i in [0, 1, 2, 4] {
                assert_eq!(ui.get_sensors().row_data(i).unwrap().value, "不可用");
            }
        }
    }
    v.opt.demo = true;
    assert!(!v.report_text().contains("Studio_5G"));
    exercise_dashboard(&win, &app, &mut v);
    let mut diagnostic =
        View::new(Options::parse(["--demo".into(), "--allow-elevated".into()]).unwrap());
    for scene in 0..12 {
        diagnostic.select(scene);
        diagnostic.render(&app);
        let status = ui.get_status();
        assert!(
            !status.can_balance && !status.can_perform && !status.can_smart && !status.can_smooth
        );
        assert!(!ui.get_dock().can_lock && !ui.get_dock().can_startup);
        assert!(!ui.get_dock().can_auto && !ui.get_status().can_battery_smart);
        assert!(ui.get_capabilities().iter().all(|tile| tile.tone != 3));
        assert!(!ui.get_prefs().can_edit && !ui.get_prefs().can_park);
    }
    let mut readonly = View::new(Options::parse([]).unwrap());
    readonly.select(3);
    readonly.device.feedback.clear();
    readonly.render(&app);
    assert!(ui.get_status().banner.contains("BIOS"));
    assert!(!ui.get_dock().can_lock && !ui.get_dock().can_startup && !ui.get_dock().can_auto);
    assert!(!ui.get_prefs().can_edit && !ui.get_prefs().can_park);
    app.hide().unwrap();
}

fn exercise_dashboard(win: &MinimalSoftwareWindow, app: &Dashboard, v: &mut View) {
    let ui = app.global::<Ui>();
    let events = Rc::new(RefCell::new(Vec::new()));
    let sink = events.clone();
    ui.on_action(move |a, n| sink.borrow_mut().push((a, n)));
    let click = |x: i32, y: i32| {
        events.borrow_mut().clear();
        let position = LogicalPosition::new(x as f32, y as f32);
        let button = PointerEventButton::Left;
        for event in [
            WindowEvent::PointerMoved { position },
            WindowEvent::PointerPressed { position, button },
            WindowEvent::PointerReleased { position, button },
        ] {
            app.window().dispatch_event(event);
        }
        platform::update_timers_and_animations();
        events.borrow().clone()
    };
    let repaint = |height| {
        win.set_size(PhysicalSize::new(880, height));
        platform::update_timers_and_animations();
        win.request_redraw();
        let mut pixels = SharedPixelBuffer::<Rgb8Pixel>::new(880, height);
        assert!(win.draw_if_needed(|r| {
            r.render(pixels.make_mut_slice(), 880);
        }));
    };
    ui.set_page(0);
    v.select(0);
    v.render(app);
    repaint(620);
    assert_eq!(ui.get_scenes().row_count(), 12);
    assert_eq!(ui.get_keys().row_count(), 7);
    assert_eq!(ui.get_capabilities().row_count(), 32);
    assert_eq!(ui.get_health().row_count(), 4);
    assert_eq!(ui.get_sensors().row_count(), 8);
    let sensors = ui.get_sensors();
    let graph = ui.get_graph();
    v.session.volume = Some(20);
    v.render(app);
    assert!(sensors == ui.get_sensors());
    assert!(graph == ui.get_graph());
    for (x, y, action) in [
        (655, 316, Action::Balanced),
        (789, 316, Action::Performance),
        (819, 371, Action::Smart),
        (819, 456, Action::Smooth),
        (819, 523, Action::AutoHz),
        (819, 578, Action::WinKey),
        (838, 38, Action::Theme),
        (769, 38, Action::Refresh),
    ] {
        assert_eq!(click(x, y), vec![(action, 0)], "click at {x},{y}");
    }
    assert!(click(308, 409).is_empty());
    v.select(8);
    v.render(app);
    repaint(620);
    assert_eq!(click(308, 409), vec![(Action::BatterySmart, 0)]);

    v.select(4);
    v.render(app);
    repaint(620);
    assert!(ui.get_status().stale && !ui.get_dock().can_lock);
    assert!(!ui.get_status().can_perform && !ui.get_prefs().can_edit);
    for (x, y) in [(789, 337), (819, 389), (819, 470), (819, 532)] {
        assert!(click(x, y).is_empty(), "stale control at {x},{y}");
    }
    assert_eq!(click(769, 38), vec![(Action::Refresh, 0)]);
    v.select(5);
    v.render(app);
    assert!(ui.get_status().online);
    click(82, 155);
    assert_eq!(ui.get_page(), 1);
    repaint(620);
    assert_eq!(click(786, 265), vec![(Action::SessionRefresh, 0)]);
    click(82, 581);
    assert_eq!(ui.get_page(), 3);
    repaint(620);
    assert_eq!(click(819, 139), vec![(Action::Osd, 0)]);
    for (x, ms) in [(630, 1200), (714, 1800), (798, 2500)] {
        assert_eq!(click(x, 200), vec![(Action::Duration, ms)]);
    }
    assert_eq!(click(819, 314), vec![(Action::Startup, 0)]);
    assert!(click(819, 376).is_empty()); // demo never parks a window
    assert_eq!(click(819, 437), vec![(Action::Frequency, 0)]);
    assert_eq!(click(819, 499), vec![(Action::Theme, 0)]);
    click(82, 203);
    assert_eq!(ui.get_page(), 2);
    repaint(740);
    assert_eq!(click(777, 675), vec![(Action::Report, 0)]);
    click(82, 249);
    assert_eq!(ui.get_page(), 4);
    repaint(740);
    for i in 0..12 {
        assert_eq!(
            click(325 + 214 * (i % 3), 166 + 52 * (i / 3)),
            vec![(Action::Scene, i)]
        );
    }
    for i in 0..7 {
        assert_eq!(
            click(296 + 160 * (i % 4), 431 + 44 * (i / 4)),
            vec![(Action::Hotkey, i)]
        );
    }
    click(80, 112);
    assert_eq!(ui.get_page(), 0);
    repaint(620);
    let key = |k: Key| {
        app.window()
            .dispatch_event(WindowEvent::KeyPressed { text: k.into() });
        app.window()
            .dispatch_event(WindowEvent::KeyReleased { text: k.into() });
        platform::update_timers_and_animations();
    };
    key(Key::Tab);
    key(Key::Tab);
    key(Key::Return);
    assert_eq!(ui.get_page(), 1, "navigate by keyboard");
}

#[test]
fn hotkey_presentation_does_not_infer_an_unconfirmed_state() {
    for (code, action, state) in KEYS {
        let mut key = Hotkey {
            code,
            action: action.into(),
            state: state.map(str::to_owned),
            timestamp: String::new(),
            id: String::new(),
        };
        let card = view::osd(&key);
        assert_eq!(
            card.level,
            if (0x20..=0x22).contains(&code) {
                i32::from(code - 0x20)
            } else {
                -1
            }
        );
        if state.is_some() {
            assert!(!card.value.contains("未知"));
        }
        key.state = None;
        let unknown = view::osd(&key);
        assert_eq!(unknown.level, -1);
        assert_eq!(unknown.tone, 0);
        assert!(unknown.value.contains("未知"));
    }
}
