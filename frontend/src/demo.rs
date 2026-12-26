//! All demo operations are in memory. No IPC, settings, registry or hardware handles.
use crate::{clock, device::Device, graph::History, protocol::*, session::Session};

pub const SCENARIOS: [&str; 12] = [
    "正常待机",
    "双烤 ~17 / 30 W",
    "下次切档读回失败",
    "只读受限",
    "模拟断线旧快照",
    "恢复重连",
    "全部不可用 (null)",
    "合法零值 0% / 0.0 W",
    "智能选档演示",
    "日用流畅演示",
    "模拟 0.4.0 后端",
    "模拟 0.3.1 后端",
];
pub const KEY_DEMOS: [(&str, u8); 7] = [
    ("触摸板关", 0x30),
    ("触摸板开", 0x31),
    ("背光关", 0x20),
    ("背光半亮", 0x21),
    ("背光高亮", 0x22),
    ("麦克风键", 0xA1),
    ("刷新率键", 0xA2),
];
pub const CORE: [(&str, &str); 8] = [
    ("mode", "性能档位"),
    ("policy", "选档策略"),
    ("dailySmooth", "日用流畅"),
    ("ac", "供电状态"),
    ("batteryPercent", "电量"),
    ("charging", "充电状态"),
    ("packageW", "封装功耗"),
    ("cpuMHz", "CPU 频率"),
];
pub const EXTRA: [(&str, &str); 8] = [
    ("cpuPercent", "CPU 负载"),
    ("batteryRateW", "电池功率"),
    ("fan1Raw", "风扇 1"),
    ("fan2Raw", "风扇 2"),
    ("ecTempRaw", "EC TSR4"),
    ("acpiTempC", "ACPI 温度"),
    ("typeCVbusRaw", "VBUS"),
    ("hotkeys", "固件热键"),
];
pub const FIRMWARE: [(&str, &str); 8] = [
    ("batteryDesignMWh", "设计容量"),
    ("batteryFullMWh", "满充容量"),
    ("batteryHealthPercent", "健康度"),
    ("batteryCycles", "循环次数"),
    ("chargeLimit", "固件限充"),
    ("touchpadEnabled", "触摸板"),
    ("fnLockRaw", "Fn 锁"),
    ("keyboardBacklight", "键盘背光"),
];
const DEMO_ID: &str = "d04e4000-2560-4035-8000-202612250002";
#[derive(Default)]
pub struct Demo {
    pub scene: usize,
    mismatch: bool,
    tick: u64,
    key_revision: u64,
    revision: u64,
}
impl Demo {
    pub fn select(
        &mut self,
        index: usize,
        d: &mut Device,
        local: &mut Session,
        graph: &mut History,
    ) {
        if index >= SCENARIOS.len() {
            return;
        }
        if index == 4 && d.snapshot.is_some() {
            d.stale = Some("模拟服务断线".into());
            d.hotkeys = false;
            return;
        }
        if index == 5 && d.stale.is_some() {
            d.stale = None;
            d.hotkeys = d.caps.get("hotkeys").is_some_and(|c| c.readable);
            d.feedback = "演示服务已重连，读数已刷新".into();
            d.failed = false;
            self.advance(d, graph);
            return;
        }
        self.scene = index;
        self.mismatch = index == 2;
        self.tick = 0;
        self.revision = self.revision.max(103) + 1;
        let mut s = Snapshot {
            service_version: Some(format!("{}-demo", env!("CARGO_PKG_VERSION"))),
            instance_id: DEMO_ID.into(),
            device_generation: Some(0),
            revision: self.revision,
            timestamp: clock::now(),
            model: Some("无界 14 MAX".into()),
            mode: Some(Mode::Balanced),
            policy: Some(if index == 8 {
                Policy::Smart
            } else {
                Policy::Manual
            }),
            smart_on_battery: Some(false),
            daily_smooth: Some(index == 9),
            ac: Some(true),
            battery_percent: Some(92),
            charging: Some(true),
            package_w: Some(if index == 1 { 17.0 } else { 6.4 }),
            cpu_percent: Some(if index == 1 { 99.0 } else { 14.2 }),
            cpu_mhz: Some(2180.),
            battery_rate_w: Some(15.4),
            fan1_raw: Some(0),
            fan2_raw: Some(0),
            ec_temp_raw: Some(42),
            acpi_temp_c: Some(34.2),
            type_c_vbus_raw: Some(0),
            battery_design_mwh: Some(69992),
            battery_full_mwh: Some(74332),
            battery_cycles: Some(12),
            battery_health_percent: Some(106.2),
            charge_limit_min: Some(0),
            charge_limit_max: Some(0),
            charge_mode: Some(0),
            touchpad_enabled: Some(true),
            fn_lock_raw: Some(0),
            keyboard_backlight: Some("low".into()),
            mode_error: None,
        };
        *local = Session {
            hz: Some(120),
            rates: vec![60, 120],
            resolution: Some((2880, 1800)),
            brightness: Some(75),
            volume: Some(42),
            speaker_muted: Some(false),
            mic_muted: Some(false),
            camera: Some(true),
            wifi_connected: Some(true),
            ssid: Some("Studio_5G".into()),
            wifi: Some(true),
            bluetooth: Some(false),
            bluetooth_present: Some(true),
            win_locked: Some(false),
            startup: Some(true),
            tray: false,
            ac: Some(true),
        };
        if index == 6 {
            s = Snapshot {
                device_generation: Some(0),
                instance_id: DEMO_ID.into(),
                revision: self.revision,
                timestamp: clock::now(),
                ..Snapshot::default()
            };
            *local = Session::default();
        }
        if index == 7 {
            s.ac = Some(false);
            s.battery_percent = Some(0);
            s.charging = Some(false);
            s.package_w = Some(0.);
            s.cpu_mhz = Some(0.);
            s.cpu_percent = Some(0.);
            s.battery_rate_w = Some(0.);
            s.ec_temp_raw = Some(0);
            s.acpi_temp_c = Some(0.);
            s.battery_design_mwh = Some(0);
            s.battery_full_mwh = Some(0);
            s.battery_cycles = Some(0);
            s.battery_health_percent = Some(0.);
            s.touchpad_enabled = Some(false);
            s.keyboard_backlight = Some("off".into());
            local.brightness = Some(0);
            local.volume = Some(0);
            local.camera = Some(false);
            local.ac = Some(false);
        }
        if index >= 10 {
            s.service_version = Some(
                if index == 10 {
                    "0.4.0-demo"
                } else {
                    "0.3.1-demo"
                }
                .into(),
            );
            s.battery_design_mwh = None;
            s.battery_full_mwh = None;
            s.battery_cycles = None;
            s.battery_health_percent = None;
            s.charge_limit_min = None;
            s.charge_limit_max = None;
            s.charge_mode = None;
            s.touchpad_enabled = None;
            s.keyboard_backlight = None;
            s.fn_lock_raw = None;
        }
        if index == 11 {
            s.cpu_percent = None;
            s.battery_rate_w = None;
            s.fan1_raw = None;
            s.fan2_raw = None;
            s.ec_temp_raw = None;
            s.acpi_temp_c = None;
            s.type_c_vbus_raw = None;
            s.policy = None;
            s.smart_on_battery = None;
            s.daily_smooth = None;
        }
        let mut caps = Caps::new();
        for (key, _) in CORE.into_iter().chain(EXTRA).chain(FIRMWARE) {
            if index >= 10 && FIRMWARE.iter().any(|v| v.0 == key)
                || index == 11
                    && (matches!(key, "policy" | "dailySmooth")
                        || key != "hotkeys" && EXTRA.iter().any(|v| v.0 == key))
            {
                continue;
            }
            let writable =
                matches!(key, "mode" | "dailySmooth" | "policy") && index != 3 && index != 6;
            caps.insert(
                key.into(),
                Capability {
                    readable: index != 6,
                    writable,
                    values: None,
                    reason: if writable {
                        None
                    } else if index == 6 {
                        Some("模拟读数不可用".into())
                    } else if index == 3 {
                        Some("当前 BIOS 未通过写入验证".into())
                    } else {
                        Some("仅允许观察，固件写入已禁用".into())
                    },
                },
            );
        }
        d.stale = None;
        d.pending = false;
        d.failed = false;
        d.last_key = None;
        d.feedback = match index {
            2 => "下一次切档将模拟 ReadbackMismatch",
            3 => "只读受限 · BIOS 未通过写入验证",
            6 => "读数不可用 · 暂停写入",
            _ => "",
        }
        .into();
        *graph = History::default();
        if index != 6 {
            for i in 0..59 {
                let watts = match index {
                    1 => 17. + (i as f64 * 0.7).sin() * 0.8,
                    7 => 0.,
                    _ => {
                        let t = i as f64;
                        let burst =
                            |center: f64, width: f64| (-((t - center) / width).powi(2)).exp();
                        5.2 + (t * 0.25).sin() * 1.4
                            + if i % 7 == 0 { 2.1 } else { 0. }
                            + 10.0 * burst(12.0, 1.9)
                            + 11.6 * burst(32.0, 2.8)
                            + 7.5 * burst(47.0, 1.6)
                    }
                };
                graph.push(Some(watts));
            }
        }
        graph.push(s.package_w);
        d.confirm(s, caps);
        d.hotkeys = index != 6;
    }
    pub fn advance(&mut self, d: &mut Device, graph: &mut History) {
        if !d.online() {
            return;
        }
        self.tick += 1;
        let Some(s) = d.snapshot.as_mut() else { return };
        self.revision += 1;
        s.revision = self.revision;
        s.timestamp = clock::now();
        if !matches!(self.scene, 6 | 7) {
            let t = self.tick as f64;
            let load = self.scene == 1 || self.scene == 8 && self.tick % 24 < 9;
            if self.scene == 8 && s.policy == Some(Policy::Smart) {
                if self.tick % 24 == 5 {
                    s.mode = Some(Mode::Performance)
                }
                if self.tick % 24 == 21 {
                    s.mode = Some(Mode::Balanced)
                }
            }
            let fast = s.mode == Some(Mode::Performance);
            let w = if load {
                if fast { 30. } else { 17. }
            } else {
                5.4 + 1.6 * (t * 0.57).sin()
                    + if self.tick.is_multiple_of(11) {
                        4.6
                    } else {
                        0.
                    }
            };
            s.package_w = Some(w + 0.65 * (t * 1.9).sin());
            if s.cpu_percent.is_some() {
                s.cpu_percent = Some(if load {
                    98.2 + (t * 0.3).cos()
                } else {
                    12. + 5.6 * (t * 0.4).sin()
                })
            }
            s.cpu_mhz = Some(if load {
                3650.
            } else {
                2100. + 240. * (t * 0.4).cos()
            });
        }
        graph.push(s.package_w);
    }
    pub fn apply(&mut self, d: &mut Device, c: Control) -> Result<()> {
        if !d.can_write(c) {
            return Err("演示能力不可写".into());
        }
        let s = d.snapshot.as_mut().unwrap();
        match c {
            Control::Mode(mode) => {
                if std::mem::take(&mut self.mismatch) {
                    return Err("ReadbackMismatch · 读回不符，未重试".into());
                }
                s.mode = Some(mode);
                if s.policy.is_some() {
                    s.policy = Some(Policy::Manual);
                    s.daily_smooth = Some(false);
                }
            }
            Control::Policy(p, b) => {
                s.policy = Some(p);
                s.smart_on_battery = Some(b);
                s.daily_smooth = Some(false);
            }
            Control::Daily(on) => {
                s.daily_smooth = Some(on);
                if on {
                    s.policy = Some(Policy::Manual);
                }
            }
        }
        self.revision += 1;
        s.revision = self.revision;
        Ok(())
    }
    pub fn hotkey(&mut self, d: &mut Device, index: usize) -> Option<Hotkey> {
        let code = KEY_DEMOS.get(index)?.1;
        let (_, action, state) = KEYS.iter().find(|x| x.0 == code).copied()?;
        self.key_revision += 1;
        let key = Hotkey {
            id: format!("{DEMO_ID}:{}", self.key_revision),
            timestamp: clock::now(),
            action: action.into(),
            state: state.map(str::to_owned),
            code,
        };
        d.last_key = Some(key.clone());
        if d.online()
            && self.scene < 10
            && self.scene != 6
            && let Some(s) = d.snapshot.as_mut()
        {
            if action == "touchpad" {
                s.touchpad_enabled = Some(code == 0x31)
            }
            if action == "keyboardBacklight" {
                s.keyboard_backlight = key.state.clone();
            }
        }
        Some(key)
    }
}
