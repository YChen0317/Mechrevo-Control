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
// Keep protocol diagnostics intact for the report and translate at the UI boundary.
fn explanation(message: &str) -> &str {
    let message = message.strip_prefix("未确认 · ").unwrap_or(message);
    let message = message.strip_suffix(" · 未重试").unwrap_or(message);
    let code = message.split_once(" · ").map_or(message, |(code, _)| code);
    if message.contains("Daily Smooth backup") {
        return "日用流畅的备份缺失或无法安全读取";
    }
    if message.contains("Daily Smooth rollback") {
        return "日用流畅的原设置可能尚未恢复，备份已保留";
    }
    match code {
        "ServiceOffline" | "服务断线" => "无法连接设备服务",
        "Busy" | "Device is busy or the preflight state changed" => "设备正忙或状态已改变",
        "AccessDenied" | "Interactive client required" => "当前用户没有操作权限",
        "CapabilityUnavailable" | "Verified Dove4 Rev05 and a readable device are required" => {
            "设备不可用或 BIOS 版本不受支持"
        }
        "Timeout" | "Outcome unknown. Refresh before making a new request." => "等待设备响应超时",
        "ReadbackMismatch" | "Requested state was not confirmed by readback" => {
            "设备返回的状态与所选设置不一致"
        }
        "VersionMismatch" => "控制台与设备服务版本不兼容",
        "InvalidRequest"
        | "IPC v1 数据无效"
        | "管道传输不完整"
        | "订阅类型不匹配"
        | "订阅未确认" => "无法获取有效的设备数据",
        "管道帧超长或超时" => "设备响应异常或超时",
        "Reading unavailable" => "暂时无法读取",
        "Firmware mode unavailable" => "无法读取当前档位",
        "OEM hotkey event source unavailable" => "无法接收设备热键",
        "Smart stopped: device or backup state unavailable" => "设备或备份不可用，智能选档已停止",
        "Smart demand did not match firmware readback" => "设备没有切换到所需档位",
        "Smart stopped after three firmware readback mismatches" => {
            "连续三次切档未确认，智能选档已停止"
        }
        "Smart stopped because the firmware outcome is unknown" => "无法确认档位，智能选档已停止",
        "KEEP_READ_ONLY: WMDA has no zero guard. Charge mode is read-only." => {
            "为防止意外更改充电限制，仅支持查看"
        }
        "KEEP_READ_ONLY: touchpad persistence unverified" => "无法确认触摸板设置是否能保存",
        "KEEP_READ_ONLY: polarity unverified" => "无法确认锁定状态，仅显示原始值",
        "KEEP_READ_ONLY: hotkey events only. The getter mutates EC state." => {
            "仅显示最近一次热键设置的亮度"
        }
        "同一修订的控制状态冲突，等待重新确认" => "设备返回的状态不一致",
        "服务实例已改变，等待重新确认" => "设备服务已重启",
        _ => message.split_once(" (0x").map_or(message, |(text, _)| text),
    }
}
fn last_update(timestamp: &str) -> String {
    match timestamp.get(..19) {
        Some(t) if t.as_bytes()[10] == b'T' => format!("{} UTC", t.replace('T', " ")),
        _ => "时间未知".into(),
    }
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
fn tile(title: &str, value: impl AsRef<str>, note: impl AsRef<str>, tone: i32) -> Tile {
    Tile {
        title: ss(title),
        value: ss(value),
        note: ss(note),
        tone,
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
        _ => ("已收到按键，状态未知", -1, 0),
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
        self.device.online()
            && !self.device.failed
            && !self.opt.diagnostic
            && self.device.caps.values().any(|cap| cap.writable)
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
    pub fn command(&self, a: Action) -> Option<Command> {
        if !self.enable() {
            return None;
        }
        let kind = match a {
            Action::WinKey => Switch::WinKey,
            Action::Startup => Switch::Startup,
            _ => return None,
        };
        let cmd = Command::Set(kind, !self.session.toggled(kind)?);
        (!self.busy[cmd.slot()]).then_some(cmd)
    }
    fn status(&self, s: &Snapshot) -> Status {
        let d = &self.device;
        let stale = d.stale.is_some() && d.snapshot.is_some();
        let on = d.online();
        let opt = &self.opt;
        let mut banner = vec![];
        if opt.diagnostic {
            banner.push("只读诊断模式下无法更改设置。".to_owned())
        }
        if let Some(reason) = &d.stale {
            let why = explanation(reason);
            banner.insert(
                0,
                if stale {
                    format!(
                        "{why}。上次更新于 {}，暂时无法更改设置。",
                        last_update(&s.timestamp)
                    )
                } else {
                    format!("{why}，请检查服务后刷新。")
                },
            );
        }
        let mode = s.mode.map_or("未知", Mode::label);
        let feedback = if d.pending {
            "正在确认设置…".into()
        } else if d.failed {
            explanation(&d.feedback).to_owned()
        } else if !on {
            "连接恢复后即可切换".into()
        } else if opt.diagnostic {
            "只读诊断模式下无法切换".into()
        } else if let Some(reason) = s
            .mode_error
            .as_ref()
            .or_else(|| d.caps.get("mode").and_then(|c| c.reason.as_ref()))
        {
            explanation(reason).to_owned()
        } else if !self.enable() {
            "当前设备不允许更改设置".into()
        } else if s.mode.is_none() {
            "无法读取当前档位".into()
        } else {
            format!("已确认{mode}模式")
        };
        if d.failed {
            banner.push(format!("{feedback}。请刷新确认后再更改设置。"));
        } else if on && !opt.diagnostic && !d.pending && !self.enable() {
            banner.push(format!("只读 · {feedback}"));
        }
        let smart = s.policy == Some(Policy::Smart);
        Status {
            model: ss(s.model.as_deref().unwrap_or("型号未知")),
            subtitle: ss(if opt.diagnostic {
                "只读诊断"
            } else if opt.demo {
                "演示模式"
            } else {
                ""
            }),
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
                "已连接"
            } else if stale {
                "正在重连"
            } else {
                "未连接"
            }),
            online: on,
            stale,
            banner: ss(banner.join("  /  ")),
            hosted: self.session.tray,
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
            format!("最近热键 · {} {}", o.title, o.value)
        } else {
            "最近热键 · 暂无记录".into()
        };
        Metrics {
            watts: ss(label(s.package_w, |v| format!("{v:.1} W"))),
            cpu: ss(format!(
                "CPU {}",
                label(s.cpu_percent, |v| format!("{v:.1}%"))
            )),
            mhz: ss(label(s.cpu_mhz, mhz)),
            range: ss(label(self.history.range(), |(n, lo, hi)| {
                format!("最近 {n} 次读数 · {lo:.1}–{hi:.1} W")
            })),
            y_17: self.history.y(17.),
            y_30: self.history.y(30.),
            source: ss(toggle(s.ac, "已接通电源", "电池供电")),
            percent: ss(label(s.battery_percent, |v| format!("{v}%"))),
            battery: s.battery_percent.map_or(-1, i32::from),
            rate: ss(s.battery_rate_w.map_or_else(
                || toggle(s.charging, "充电中", "未充电"),
                |w| {
                    if w > 0. {
                        format!("+{w:.1} W 充电中")
                    } else if w < 0. {
                        format!("{w:.1} W 放电中")
                    } else {
                        "0.0 W 未充电".into()
                    }
                },
            )),
            temp: ss(label(s.acpi_temp_c, |v| format!("{v:.1} °C"))),
            firmware: ss(format!(
                "触摸板 {} · 键盘背光 {} · Fn 锁原始值 {}",
                toggle(s.touchpad_enabled, "开启", "关闭"),
                backlight(s.keyboard_backlight.as_deref()),
                label(s.fn_lock_raw, |n| n.to_string())
            )),
            health: ss(s
                .battery_health_percent
                .map_or("健康度不可用".into(), |v| format!("健康度 {v:.1}%"))),
            stream: ss(if d.hotkeys {
                "热键可用"
            } else {
                "热键不可用"
            }),
            hot: d.hotkeys,
            key: ss(key),
        }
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
            ),
            tile(
                "满充容量",
                wh(s.battery_full_mwh),
                if s.battery_health_percent.is_some_and(|v| v > 100.) {
                    "校准可超 100%".into()
                } else {
                    mwh(s.battery_full_mwh)
                },
                0,
            ),
            tile(
                "循环次数",
                label(s.battery_cycles, |v| format!("{v} 次")),
                "累计充放电",
                0,
            ),
            tile(
                "充电限制",
                format!(
                    "{} / {} / {}",
                    s.charge_limit_min.map_or("未知".into(), |v| v.to_string()),
                    s.charge_limit_max.map_or("未知".into(), |v| v.to_string()),
                    s.charge_mode.map_or("未知".into(), |v| v.to_string())
                ),
                "下限 / 上限 / 模式",
                1,
            ),
        ]
    }
    fn sensors(&self, s: &Snapshot) -> Vec<Tile> {
        let local = &self.session;
        vec![
            tile("风扇 1", label(s.fan1_raw, |v| v.to_string()), "原始值", 0),
            tile("风扇 2", label(s.fan2_raw, |v| v.to_string()), "原始值", 0),
            tile(
                "温度传感器",
                label(s.ec_temp_raw, |v| v.to_string()),
                "原始值",
                0,
            ),
            tile(
                "系统温度",
                label(s.acpi_temp_c, |v| format!("{v:.1} °C")),
                "温度读数",
                0,
            ),
            tile(
                "USB-C 供电",
                label(s.type_c_vbus_raw, |v| v.to_string()),
                "原始值",
                0,
            ),
            tile(
                "摄像头连接",
                toggle(local.camera, "已连接", "未连接"),
                "不含虚拟摄像头",
                0,
            ),
            tile(
                "Wi-Fi 连接",
                toggle(local.wifi_connected, "已连接", "未连接"),
                local.ssid.as_deref().unwrap_or("手动刷新可查询详情"),
                0,
            ),
            tile(
                "蓝牙适配器",
                toggle(local.bluetooth_present, "已检测", "未检测"),
                toggle(local.bluetooth, "已开启", "已关闭"),
                0,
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
            rows.push(tile(title, name, reason, tone));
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
                    "当前服务不支持此功能"
                } else if writable {
                    "可在控制台更改，设备确认后生效"
                } else {
                    "仅支持查看"
                });
            feature(title, readable, writable, explanation(reason));
        }
        let s = &self.session;
        let mute = |value| toggle(value, "已静音", "未静音");
        let radio = |value| toggle(value, "已打开", "已关闭");
        let percent = |value| label(value, |n: u8| format!("{n}%"));
        for (title, ok, can, detail) in [
            (
                "屏幕亮度",
                s.brightness.is_some(),
                false,
                percent(s.brightness),
            ),
            (
                "扬声器",
                s.volume.is_some() || s.speaker_muted.is_some(),
                false,
                format!("音量 {} · {}", percent(s.volume), mute(s.speaker_muted)),
            ),
            ("麦克风", s.mic_muted.is_some(), false, mute(s.mic_muted)),
            (
                "刷新率",
                s.hz.is_some(),
                s.rates.len() >= 2,
                format!(
                    "{} · {}",
                    label(s.resolution, |(w, h)| format!("{w} × {h}")),
                    label(s.hz, |hz| format!("{hz} Hz"))
                ),
            ),
            (
                "Wi-Fi",
                s.wifi.is_some() || s.wifi_connected.is_some(),
                false,
                format!(
                    "无线电{} · {}",
                    radio(s.wifi),
                    toggle(s.wifi_connected, "已连接", "未连接")
                ),
            ),
            (
                "蓝牙",
                s.bluetooth.is_some() || s.bluetooth_present.is_some(),
                false,
                format!(
                    "{} · {}",
                    toggle(s.bluetooth_present, "已检测到适配器", "未检测到适配器"),
                    radio(s.bluetooth)
                ),
            ),
            (
                "摄像头",
                s.camera.is_some(),
                false,
                toggle(s.camera, "已连接", "未连接"),
            ),
            (
                "Win 键锁",
                s.win_locked.is_some(),
                true,
                toggle(s.win_locked, "已锁定", "未锁定"),
            ),
        ] {
            feature(
                title,
                ok,
                ok && can,
                if ok {
                    &detail
                } else {
                    "未检测到可用的设备或托管端"
                },
            );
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
        sync_list(ui.get_health(), self.health(s), |m| ui.set_health(m));
        sync_list(ui.get_sensors(), self.sensors(s), |m| ui.set_sensors(m));
        sync_list(ui.get_capabilities(), self.matrix(), |m| {
            ui.set_capabilities(m)
        });
        ui.set_scene(self.scene as i32);
        ui.set_report(ss(&self.report));
        ui.set_dock(Dock {
            hz: local.hz.unwrap_or(0) as i32,
            locked: local.win_locked == Some(true),
            lock_known: local.win_locked.is_some(),
            can_lock: self.command(Action::WinKey).is_some(),
            can_startup: self.command(Action::Startup).is_some(),
            startup: local.startup == Some(true),
            can_auto: self.enable() && (p.auto_hz || local.rates.len() > 1),
            message: ss(explanation(&self.message)),
        });
        let managed = opt.hosted(local.tray);
        ui.set_prefs(OptionsView {
            osd: p.osd,
            duration: p.duration as i32,
            auto_hz: p.auto_hz,
            frequency: p.frequency,
            close_tray: p.close_to_tray,
            can_park: !managed && !opt.isolated() && self.enable(),
            can_edit: self.enable(),
            caption: ss(if opt.demo {
                "关闭演示窗口后将丢弃更改。"
            } else if opt.diagnostic {
                "只读诊断模式不保存设置。"
            } else if managed {
                "关闭窗口后，托盘图标和热键提示仍可使用。"
            } else {
                "单击托盘图标重新打开窗口，右键单击可退出。"
            }),
        });
    }
    #[cfg(any(windows, test))]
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

#[cfg(test)]
mod tests {
    use super::explanation;
    #[test]
    fn display_errors_explain_the_cause_without_protocol_codes() {
        assert_eq!(
            explanation("ServiceOffline · The system cannot find the file specified. (0x80070002)"),
            "无法连接设备服务"
        );
        assert_eq!(
            explanation("未确认 · ReadbackMismatch · 写入回复与请求不符 · 未重试"),
            "设备返回的状态与所选设置不一致"
        );
        assert!(explanation("ReadbackMismatch · Daily Smooth rollback unconfirmed. The original backup has been retained.").contains("备份已保留"));
        assert!(explanation("CapabilityUnavailable · Daily Smooth backup missing, corrupt or unsafe. Inspect the protected store.").contains("备份缺失"));
        assert_eq!(
            explanation("KEEP_READ_ONLY: polarity unverified"),
            "无法确认锁定状态，仅显示原始值"
        );
        assert_eq!(
            explanation("当前 BIOS 未通过写入验证"),
            "当前 BIOS 未通过写入验证"
        );
    }
}
