use super::*;
use mechrevo_control::{
    entry::Options,
    protocol::{Hotkey, KEYS},
};
use slint::{
    LogicalPosition, Model, PhysicalSize, Rgb8Pixel, SharedPixelBuffer,
    platform::{
        self, Platform, PointerEventButton, WindowAdapter, WindowEvent,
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
        (880, 620, 0, false, 0),
        (880, 620, 0, true, 1),
        (780, 560, 0, false, 7),
        (880, 620, 1, false, 0),
        (880, 620, 1, true, 6),
        (880, 740, 2, false, 0),
        (880, 620, 2, true, 0),
        (880, 740, 2, false, 1),
        (880, 740, 2, true, 1),
        (780, 560, 0, true, 4),
    ] {
        win.set_size(PhysicalSize::new(w, h));
        ui.set_page(page);
        v.prefs.light = light;
        v.select(scene);
        ui.set_osd(if page == 2 && scene == 1 {
            view::osd(
                &v.demo
                    .hotkey(&mut v.device, if light { 4 } else { 3 })
                    .unwrap(),
            )
        } else {
            Osd::default()
        });
        v.render(&app);
        platform::update_timers_and_animations();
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
        if page == 2 && scene == 1 {
            let pixel = |x, y| {
                let i = ((h - 114 + y) * w + (w - 288) / 2 + x) as usize;
                bytes.as_chunks::<3>().0[i]
            };
            let accent = if light { [5, 150, 105] } else { [56, 189, 248] };
            assert_eq!(pixel(18, 38), accent);
            assert_eq!(pixel(210, 46), accent);
            assert_eq!(pixel(235, 46), accent);
            assert_eq!(pixel(260, 46), if light { accent } else { [49, 64, 90] });
            assert_eq!(pixel(141, 28)[0] > 200, light);
            assert_eq!(ui.get_osd().title, "键盘背光");
            assert_eq!(ui.get_osd().value, if light { "高亮" } else { "半亮" });
        }
        if scene == 7 {
            assert_eq!(ui.get_metrics().watts, "0.0 W");
            assert_eq!(ui.get_metrics().mhz, "0 MHz");
            assert_eq!(ui.get_metrics().percent, "0%");
            assert_eq!(ui.get_dock().volume, 0);
            assert_eq!(ui.get_dock().brightness, 0);
            assert_eq!(ui.get_metrics().rate, "0.0 W 未充电");
            assert!(ui.get_metrics().firmware.contains("触摸板 关闭"));
            for i in [0, 1, 2, 4] {
                assert_eq!(ui.get_sensors().row_data(i).unwrap().value, "0");
            }
        }
        if scene == 6 {
            assert_eq!(ui.get_metrics().watts, "不可用");
            assert_eq!(ui.get_metrics().mhz, "不可用");
            assert_eq!(ui.get_dock().volume, -1);
            assert_eq!(ui.get_dock().brightness, -1);
            assert_eq!(ui.get_metrics().percent, "不可用");
            assert!(ui.get_health().row_data(0).unwrap().note.is_empty());
            assert_eq!(ui.get_health().row_data(3).unwrap().value, "不可用");
            for i in [0, 1, 2, 4] {
                assert_eq!(ui.get_sensors().row_data(i).unwrap().value, "不可用");
            }
        }
    }
    assert!(!v.report_text().contains("Studio_5G"));
    exercise_dashboard(&win, &app, &mut v);
    exercise_local_controls(&app);
    let mut diagnostic =
        View::new(Options::parse(["--demo".into(), "--allow-elevated".into()]).unwrap());
    for scene in 0..12 {
        diagnostic.select(scene);
        diagnostic.render(&app);
        let status = ui.get_status();
        assert!(
            !status.can_balance && !status.can_perform && !status.can_smart && !status.can_smooth
        );
        assert!(!ui.get_dock().enabled && !ui.get_dock().can_startup);
        assert!(ui.get_quick().iter().all(|tile| !tile.enabled));
        assert!(ui.get_capabilities().iter().all(|tile| tile.tone != 3));
        assert!(!ui.get_prefs().can_edit && !ui.get_prefs().can_park);
    }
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
    assert!(ui.get_sensors().iter().all(|t| t.note.is_empty()));
    assert_eq!(ui.get_sensors().row_data(6).unwrap().value, "Studio_5G");
    assert_eq!(ui.get_sensors().row_data(7).unwrap().value, "已就绪");
    assert_eq!(ui.get_health().row_data(0).unwrap().note, "69,992 mWh");
    assert_eq!(ui.get_health().row_data(1).unwrap().note, "74,332 mWh");
    assert_eq!(ui.get_health().row_data(3).unwrap().value, "0 / 0 · 0");
    assert_eq!(ui.get_status().model, "无界 14 MAX");
    assert_eq!(ui.get_status().feedback, "当前：平衡模式");
    assert_eq!(ui.get_status().banner, "演示模式 · 模拟数据，未连接硬件");
    assert_eq!(ui.get_metrics().key, "暂无热键记录");
    assert!(!ui.get_metrics().revision.contains('G'));
    assert!(ui.get_metrics().range.starts_with("60 次采样"));
    assert!(v.report_text().contains("WUJIE Series"));
    assert!(!v.report_text().contains("Studio_5G"));
    assert!(ui.get_dock().message.is_empty() && ui.get_report().is_empty());
    let quick = ui.get_quick();
    let graph = ui.get_graph();
    v.session.volume = Some(20);
    v.render(app);
    assert!(quick == ui.get_quick());
    assert!(graph == ui.get_graph());
    for (x, y, action, val) in [
        (300, 155, Action::Balanced, 0),
        (470, 155, Action::Performance, 0),
        (820, 115, Action::Smart, 0),
        (820, 205, Action::Smooth, 0),
        (615, 440, Action::Hz, 60),
        (680, 440, Action::Hz, 120),
        (736, 440, Action::AutoHz, 0),
        (841, 440, Action::SessionRefresh, 0),
        (234, 499, Action::Brightness, 0),
        (528, 499, Action::Brightness, 100),
        (556, 499, Action::Volume, 0),
        (792, 499, Action::Volume, 100),
        (830, 486, Action::Mute, 0),
        (264, 544, Action::Wifi, 0),
        (414, 544, Action::Bluetooth, 0),
        (577, 544, Action::Mic, 0),
        (756, 544, Action::WinKey, 0),
        (176, 592, Action::Theme, 0),
        (170, 545, Action::Refresh, 0),
    ] {
        assert_eq!(click(x, y), vec![(action, val)], "click at {x},{y}");
    }
    // System settings affordances in a demo must not launch anything.
    assert!(click(368, 532).is_empty());
    assert!(click(523, 532).is_empty());
    v.select(4);
    v.render(app);
    repaint(620);
    assert!(ui.get_status().stale && ui.get_dock().enabled);
    assert_eq!(ui.get_status().confirmed, "上次记录");
    assert_eq!(ui.get_status().connection, "重连中");
    assert!(ui.get_prefs().can_edit && ui.get_dock().can_startup);
    assert!(ui.get_capabilities().iter().take(24).all(|t| t.tone != 3));
    for (x, y) in [(300, 155), (470, 155), (820, 115), (820, 205)] {
        assert!(click(x, y).is_empty(), "stale control at {x},{y}");
    }
    for (x, y, action, val) in [
        (615, 440, Action::Hz, 60),
        (234, 499, Action::Brightness, 0),
        (414, 544, Action::Bluetooth, 0),
        (176, 592, Action::Theme, 0),
    ] {
        assert_eq!(click(x, y), vec![(action, val)], "local control at {x},{y}");
    }
    v.select(5);
    v.render(app);
    assert!(ui.get_status().online);
    click(82, 169);
    assert_eq!(ui.get_page(), 1);
    repaint(620);
    assert_eq!(click(830, 482), vec![(Action::Osd, 0)]);
    for (x, ms) in [(333, 1200), (410, 1800), (485, 2500)] {
        assert_eq!(click(x, 530), vec![(Action::Duration, ms)]);
    }
    click(82, 217);
    assert_eq!(ui.get_page(), 2);
    repaint(740);
    for i in 0..12 {
        assert_eq!(
            click(631 + 149 * (i % 2), 414 + 28 * (i / 2)),
            vec![(Action::Scene, i)]
        );
    }
    for i in 0..7 {
        let (x, y) = if i < 4 {
            (594 + 74 * i, 608)
        } else {
            (606 + 98 * (i - 4), 636)
        };
        assert_eq!(click(x, y), vec![(Action::Hotkey, i)]);
    }
    assert_eq!(click(360, 546), vec![(Action::Report, 0)]);
    assert_eq!(click(500, 416), vec![(Action::Startup, 0)]);
    assert!(click(500, 447).is_empty());
    assert_eq!(click(500, 478), vec![(Action::Frequency, 0)]);
    assert_eq!(click(500, 509), vec![(Action::Theme, 0)]);
    v.select(3);
    v.render(app);
    repaint(740);
    assert!(click(500, 416).is_empty() && click(500, 509).is_empty());
    assert!(!ui.get_prefs().can_edit && !ui.get_dock().enabled);
    click(80, 122);
    assert_eq!(ui.get_page(), 0);
}

fn exercise_local_controls(app: &Dashboard) {
    let ui = app.global::<Ui>();
    let mut v = View::new(Options::parse([]).unwrap());
    v.session = View::new(Options::parse(["--demo".into()]).unwrap()).session;
    v.device.disconnected("ServiceOffline".into());
    v.render(app);
    assert_eq!(ui.get_status().connection, "服务离线");
    assert_eq!(ui.get_status().model, "未知设备");
    assert!(ui.get_prefs().can_edit && ui.get_prefs().can_park);
    assert!(ui.get_dock().can_auto && ui.get_dock().enabled);
    for a in [
        Action::Brightness,
        Action::Volume,
        Action::Mute,
        Action::Mic,
        Action::Wifi,
        Action::Bluetooth,
        Action::Hz,
        Action::Startup,
    ] {
        assert!(v.command(a, 60).is_some());
    }
    assert!(v.command(Action::WinKey, 0).is_none());
    assert_eq!(ui.get_quick().row_data(3).unwrap().value, "需启动托盘");
    v.session.tray = true;
    v.render(app);
    assert!(v.command(Action::WinKey, 0).is_some());
    assert!(!ui.get_prefs().can_park);
    assert_eq!(ui.get_quick().row_data(3).unwrap().value, "已关闭");
    for a in [
        Action::Balanced,
        Action::Performance,
        Action::Smart,
        Action::BatterySmart,
        Action::Smooth,
    ] {
        assert!(v.control(a).is_none());
    }

    // The demo supplies fixture data only. These are live presentation rules.
    v.select(0);
    v.demo.hotkey(&mut v.device, 1);
    v.device.snapshot.as_mut().unwrap().device_generation = Some(3);
    v.render(app);
    assert_eq!(ui.get_status().model, "无界 14 MAX");
    assert_eq!(ui.get_status().subtitle, "Dove4 · OLED");
    assert!(ui.get_metrics().revision.ends_with(" · G3"));
    assert_eq!(ui.get_metrics().key, "最近热键 · 触摸板 已开启 (0x31)");
    for key in ["mode", "policy"] {
        v.device.caps.get_mut(key).unwrap().writable = false;
    }
    v.device.caps.get_mut("dailySmooth").unwrap().reason =
        Some("Restore saved power settings only".into());
    v.device.caps.get_mut("mode").unwrap().reason = Some("Firmware mode unavailable".into());
    v.device.caps.get_mut("chargeLimit").unwrap().reason = Some("KEEP_READ_ONLY: WMDA".into());
    let s = v.device.snapshot.as_mut().unwrap();
    s.mode = None;
    s.mode_error = Some("Firmware mode unavailable".into());
    s.daily_smooth = Some(true);
    v.render(app);
    assert_eq!(ui.get_status().model, "WUJIE Series");
    assert_eq!(ui.get_status().feedback, "未能读取固件档位");
    assert!(ui.get_status().can_smooth && !ui.get_status().can_smart);
    assert_eq!(
        ui.get_capabilities().row_data(0).unwrap().note,
        "未能读取固件档位"
    );
    assert_eq!(
        ui.get_capabilities().row_data(20).unwrap().note,
        "仅支持查看限充状态"
    );
    assert!(v.report_text().contains("KEEP_READ_ONLY: WMDA"));
    v.device.failed = true;
    v.device.feedback = "ReadbackMismatch".into();
    v.render(app);
    assert_eq!(ui.get_status().feedback, "未确认，未重试");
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
