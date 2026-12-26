use super::{Action, Dashboard, Dock, Metrics, OptionsView, Osd, Status, Tile, Ui};
use mechrevo_control::{
    demo::{self, Demo},
    device::Device,
    entry::Options,
    graph::History,
    prefs::Preferences,
    protocol::*,
    session::*,
};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::rc::Rc;

pub struct View {
    pub opt: Options,
    pub device: Device,
    pub demo: Demo,
    pub session: Session,
    pub prefs: Preferences,
    pub history: History,
    pub message: String,
    pub brightness: Option<u8>,
    pub volume: Option<u8>,
    pub busy: [bool; 9],
    pub report: String,
    pub scene: usize,
    chart_stamp: Option<(History, bool, bool)>,
}
fn ss(value: impl AsRef<str>) -> SharedString {
    value.as_ref().into()
}
fn label<T>(value: Option<T>, f: impl FnOnce(T) -> String) -> String {
    value.map(f).unwrap_or_else(|| "不可用".into())
}
fn toggle(value: Option<bool>, yes: &str, no: &str) -> String {
    match value {
        Some(true) => yes,
        Some(false) => no,
        None => "未知",
    }
    .into()
}
fn raw(v: Option<u8>) -> String {
    label(v, |n| format!("0x{n:02X}"))
}
fn backlight(v: Option<&str>) -> &'static str {
    match v {
        Some("low") => "半亮",
        Some("high") => "高亮",
        Some("off") => "关闭",
        _ => "未知",
    }
}
fn grouped(mut n: String) -> String {
    let mut i = n.len();
    while i > 3 {
        i -= 3;
        n.insert(i, ',');
    }
    n
}
fn reason_text(key: &str, reason: &str) -> &'static str {
    match reason {
        "Firmware mode unavailable" => "未能读取固件档位",
        "Reading unavailable" | "OEM hotkey event source unavailable" | "模拟读数不可用" => {
            "暂无读数"
        }
        "当前 BIOS 未通过写入验证" => "设备未通过验证",
        "仅允许观察，固件写入已禁用" => "仅支持查看",
        "Restore saved power settings only" => "仅可关闭并还原原有设置",
        "Interactive client required" => "请在本机登录后操作",
        "Device is busy or the preflight state changed" => "设备忙或状态已改变",
        s if s.starts_with("KEEP_READ_ONLY") => match key {
            "chargeLimit" => "仅支持查看限充状态",
            "keyboardBacklight" => "按背光热键后更新",
            "touchpadEnabled" => "请使用触摸板热键切换",
            "fnLockRaw" => "显示原始锁定值",
            _ => "此功能仅支持查看",
        },
        s if s.starts_with("Verified Dove4") => "设备未通过验证或无法读取",
        s if s.starts_with("Smart stopped") => "智能选档已暂停",
        s if s.starts_with("Daily Smooth backup") => "未找到可用的还原设置",
        s if s.starts_with("Daily Smooth rollback") => "还原未确认，已保留备份",
        s if s.starts_with("Requested state") || s.starts_with("Outcome unknown") => {
            "未确认，未重试"
        }
        _ => "暂时不可用",
    }
}
fn tile(
    title: &str,
    value: impl AsRef<str>,
    note: impl AsRef<str>,
    tone: i32,
    enabled: bool,
) -> Tile {
    Tile {
        title: ss(title),
        value: ss(value),
        note: ss(note),
        tone,
        enabled,
    }
}
fn list<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::from(Rc::new(VecModel::from(v)))
}
// Preserve focus, pressed state and accessibility nodes across a telemetry
// update. Only changing the number of rows requires replacing the repeater.
fn sync_list<T: Clone + PartialEq + 'static>(
    current: ModelRc<T>,
    rows: Vec<T>,
    replace: impl FnOnce(ModelRc<T>),
) {
    if current.row_count() == rows.len()
        && let Some(model) = current.as_any().downcast_ref::<VecModel<T>>()
    {
        for (index, row) in rows.into_iter().enumerate() {
            if model.row_data(index).as_ref() != Some(&row) {
                model.set_row_data(index, row);
            }
        }
    } else if !rows.is_empty() || current.row_count() != 0 {
        replace(list(rows));
    }
}
pub fn osd(key: &Hotkey) -> Osd {
    let action = key.action.as_str();
    let title = match action {
        "keyboardBacklight" => "键盘背光",
        "touchpad" => "触摸板",
        "performanceMode" => "性能档位",
        "fnLock" => "Fn 锁定",
        "microphoneMute" => "麦克风静音键",
        "refreshRate" => "刷新率切换键",
        _ => "固件热键",
    };
    let (value, level, tone) = match (action, key.state.as_deref()) {
        ("keyboardBacklight", Some("off")) => ("已关闭", 0, 0),
        ("keyboardBacklight", Some("low")) => ("半亮", 1, 1),
        ("keyboardBacklight", Some("high")) => ("高亮", 2, 3),
        ("touchpad", Some("on")) => ("已开启", -1, 3),
        ("touchpad", Some("off")) => ("已关闭", -1, 2),
        ("performanceMode", Some("performance")) => ("性能", -1, 2),
        ("performanceMode", Some("balanced")) => ("平衡", -1, 1),
        ("fnLock", Some("on")) => ("已锁定", -1, 2),
        ("fnLock", Some("off")) => ("已解锁", -1, 0),
        _ => ("状态未知", -1, 0),
    };
    Osd {
        title: ss(title),
        value: ss(value),
        level,
        tone,
    }
}
impl View {
    pub fn new(opt: Options) -> Self {
        let mut device = Device::default();
        device.diagnostic = opt.diagnostic;
        let mut v = Self {
            opt,
            device,
            demo: Demo::default(),
            session: Session::default(),
            prefs: Preferences::default(),
            history: History::default(),
            message: String::new(),
            volume: None,
            brightness: None,
            busy: [false; 9],
            report: String::new(),
            scene: 0,
            chart_stamp: None,
        };
        if v.opt.demo {
            v.select(0);
            v.prefs.auto_hz = true;
        }
        v
    }
    pub fn select(&mut self, i: usize) {
        self.demo
            .select(i, &mut self.device, &mut self.session, &mut self.history);
        self.scene = i;
        self.message.clear();
        self.chart_stamp = None;
    }
    pub fn local_enabled(&self) -> bool {
        !self.opt.diagnostic && (!self.opt.demo || self.demo.scene != 3)
    }
    pub fn control(&self, a: Action) -> Option<Control> {
        let s = self.device.snapshot.as_ref()?;
        let target = match a {
            Action::Balanced => Control::Mode(Mode::Balanced),
            Action::Performance => Control::Mode(Mode::Performance),
            Action::Smart => Control::Policy(
                if s.policy? == Policy::Smart {
                    Policy::Manual
                } else {
                    Policy::Smart
                },
                s.smart_on_battery?,
            ),
            Action::BatterySmart if s.policy == Some(Policy::Smart) => {
                Control::Policy(Policy::Smart, !s.smart_on_battery?)
            }
            Action::Smooth => Control::Daily(!s.daily_smooth?),
            _ => return None,
        };
        self.device.can_write(target).then_some(target)
    }
    pub fn command(&self, a: Action, n: i32) -> Option<Command> {
        if !self.local_enabled() {
            return None;
        }
        let s = &self.session;
        let c = match a {
            Action::Brightness if s.brightness.is_some() && (0..=100).contains(&n) => {
                Command::Brightness(n as u8)
            }
            Action::Volume if s.volume.is_some() && (0..=100).contains(&n) => {
                Command::Volume(n as u8)
            }
            Action::Hz if s.rates.contains(&(n as u32)) && s.hz.is_some() => {
                Command::Display(n as u32, None)
            }
            _ => {
                let kind = match a {
                    Action::Mute => Switch::Speaker,
                    Action::Mic => Switch::Mic,
                    Action::Wifi => Switch::Wifi,
                    Action::Bluetooth => Switch::Bluetooth,
                    Action::WinKey if s.tray || self.opt.demo => Switch::WinKey,
                    Action::Startup => Switch::Startup,
                    _ => return None,
                };
                Command::Set(kind, !s.toggled(kind)?)
            }
        };
        (!self.busy[c.slot()]
            || matches!(
                c,
                Command::Brightness(_) | Command::Volume(_) | Command::Display(..)
            ))
        .then_some(c)
    }
    fn status(&self, s: &Snapshot) -> Status {
        let d = &self.device;
        let stale = d.stale.is_some() && d.snapshot.is_some();
        let on = d.online();
        let opt = &self.opt;
        let banner = if opt.diagnostic {
            "只读诊断 · 已禁用写入"
        } else if stale {
            "服务已断开 · 当前为上次记录，重连后自动恢复"
        } else if opt.demo {
            "演示模式 · 模拟数据，未连接硬件"
        } else if d.stale.is_some() {
            "服务离线 · 正在重连"
        } else {
            ""
        };
        let mode = s.mode.map_or("未知", Mode::label);
        let feedback = if d.pending {
            "切换中…".into()
        } else if d.failed {
            "未确认，未重试".into()
        } else if stale && s.mode.is_some() {
            format!("上次：{mode}模式")
        } else if !on {
            "等待服务连接".into()
        } else if let Some(reason) = s.mode_error.as_deref() {
            reason_text("mode", reason).into()
        } else if s.mode.is_none() {
            "未能读取固件档位".into()
        } else {
            format!("当前：{mode}模式")
        };
        let smart = s.policy == Some(Policy::Smart);
        // A valid restore-only backup is possible after a BIOS change.
        // Never use it as proof of the current platform.
        let dove4 = opt.demo
            || ["mode", "policy", "dailySmooth"].iter().any(|key| {
                d.caps
                    .get(*key)
                    .is_some_and(|c| c.writable && !c.restore_only())
            });
        Status {
            model: ss(match s.model.as_deref() {
                Some("WUJIE Series") if dove4 => "无界 14 MAX",
                Some(model) if !model.trim().is_empty() => model,
                _ => "未知设备",
            }),
            subtitle: ss(if opt.diagnostic {
                "只读诊断"
            } else if opt.demo {
                "演示通道"
            } else if dove4 {
                "Dove4 · OLED"
            } else {
                "Windows 设备"
            }),
            mode: ss(mode),
            mode_index: match s.mode {
                Some(Mode::Balanced) => 1,
                Some(Mode::Performance) => 2,
                None => 0,
            },
            confirmed: ss(if stale {
                "上次记录"
            } else if d.pending || d.failed || s.mode.is_none() {
                "待确认"
            } else {
                "已确认"
            }),
            connection: ss(if on {
                "已连接"
            } else if stale {
                "重连中"
            } else {
                "服务离线"
            }),
            online: on,
            stale,
            banner: ss(banner),
            hosted: self.session.tray,
            tray: ss(if self.session.tray {
                "托盘托管"
            } else {
                "独立运行"
            }),
            version: ss(concat!("v", env!("CARGO_PKG_VERSION"))),
            feedback: ss(feedback),
            failed: d.failed,
            pending: d.pending,
            can_balance: self.control(Action::Balanced).is_some(),
            can_perform: self.control(Action::Performance).is_some(),
            policy: ss(match s.policy {
                Some(Policy::Manual) => "手动",
                Some(Policy::Smart) => "智能",
                None => "未知",
            }),
            smart,
            smart_known: s.policy.is_some(),
            can_smart: self.control(Action::Smart).is_some(),
            battery_smart: s.smart_on_battery == Some(true),
            can_battery_smart: self.control(Action::BatterySmart).is_some(),
            smooth: s.daily_smooth == Some(true),
            smooth_known: s.daily_smooth.is_some(),
            can_smooth: self.control(Action::Smooth).is_some(),
        }
    }
    fn metrics(&self, s: &Snapshot) -> Metrics {
        let d = &self.device;
        let key = if let Some(key) = &d.last_key {
            let o = osd(key);
            format!("最近热键 · {} {} (0x{:02X})", o.title, o.value, key.code)
        } else {
            "暂无热键记录".into()
        };
        Metrics {
            watts: ss(label(s.package_w, |v| format!("{v:.1} W"))),
            cpu: ss(format!(
                "CPU {}",
                label(s.cpu_percent, |v| format!("{v:.1}%"))
            )),
            mhz: ss(label(s.cpu_mhz, |v| {
                format!("{} MHz", grouped(format!("{v:.0}")))
            })),
            range: ss(label(self.history.range(), |(n, lo, hi)| {
                format!("{n} 次采样 · {lo:.1}–{hi:.1} W")
            })),
            y_17: self.history.y(17.),
            y_30: self.history.y(30.),
            source: ss(toggle(s.ac, "AC 插电", "电池供电")),
            percent: ss(label(s.battery_percent, |v| format!("{v}%"))),
            battery: s.battery_percent.map_or(-1, i32::from),
            rate: ss(label(s.battery_rate_w, |w| {
                if w > 0. {
                    format!("+{w:.1} W 充电中")
                } else if w < 0. {
                    format!("{w:.1} W 放电中")
                } else {
                    "0.0 W 未充电".into()
                }
            })),
            temp: ss(label(s.acpi_temp_c, |v| format!("{v:.1} °C"))),
            revision: ss(if s.revision == 0 {
                "未知".into()
            } else if let Some(g) = s.device_generation.filter(|&g| g > 0) {
                format!("Rev {} · G{g}", s.revision)
            } else {
                format!("Rev {}", s.revision)
            }),
            sampled: ss(format!("采集时间 · {}", s.timestamp)),
            firmware: ss(format!(
                "触摸板 {}  ·  键盘背光 {}  ·  Fn 锁 {}",
                toggle(s.touchpad_enabled, "开启", "关闭"),
                backlight(s.keyboard_backlight.as_deref()),
                raw(s.fn_lock_raw)
            )),
            health: ss(s
                .battery_health_percent
                .map_or("健康度不可用".into(), |v| format!("健康度 {v:.1}%"))),
            stream: ss(if d.hotkeys {
                "热键订阅 · 在线"
            } else {
                "热键订阅 · 不可用"
            }),
            hot: d.hotkeys,
            key: ss(key),
        }
    }
    fn session_tiles(&self) -> Vec<Tile> {
        let s = &self.session;
        let wifi = match (s.wifi, s.wifi_connected) {
            (Some(false), _) => "已关闭",
            (_, Some(true)) => s.ssid.as_deref().unwrap_or("已连接"),
            (_, Some(false)) => "未连接",
            (Some(true), None) => "已开启",
            _ => "未知",
        };
        let win = if s.tray || self.opt.demo {
            toggle(s.win_locked, "已锁定", "已关闭")
        } else {
            "需启动托盘".into()
        };
        let can = |a| self.command(a, 0).is_some();
        vec![
            tile(
                "Wi-Fi",
                wifi,
                "",
                if s.wifi == Some(true) { 1 } else { 0 },
                can(Action::Wifi),
            ),
            tile(
                "蓝牙",
                toggle(s.bluetooth, "已开启", "已关闭"),
                "",
                if s.bluetooth == Some(true) { 4 } else { 0 },
                can(Action::Bluetooth),
            ),
            tile(
                "麦克风",
                toggle(s.mic_muted, "已静音", "已开启"),
                "",
                match s.mic_muted {
                    Some(true) => 2,
                    Some(false) => 3,
                    None => 0,
                },
                can(Action::Mic),
            ),
            tile(
                "Win 键锁",
                win,
                "",
                if s.win_locked == Some(true) { 2 } else { 0 },
                can(Action::WinKey),
            ),
        ]
    }
    fn health(&self, s: &Snapshot) -> Vec<Tile> {
        let wh = |m| label(m, |v: u32| format!("{:.1} Wh", v as f64 / 1000.));
        let mwh = |m: Option<u32>| {
            m.map(|v| format!("{} mWh", grouped(v.to_string())))
                .unwrap_or_default()
        };
        vec![
            tile(
                "设计容量",
                wh(s.battery_design_mwh),
                mwh(s.battery_design_mwh),
                0,
                false,
            ),
            tile(
                "满充容量",
                wh(s.battery_full_mwh),
                mwh(s.battery_full_mwh),
                0,
                false,
            ),
            tile(
                "循环次数",
                label(s.battery_cycles, |v| format!("{v} 次")),
                "",
                0,
                false,
            ),
            tile(
                "限充状态",
                if s.charge_limit_min.is_none()
                    && s.charge_limit_max.is_none()
                    && s.charge_mode.is_none()
                {
                    "不可用".into()
                } else {
                    format!(
                        "{} / {} · {}",
                        s.charge_limit_min.map_or("未知".into(), |v| v.to_string()),
                        s.charge_limit_max.map_or("未知".into(), |v| v.to_string()),
                        s.charge_mode.map_or("未知".into(), |v| v.to_string())
                    )
                },
                "只读",
                1,
                false,
            ),
        ]
    }
    fn sensors(&self, s: &Snapshot) -> Vec<Tile> {
        let local = &self.session;
        let sensor = |title, value| tile(title, value, "", 0, false);
        let wifi = match local.wifi_connected {
            Some(true) => local
                .ssid
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or("已连接"),
            Some(false) => "未连接",
            None => "未知",
        };
        let bluetooth = match (local.bluetooth, local.bluetooth_present) {
            (Some(true), _) => "已开启",
            (Some(false), _) | (None, Some(true)) => "已就绪",
            (None, Some(false)) => "未检测",
            (None, None) => "未知",
        };
        vec![
            sensor("风扇 1", label(s.fan1_raw, |v| v.to_string())),
            sensor("风扇 2", label(s.fan2_raw, |v| v.to_string())),
            sensor("EC 温度", label(s.ec_temp_raw, |v| v.to_string())),
            sensor("ACPI 温度", label(s.acpi_temp_c, |v| format!("{v:.1} °C"))),
            sensor("Type-C 电压", label(s.type_c_vbus_raw, |v| v.to_string())),
            sensor("摄像头", toggle(local.camera, "已连接", "未连接")),
            sensor("Wi-Fi", wifi.into()),
            sensor("蓝牙", bluetooth.into()),
        ]
    }
    fn matrix(&self) -> Vec<Tile> {
        let mut rows = vec![];
        let mut feature = |title: &str, read: bool, write: bool, reason: &str| {
            let (name, tone) = if write && self.local_enabled() {
                ("可写", 3)
            } else if read {
                ("只读", 1)
            } else {
                ("不可用", 2)
            };
            rows.push(tile(title, name, reason, tone, false));
        };
        for (key, title) in demo::CORE
            .into_iter()
            .chain(demo::EXTRA)
            .chain(demo::FIRMWARE)
        {
            let c = self.device.caps.get(key);
            let readable =
                c.is_some_and(|c| c.readable) && (key != "hotkeys" || self.device.hotkeys);
            let writable = self.device.online()
                && c.is_some_and(|c| c.writable)
                && matches!(key, "mode" | "policy" | "dailySmooth");
            let reason = if !self.device.online() {
                "服务未连接"
            } else if self.opt.diagnostic {
                "诊断模式已禁用写入"
            } else if c.is_none() {
                "服务未提供此功能"
            } else if let Some(reason) = c.and_then(|c| c.reason.as_deref()) {
                reason_text(key, reason)
            } else if writable {
                "可在控制台调整"
            } else if readable {
                "仅支持查看"
            } else {
                "暂无读数"
            };
            feature(title, readable, writable, reason);
        }
        let s = &self.session;
        for (title, ok, can) in [
            ("屏幕亮度", s.brightness.is_some(), true),
            ("扬声器", s.volume.is_some(), true),
            ("麦克风", s.mic_muted.is_some(), true),
            ("刷新率", s.hz.is_some(), s.rates.len() >= 2),
            (
                "Wi-Fi",
                s.wifi.is_some() || s.wifi_connected.is_some(),
                s.wifi.is_some(),
            ),
            (
                "蓝牙",
                s.bluetooth.is_some() || s.bluetooth_present.is_some(),
                s.bluetooth.is_some(),
            ),
            ("摄像头", s.camera.is_some(), false),
            ("Win 键锁", s.win_locked.is_some(), s.tray || self.opt.demo),
        ] {
            feature(
                title,
                ok,
                ok && can,
                if ok && can && self.local_enabled() {
                    "可在快捷控制中调整"
                } else if ok {
                    "仅支持查看"
                } else {
                    "当前不可用"
                },
            )
        }
        rows
    }
    pub fn render(&mut self, app: &Dashboard) {
        let ui = app.global::<Ui>();
        let empty = Snapshot::default();
        let s = self.device.snapshot.as_ref().unwrap_or(&empty);
        let opt = &self.opt;
        let local = &self.session;
        let p = &self.prefs;
        ui.set_light(p.light);
        ui.set_diagnostic(opt.diagnostic);
        ui.set_demo(opt.demo);
        ui.set_status(self.status(s));
        ui.set_metrics(self.metrics(s));
        let performance = s.mode == Some(Mode::Performance);
        if self
            .chart_stamp
            .as_ref()
            .is_none_or(|(samples, amber, light)| {
                samples != &self.history || *amber != performance || *light != p.light
            })
        {
            ui.set_graph(self.history.image(performance, p.light));
            self.chart_stamp = Some((self.history.clone(), performance, p.light));
        }
        sync_list(ui.get_quick(), self.session_tiles(), |m| ui.set_quick(m));
        sync_list(
            ui.get_rates(),
            local.rates.iter().map(|&x| x as i32).collect(),
            |m| ui.set_rates(m),
        );
        sync_list(ui.get_health(), self.health(s), |m| ui.set_health(m));
        sync_list(ui.get_sensors(), self.sensors(s), |m| ui.set_sensors(m));
        sync_list(ui.get_capabilities(), self.matrix(), |m| {
            ui.set_capabilities(m)
        });
        ui.set_scene(self.scene as i32);
        ui.set_report(ss(&self.report));
        ui.set_dock(Dock {
            enabled: self.local_enabled(),
            hz: local.hz.unwrap_or(0) as i32,
            brightness: self.brightness.or(local.brightness).map_or(-1, i32::from),
            volume: self.volume.or(local.volume).map_or(-1, i32::from),
            muted: local.speaker_muted == Some(true),
            can_mute: self.command(Action::Mute, 0).is_some(),
            can_startup: self.command(Action::Startup, 0).is_some(),
            startup: local.startup == Some(true),
            can_auto: self.local_enabled(),
            can_query: !opt.diagnostic,
            message: ss(match self.message.as_str() {
                "WMI 查询超时" => "查询超时",
                "Windows 拒绝了无线电访问，请检查系统设置" => {
                    "请在系统设置中允许无线访问"
                }
                text if text.starts_with(|c: char| c.is_ascii()) => "操作失败，请刷新",
                text => text,
            }),
        });
        let managed = opt.hosted(local.tray);
        ui.set_prefs(OptionsView {
            osd: p.osd,
            duration: p.duration as i32,
            auto_hz: p.auto_hz,
            frequency: p.frequency,
            close_tray: p.close_to_tray,
            can_park: !managed && !opt.isolated(),
            can_edit: self.local_enabled(),
        });
    }
    pub fn report_text(&self) -> String {
        serde_json::to_string_pretty(&serde_json::json!({"client":env!("CARGO_PKG_VERSION"),"demo":self.opt.demo,
            "diagnostic":self.opt.diagnostic,"stale":self.device.stale,"session":self.session,"snapshot":self.device.snapshot,
            "capabilities":self.device.caps,"hotkeys":self.device.hotkeys,"lastHotkey":self.device.last_key})).unwrap_or_default()
    }
    pub fn init(&mut self, app: &Dashboard) {
        let ui = app.global::<Ui>();
        if self.opt.demo {
            ui.set_scenes(list(demo::SCENARIOS.iter().map(ss).collect()));
            ui.set_keys(list(demo::KEY_DEMOS.iter().map(|x| ss(x.0)).collect()));
        }
        self.render(app);
    }
}
