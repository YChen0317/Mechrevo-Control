use super::*;
use mechrevo_control::entry::Options;
use slint::{
    PhysicalSize, Rgb8Pixel, SharedPixelBuffer,
    platform::{
        self, Platform, WindowAdapter,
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
        (780, 560, 0, true, 4),
    ] {
        win.set_size(PhysicalSize::new(w, h));
        ui.set_page(page);
        v.prefs.light = light;
        v.select(scene);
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
        if scene == 7 {
            assert_eq!(ui.get_metrics().watts, "0.0 W");
            assert_eq!(ui.get_metrics().mhz, "0 MHz");
            assert_eq!(ui.get_metrics().percent, "0%");
        }
        if scene == 6 {
            assert_eq!(ui.get_metrics().watts, "不可用");
            assert_eq!(ui.get_metrics().mhz, "不可用");
        }
    }
    assert!(!v.report_text().contains("Studio_5G"));
    app.hide().unwrap();
}
