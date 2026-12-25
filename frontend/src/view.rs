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
fn mhz(v: f64) -> String {
    let mut n = format!("{v:.0}");
    let mut i = n.len();
    while i > 3 {
        i -= 3;
        n.insert(i, ',');
    }
    format!("{n} MHz")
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
    let state = key.state.as_deref();
    let (title, value, level, tone) = match key.action.as_str() {
        "keyboardBacklight" => (
            "键盘背光",
            backlight(state),
            match state {
                Some("high") => 2,
                Some("low") => 1,
                Some("off") => 0,
                _ => -1,
            },
            if state == Some("off") { 0 } else { 3 },
        ),
        "touchpad" => (
            "触摸板",
            if state == Some("on") {
                "已开启"
            } else {
                "已关闭"
            },
            -1,
            if state == Some("on") { 3 } else { 0 },
        ),
        "performanceMode" => (
            "性能档位",
            if state == Some("performance") {
                "性能模式"
            } else {
                "平衡模式"
            },
            -1,
            if state == Some("performance") { 2 } else { 1 },
        ),
        "fnLock" => (
            "Fn 锁",
            if state == Some("on") {
                "已开启"
            } else {
                "已关闭"
            },
            -1,
            3,
        ),
        "microphoneMute" => ("麦克风", "状态未知", -1, 0),
        _ => ("屏幕刷新率", "状态未知", -1, 0),
    };
    Osd {
        title: ss(title),
        value: ss(if state.is_none() {
            "状态未知"
        } else {
            value
        }),
        level,
        tone: if state.is_none() { 0 } else { tone },
    }
}
pub fn slot(cmd: Command) -> usize {
    match cmd {
        Command::Brightness(_) => 0,
        Command::Volume(_) => 1,
        Command::Display(..) => 2,
        Command::Set(kind, _) => 3 + kind as usize,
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
    pub fn enable(&self) -> bool {
        self.device.online() && !self.opt.diagnostic && (!self.opt.demo || self.demo.scene != 3)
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
        if !self.enable() {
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
                    Action::WinKey => Switch::WinKey,
                    Action::Startup => Switch::Startup,
                    _ => return None,
                };
                Command::Set(kind, !s.toggled(kind)?)
            }
        };
        (!self.busy[slot(c)]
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
        let mut banner = vec![];
        if opt.demo {
            banner.push("演示通道 · 所有操作在内存中模拟，未连接真实设备".to_owned())
        }
        if opt.diagnostic {
            banner.push("只读诊断 · 服务和会话写入均已禁用".to_owned())
        }
        if let Some(reason) = &d.stale {
            if stale {
                banner.insert(
                    0,
                    format!("旧快照 · {} · 写入已锁定 · {}", s.timestamp, reason),
                );
            } else {
                banner.insert(0, format!("服务离线 · {reason}"))
            }
        }
        let mode = s.mode.map_or("未知", Mode::label);
        let feedback = if d.pending {
            "正在复核并等待固件读回…".into()
        } else if !d.feedback.is_empty() {
            d.feedback.clone()
        } else if !on {
            "等待服务确认最新读数".into()
        } else if opt.diagnostic {
            "诊断模式 · 写入已锁定".into()
        } else if let Some(reason) = s
            .mode_error
            .as_ref()
            .or_else(|| d.caps.get("mode").and_then(|c| c.reason.as_ref()))
        {
            reason.clone()
        } else if s.mode.is_none() {
            "无法读取当前档位".into()
        } else {
            format!("已确认{mode}模式 · 写入失败不自动重试")
        };
        let smart = s.policy == Some(Policy::Smart);
        Status {
            model: ss(s.model.as_deref().unwrap_or("型号未知")),
            subtitle: ss(if opt.diagnostic {
                "只读诊断 · IPC v1"
            } else if opt.demo {
                "演示通道 · Dove4"
            } else {
                "IPC v1 · Dove4"
            }),
            mode: ss(mode),
            mode_index: match s.mode {
                Some(Mode::Balanced) => 1,
                Some(Mode::Performance) => 2,
                None => 0,
            },
            confirmed: ss(if s.mode.is_none() {
                "未知".into()
            } else {
                format!("{mode}模式")
            }),
            connection: ss(if on {
                "IPC v1 · 已连接"
            } else if stale {
                "旧快照 · 重连中"
            } else {
                "服务离线"
            }),
            online: on,
            stale,
            banner: ss(banner.join("  /  ")),
            hosted: self.session.tray,
            tray: ss(if self.session.tray {
                "托盘托管中"
            } else if opt.window_only {
                "托盘离线"
            } else {
                "独立模式"
            }),
            instance: ss(if s.instance_id.is_empty() {
                "未知"
            } else {
                &s.instance_id
            }),
            version: ss(concat!("v", env!("CARGO_PKG_VERSION"))),
            feedback: ss(feedback),
            failed: d.failed,
            pending: d.pending,
            can_balance: self.control(Action::Balanced).is_some(),
            can_perform: self.control(Action::Performance).is_some(),
            policy: ss(match s.policy {
                Some(Policy::Manual) => "手动固定",
                Some(Policy::Smart) => "智能选档中",
                None => "策略未知",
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
            format!(
                "最近热键 · {} {}   0x{:02X}   {}",
                o.title, o.value, key.code, key.timestamp
            )
        } else {
            "最近热键 · 暂无事件".into()
        };
        Metrics {
            watts: ss(label(s.package_w, |v| format!("{v:.1} W"))),
            cpu: ss(format!(
                "CPU {}",
                label(s.cpu_percent, |v| format!("{v:.1}%"))
            )),
            mhz: ss(label(s.cpu_mhz, mhz)),
            range: ss(label(self.history.range(), |(n, lo, hi)| {
                format!("最近 {n} 次采样 · {lo:.1}–{hi:.1} W")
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
            } else {
                format!(
                    "Rev {} · G{}",
                    s.revision,
                    s.device_generation.map_or("?".into(), |g| g.to_string())
                )
            }),
            sampled: ss(format!("采集时间 · {}", s.timestamp)),
            firmware: ss(format!(
                "固件只读观察：触摸板 {} · 键盘背光 {}（热键更新） · Fn 锁 Raw {}",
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
        let win = if s.tray {
            format!("托盘托管 · {}", toggle(s.win_locked, "锁定", "关"))
        } else if self.opt.demo {
            toggle(s.win_locked, "模拟锁定", "模拟关闭")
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
        let mwh = |m| label(m, |v| format!("{v} mWh"));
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
                if s.battery_health_percent.is_some_and(|v| v > 100.) {
                    "校准差异可超过 100%".into()
                } else {
                    mwh(s.battery_full_mwh)
                },
                0,
                false,
            ),
            tile(
                "循环次数",
                label(s.battery_cycles, |v| format!("{v} 次")),
                "BatteryCycleCount",
                0,
                false,
            ),
            tile(
                "限充寄存器 (只读)",
                format!(
                    "{} / {} / {}",
                    s.charge_limit_min.map_or("未知".into(), |v| v.to_string()),
                    s.charge_limit_max.map_or("未知".into(), |v| v.to_string()),
                    s.charge_mode.map_or("未知".into(), |v| v.to_string())
                ),
                "MICP / MXCP / EBCM",
                1,
                false,
            ),
        ]
    }
    fn sensors(&self, s: &Snapshot) -> Vec<Tile> {
        let local = &self.session;
        vec![
            tile(
                "风扇 1 (Raw)",
                label(s.fan1_raw, |v| v.to_string()),
                "fan1Raw",
                0,
                false,
            ),
            tile(
                "风扇 2 (Raw)",
                label(s.fan2_raw, |v| v.to_string()),
                "fan2Raw",
                0,
                false,
            ),
            tile(
                "EC TSR4 (Raw)",
                label(s.ec_temp_raw, |v| v.to_string()),
                "ecTempRaw",
                0,
                false,
            ),
            tile(
                "ACPI TZ00",
                label(s.acpi_temp_c, |v| format!("{v:.1} °C")),
                "系统热区",
                0,
                false,
            ),
            tile(
                "Type-C VBUS (Raw)",
                label(s.type_c_vbus_raw, |v| v.to_string()),
                "typeCVbusRaw",
                0,
                false,
            ),
            tile(
                "摄像头连接",
                toggle(local.camera, "已连接", "未连接"),
                "PnP · 排除虚拟设备",
                0,
                false,
            ),
            tile(
                "Wi-Fi 连接",
                toggle(local.wifi_connected, "已连接", "未连接"),
                local.ssid.as_deref().unwrap_or("手动刷新可查询详情"),
                0,
                false,
            ),
            tile(
                "蓝牙适配器",
                toggle(local.bluetooth_present, "已检测", "未检测"),
                toggle(local.bluetooth, "已开启", "已关闭"),
                0,
                false,
            ),
        ]
    }
    fn matrix(&self) -> Vec<Tile> {
        let mut rows = vec![];
        let mut feature = |title: &str, read: bool, write: bool, reason: &str| {
            let (name, tone) = if write && self.enable() {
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
            let writable =
                c.is_some_and(|c| c.writable) && matches!(key, "mode" | "policy" | "dailySmooth");
            let reason = c
                .and_then(|c| c.reason.as_deref())
                .unwrap_or(if c.is_none() {
                    "服务未提供此能力"
                } else if writable {
                    "由服务校验权限并读回确认"
                } else {
                    "后端提供只读数据"
                });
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
            ("Win 键锁", s.win_locked.is_some(), true),
        ] {
            feature(
                title,
                ok,
                ok && can,
                if ok {
                    "Windows 当前交互会话"
                } else {
                    "未检测到可用的设备或托管端"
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
            enabled: self.enable(),
            hz: local.hz.unwrap_or(0) as i32,
            brightness: self.brightness.or(local.brightness).map_or(-1, i32::from),
            volume: self.volume.or(local.volume).map_or(-1, i32::from),
            muted: local.speaker_muted == Some(true),
            can_mute: self.command(Action::Mute, 0).is_some(),
            can_startup: self.command(Action::Startup, 0).is_some(),
            startup: local.startup == Some(true),
            can_auto: self.enable() && (p.auto_hz || local.rates.len() > 1),
            can_query: !opt.diagnostic,
            message: ss(&self.message),
        });
        let managed = opt.hosted(local.tray);
        ui.set_prefs(OptionsView {
            osd: p.osd,
            duration: p.duration as i32,
            auto_hz: p.auto_hz,
            frequency: p.frequency,
            close_tray: p.close_to_tray,
            can_park: !managed && !opt.isolated(),
            can_edit: !opt.diagnostic && self.device.stale.is_none(),
            caption: ss(if opt.demo {
                "演示偏好仅在内存中生效。关闭窗口即退出。"
            } else if opt.diagnostic {
                "只读诊断不保存偏好，也无法启动其他程序。"
            } else if managed {
                "主窗口按需运行，关闭即退出。Win 键锁和 OSD 由原生托盘负责。"
            } else {
                "独立运行。隐藏后左键托盘图标恢复，右键退出。Win 键锁需使用原生托盘。"
            }),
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
