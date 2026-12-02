using System;
using System.Threading;
using System.Threading.Tasks;

namespace MechrevoControl.Frontend
{
    public sealed class DemoDeviceClient : IDeviceClient
    {
        private const string DemoServiceVersion = AppInfo.Version + "-demo";
        private readonly object _gate = new object();
        private readonly string _instanceId = Guid.NewGuid().ToString();
        private Timer _timer;
        private long _revision = 1;
        private long _hotkeyRevision = 0;
        private bool _running;
        private bool _statusActive = true;
        private bool _forceReadbackFailure;
        private bool _dualBurnProfile;
        private int _tick;
        private DeviceClientState _state;

        public event EventHandler<DeviceClientState> StateChanged;
        public event EventHandler<HotkeyEventData> HotkeyReceived;

        public DemoDeviceClient()
        {
            _state = BuildInitialState();
        }

        private DeviceClientState BuildInitialState()
        {
            var caps = BuildCapabilities(modeWritable: true, modeReason: null, readable: true);
            var snap = new DeviceSnapshot
            {
                ServiceVersion = DemoServiceVersion,
                BatteryDesignMWh = 69992, BatteryFullMWh = 73746, BatteryHealthPercent = 105.4, BatteryCycles = 12, ChargeLimitMin = 0, ChargeLimitMax = 0, ChargeMode = 0, TouchpadEnabled = true, FnLockRaw = 1, KeyboardBacklight = "low",
                InstanceId = _instanceId,
                DeviceGeneration = 1,
                Revision = _revision,
                TimestampUtc = DateTime.UtcNow,
                TimestampRaw = DateTime.UtcNow.ToString("o"),
                Model = "WUJIE Series (演示数据)",
                Mode = "balanced",
                ModeError = null,
                Ac = true,
                BatteryPercent = 82,
                Charging = false,
                PackageW = 6.4,
                CpuMHz = 2100, CpuPercent = 12.5, BatteryRateW = 0, Fan1Raw = 0, Fan2Raw = 0, EcTempRaw = 42, AcpiTempC = 42.5, TypeCVbusRaw = 0, Policy = "manual", SmartOnBattery = false, DailySmooth = false
            };

            return new DeviceClientState
            {
                IsDemo = true,
                SourceLabel = "演示数据（未连接实机服务）",
                Phase = ConnectionPhase.Connected,
                IsSnapshotStale = false,
                HotkeyStreamAvailable = true,
                Snapshot = snap,
                Capabilities = caps,
                LastConfirmedAtUtc = DateTime.UtcNow
            };
        }

        private static DeviceCapabilities BuildCapabilities(bool modeWritable, string modeReason, bool readable)
        {
            var caps = new DeviceCapabilities();
            caps.All["mode"] = new FeatureCapability
            {
                Readable = readable,
                Writable = readable && modeWritable,
                Values = new string[] { "balanced", "performance" },
                Reason = readable ? modeReason : "演示：读数不可用"
            };
            caps.All["ac"] = new FeatureCapability
            {
                Readable = readable,
                Writable = false,
                Reason = readable ? null : "演示：读数不可用"
            };
            caps.All["batteryPercent"] = new FeatureCapability
            {
                Readable = readable,
                Writable = false,
                Reason = readable ? null : "演示：读数不可用"
            };
            caps.All["charging"] = new FeatureCapability
            {
                Readable = readable,
                Writable = false,
                Reason = readable ? null : "演示：读数不可用"
            };
            caps.All["packageW"] = new FeatureCapability
            {
                Readable = readable,
                Writable = false,
                Reason = readable ? null : "演示：读数不可用"
            };
            caps.All["cpuMHz"] = new FeatureCapability
            {
                Readable = readable,
                Writable = false,
                Reason = readable ? null : "演示：读数不可用"
            };
            caps.All["hotkeys"] = new FeatureCapability
            {
                Readable = true,
                Writable = false,
                Reason = null
            };
            foreach (string key in new string[] { "cpuPercent", "batteryRateW", "fan1Raw", "fan2Raw", "ecTempRaw", "acpiTempC", "typeCVbusRaw", "policy", "dailySmooth" }) caps.All[key] = new FeatureCapability { Readable = readable, Writable = readable && modeWritable && (key == "policy" || key == "dailySmooth") };
            foreach (string key in new string[] { "batteryDesignMWh", "batteryFullMWh", "batteryHealthPercent", "batteryCycles", "chargeLimit", "touchpadEnabled", "fnLockRaw", "keyboardBacklight" }) caps.All[key] = new FeatureCapability { Readable = readable, Writable = false };
            caps = caps.Clone();
            caps.Policy = caps.Get("policy"); caps.DailySmooth = caps.Get("dailySmooth");
            caps.CpuPercent = caps.Get("cpuPercent"); caps.BatteryRateW = caps.Get("batteryRateW"); caps.Fan1Raw = caps.Get("fan1Raw"); caps.Fan2Raw = caps.Get("fan2Raw"); caps.EcTempRaw = caps.Get("ecTempRaw"); caps.AcpiTempC = caps.Get("acpiTempC"); caps.TypeCVbusRaw = caps.Get("typeCVbusRaw");
            caps.Mode = caps.Get("mode");
            caps.Ac = caps.Get("ac");
            caps.BatteryPercent = caps.Get("batteryPercent");
            caps.Charging = caps.Get("charging");
            caps.PackageW = caps.Get("packageW");
            caps.CpuMHz = caps.Get("cpuMHz");
            caps.Hotkeys = caps.Get("hotkeys");
            return caps;
        }

        public DeviceClientState GetState()
        {
            lock (_gate)
            {
                return _state.Clone();
            }
        }

        public void Start()
        {
            lock (_gate)
            {
                if (_running)
                {
                    return;
                }
                _running = true;
                _timer = new Timer(OnTick, null, _statusActive ? 1500 : Timeout.Infinite, 2000);
            }
            RaiseStateChanged();
        }

        public void SetStatusSubscriptionActive(bool active)
        {
            lock (_gate)
            {
                if (_statusActive == active) return;
                _statusActive = active;
                if (_timer != null) _timer.Change(active ? 0 : Timeout.Infinite, 2000);
            }
        }

        public void Stop()
        {
            lock (_gate)
            {
                _running = false;
                if (_timer != null)
                {
                    _timer.Dispose();
                    _timer = null;
                }
            }
        }

        public void Dispose()
        {
            Stop();
        }

        public async Task RefreshNowAsync(CancellationToken cancellationToken)
        {
            await Task.Delay(120, cancellationToken).ConfigureAwait(false);
            lock (_gate)
            {
                if (_state.Phase != ConnectionPhase.Connected)
                {
                    _state.LastError = new IpcError { Code = "ServiceOffline", Message = "演示连接处于断开状态" };
                    RaiseStateChangedLocked();
                    return;
                }
                if (_state.Snapshot != null)
                {
                    _state.Snapshot.Revision = ++_revision;
                    _state.Snapshot.TimestampUtc = DateTime.UtcNow;
                    _state.Snapshot.TimestampRaw = DateTime.UtcNow.ToString("o");
                    _state.LastConfirmedAtUtc = DateTime.UtcNow;
                    _state.IsSnapshotStale = false;
                    _state.StaleReason = null;
                }
                RaiseStateChangedLocked();
            }
        }

        public Task<PolicySwitchResult> SetPerformancePolicyAsync(string policy, bool smartOnBattery, CancellationToken ct)
        {
            ct.ThrowIfCancellationRequested(); lock (_gate) {
                if (policy != "manual" && policy != "smart") return Task.FromResult(new PolicySwitchResult { ErrorCode = "InvalidRequest" });
                if (_state.Phase != ConnectionPhase.Connected || _state.Capabilities.Policy == null || !_state.Capabilities.Policy.Writable) return Task.FromResult(new PolicySwitchResult { ErrorCode = "CapabilityUnavailable", ErrorMessage = "需 0.4.0 及以上后端服务" });
                _state.Snapshot.Policy = policy; _state.Snapshot.SmartOnBattery = smartOnBattery; _state.Snapshot.DailySmooth = false; RaiseStateChangedLocked();
                return Task.FromResult(new PolicySwitchResult { Success = true, Policy = policy, SmartOnBattery = smartOnBattery, Mode = _state.Snapshot.Mode });
            }
        }
        public Task<DailySmoothResult> SetDailySmoothAsync(bool enabled, CancellationToken ct)
        {
            ct.ThrowIfCancellationRequested(); lock (_gate) {
                if (_state.Phase != ConnectionPhase.Connected || _state.Capabilities.DailySmooth == null || !_state.Capabilities.DailySmooth.Writable) return Task.FromResult(new DailySmoothResult { ErrorCode = "CapabilityUnavailable", ErrorMessage = "需 0.4.0 及以上后端服务" });
                _state.Snapshot.DailySmooth = enabled; if (enabled) _state.Snapshot.Policy = "manual"; RaiseStateChangedLocked(); return Task.FromResult(new DailySmoothResult { Success = true, DailySmooth = enabled });
            }
        }
        public void SimulateLegacy04()
        {
            SetScenarioNormal(false);
            lock (_gate) {
                _state.Snapshot.ServiceVersion = "0.4.0-demo";
                _state.Snapshot.BatteryDesignMWh = null; _state.Snapshot.BatteryFullMWh = null; _state.Snapshot.BatteryHealthPercent = null; _state.Snapshot.BatteryCycles = null; _state.Snapshot.ChargeLimitMin = null; _state.Snapshot.ChargeLimitMax = null; _state.Snapshot.ChargeMode = null; _state.Snapshot.TouchpadEnabled = null; _state.Snapshot.FnLockRaw = null; _state.Snapshot.KeyboardBacklight = null;
                foreach (string key in new string[] { "batteryDesignMWh", "batteryFullMWh", "batteryHealthPercent", "batteryCycles", "chargeLimit", "touchpadEnabled", "fnLockRaw", "keyboardBacklight" }) _state.Capabilities.All.Remove(key);
                _state.Capabilities = _state.Capabilities.Clone(); RaiseStateChangedLocked();
            }
        }
        public void SimulateLegacy()
        {
            SimulateLegacy04();
            lock (_gate) {
                _state.Snapshot.ServiceVersion = "0.3.1-demo"; _state.Snapshot.CpuPercent = null; _state.Snapshot.BatteryRateW = null; _state.Snapshot.Fan1Raw = null; _state.Snapshot.Fan2Raw = null; _state.Snapshot.EcTempRaw = null; _state.Snapshot.AcpiTempC = null; _state.Snapshot.TypeCVbusRaw = null; _state.Snapshot.Policy = null; _state.Snapshot.SmartOnBattery = null; _state.Snapshot.DailySmooth = null;
                foreach (string key in new string[] { "cpuPercent", "batteryRateW", "fan1Raw", "fan2Raw", "ecTempRaw", "acpiTempC", "typeCVbusRaw", "policy", "dailySmooth" }) _state.Capabilities.All.Remove(key);
                _state.Capabilities = _state.Capabilities.Clone(); RaiseStateChangedLocked();
            }
        }

        public async Task<ModeSwitchResult> SetPerformanceModeAsync(string targetMode, CancellationToken cancellationToken)
        {
            if (!string.Equals(targetMode, "balanced", StringComparison.Ordinal) &&
                !string.Equals(targetMode, "performance", StringComparison.Ordinal))
            {
                return new ModeSwitchResult
                {
                    Success = false,
                    ErrorCode = "InvalidRequest",
                    ErrorMessage = "仅支持 balanced 或 performance 档位。"
                };
            }

            await Task.Delay(320, cancellationToken).ConfigureAwait(false);

            lock (_gate)
            {
                if (_state.Phase != ConnectionPhase.Connected)
                {
                    var err = new IpcError { Code = "ServiceOffline", Message = "Demo service disconnected" };
                    _state.LastError = err;
                    RaiseStateChangedLocked();
                    return new ModeSwitchResult
                    {
                        Success = false,
                        ErrorCode = "ServiceOffline",
                        ErrorMessage = Formatting.FormatIpcError("ServiceOffline", err.Message),
                        OutcomeUnknown = true
                    };
                }

                FeatureCapability modeCap = _state.Capabilities != null ? _state.Capabilities.Mode : null;
                if (modeCap == null || !modeCap.Writable)
                {
                    string reason = modeCap != null && !string.IsNullOrEmpty(modeCap.Reason)
                        ? modeCap.Reason
                        : "Write path unverified";
                    var err = new IpcError { Code = "CapabilityUnavailable", Message = reason };
                    _state.LastError = err;
                    RaiseStateChangedLocked();
                    return new ModeSwitchResult
                    {
                        Success = false,
                        ErrorCode = "CapabilityUnavailable",
                        ErrorMessage = Formatting.FormatIpcError("CapabilityUnavailable", reason)
                    };
                }

                string currentMode = _state.Snapshot != null ? _state.Snapshot.Mode : "balanced";
                if (_forceReadbackFailure)
                {
                    _forceReadbackFailure = false;
                    string actual = string.IsNullOrEmpty(currentMode) ? "balanced" : currentMode;
                    var err = new IpcError
                    {
                        Code = "ReadbackMismatch",
                        Message = "Requested " + targetMode + ", read back " + actual
                    };
                    _state.LastError = err;
                    if (_state.Snapshot != null)
                    {
                        _state.Snapshot.Revision = ++_revision;
                        _state.Snapshot.TimestampUtc = DateTime.UtcNow;
                    }
                    RaiseStateChangedLocked();
                    return new ModeSwitchResult
                    {
                        Success = false,
                        ConfirmedMode = actual,
                        ErrorCode = "ReadbackMismatch",
                        ErrorMessage = Formatting.FormatIpcError("ReadbackMismatch", err.Message)
                    };
                }

                if (_state.Snapshot != null)
                {
                    _state.Snapshot.Mode = targetMode;
                    _state.Snapshot.ModeError = null;
                    _state.Snapshot.Revision = ++_revision;
                    _state.Snapshot.TimestampUtc = DateTime.UtcNow;
                    _state.Snapshot.TimestampRaw = DateTime.UtcNow.ToString("o");
                    ApplySimulatedTelemetryLocked();
                }
                _state.LastError = null;
                _state.LastConfirmedAtUtc = DateTime.UtcNow;
                RaiseStateChangedLocked();

                return new ModeSwitchResult
                {
                    Success = true,
                    ConfirmedMode = targetMode
                };
            }
        }

        public void SetScenarioNormal(bool dualBurnReference)
        {
            lock (_gate)
            {
                _forceReadbackFailure = false;
                _dualBurnProfile = dualBurnReference;
                _state.Phase = ConnectionPhase.Connected;
                _state.IsSnapshotStale = false;
                _state.StaleReason = null;
                _state.LastError = null;
                _state.HotkeyStreamAvailable = true;
                _state.HotkeyStreamReason = null;
                _state.Capabilities = BuildCapabilities(true, null, true);
                if (_state.Snapshot == null)
                {
                    _state.Snapshot = BuildInitialState().Snapshot;
                }
                _state.Snapshot.ServiceVersion = DemoServiceVersion;
                _state.Snapshot.BatteryDesignMWh = 69992; _state.Snapshot.BatteryFullMWh = 73746; _state.Snapshot.BatteryHealthPercent = 105.4; _state.Snapshot.BatteryCycles = 12; _state.Snapshot.ChargeLimitMin = 0; _state.Snapshot.ChargeLimitMax = 0; _state.Snapshot.ChargeMode = 0; _state.Snapshot.TouchpadEnabled = true; _state.Snapshot.FnLockRaw = 1; _state.Snapshot.KeyboardBacklight = "low";
                _state.Snapshot.CpuPercent = 12.5; _state.Snapshot.BatteryRateW = 0; _state.Snapshot.Fan1Raw = 0; _state.Snapshot.Fan2Raw = 0; _state.Snapshot.EcTempRaw = 42; _state.Snapshot.AcpiTempC = 42.5; _state.Snapshot.TypeCVbusRaw = 0; _state.Snapshot.Policy = "manual"; _state.Snapshot.SmartOnBattery = false; _state.Snapshot.DailySmooth = false;
                _state.Snapshot.Model = "WUJIE Series (演示数据)";
                if (string.IsNullOrEmpty(_state.Snapshot.Mode))
                {
                    _state.Snapshot.Mode = "balanced";
                }
                _state.Snapshot.Ac = true;
                _state.Snapshot.BatteryPercent = 82;
                _state.Snapshot.Charging = false;
                ApplySimulatedTelemetryLocked();
                _state.Snapshot.Revision = ++_revision;
                _state.Snapshot.TimestampUtc = DateTime.UtcNow;
                _state.LastConfirmedAtUtc = DateTime.UtcNow;
                RaiseStateChangedLocked();
            }
        }

        public void SetScenarioReadbackFailure()
        {
            lock (_gate)
            {
                _state.Phase = ConnectionPhase.Connected;
                _state.IsSnapshotStale = false;
                _state.Capabilities = BuildCapabilities(true, null, true);
                _forceReadbackFailure = true;
                RaiseStateChangedLocked();
            }
        }

        public void SetScenarioReadOnly()
        {
            lock (_gate)
            {
                _forceReadbackFailure = false;
                _state.Phase = ConnectionPhase.Connected;
                _state.IsSnapshotStale = false;
                _state.Capabilities = BuildCapabilities(false, "Firmware writes require Dove4 Rev05 (演示只读)", true);
                _state.LastError = null;
                RaiseStateChangedLocked();
            }
        }

        public void SimulateDisconnect()
        {
            lock (_gate)
            {
                _state.Phase = ConnectionPhase.Disconnected;
                _state.IsSnapshotStale = _state.Snapshot != null;
                _state.StaleReason = "演示断线：已保留最后一次确认的快照";
                _state.HotkeyStreamAvailable = false;
                _state.HotkeyStreamReason = "演示断线：热键订阅已停止";
                _state.LastError = new IpcError { Code = "ServiceOffline", Message = "Simulated disconnect" };
                RaiseStateChangedLocked();
            }
        }

        public void SimulateReconnect()
        {
            lock (_gate)
            {
                _state.Phase = ConnectionPhase.Connected;
                _state.IsSnapshotStale = false;
                _state.StaleReason = null;
                _state.LastError = null;
                _state.HotkeyStreamAvailable = true;
                _state.HotkeyStreamReason = null;
                if (_state.Snapshot != null)
                {
                    _state.Snapshot.Revision = ++_revision;
                    _state.Snapshot.TimestampUtc = DateTime.UtcNow;
                    ApplySimulatedTelemetryLocked();
                }
                _state.LastConfirmedAtUtc = DateTime.UtcNow;
                RaiseStateChangedLocked();
            }
        }

        public void SetScenarioAllUnknown()
        {
            lock (_gate)
            {
                _forceReadbackFailure = false;
                _state.Phase = ConnectionPhase.Connected;
                _state.IsSnapshotStale = false;
                _state.StaleReason = null;
                _state.Capabilities = BuildCapabilities(false, "Reading unavailable", false);
                _state.Snapshot = new DeviceSnapshot
                {
                    ServiceVersion = DemoServiceVersion,
                    InstanceId = _instanceId,
                    DeviceGeneration = 1,
                    Revision = ++_revision,
                    TimestampUtc = DateTime.UtcNow,
                    Model = null,
                    Mode = null,
                    ModeError = "固件档位读取不可用",
                    Ac = null,
                    BatteryPercent = null,
                    Charging = null,
                    PackageW = null,
                    CpuMHz = null
                };
                _state.LastConfirmedAtUtc = DateTime.UtcNow;
                RaiseStateChangedLocked();
            }
        }

        public void SetScenarioZeroValues()
        {
            lock (_gate)
            {
                _forceReadbackFailure = false;
                _state.Phase = ConnectionPhase.Connected;
                _state.IsSnapshotStale = false;
                _state.StaleReason = null;
                _state.Capabilities = BuildCapabilities(true, null, true);
                _state.Snapshot = new DeviceSnapshot
                {
                    ServiceVersion = DemoServiceVersion,
                    InstanceId = _instanceId,
                    DeviceGeneration = 1,
                    Revision = ++_revision,
                    TimestampUtc = DateTime.UtcNow,
                    BatteryDesignMWh = 0, BatteryFullMWh = 0, BatteryHealthPercent = 0, BatteryCycles = 0, ChargeLimitMin = 0, ChargeLimitMax = 0, ChargeMode = 0, TouchpadEnabled = false, FnLockRaw = 0, KeyboardBacklight = "off",
                    Model = "WUJIE Series (演示零值)",
                    Mode = "balanced",
                    Ac = false,
                    BatteryPercent = 0,
                    Charging = false,
                    PackageW = 0.0,
                    CpuMHz = 0
                };
                _state.LastConfirmedAtUtc = DateTime.UtcNow;
                RaiseStateChangedLocked();
            }
        }

        public void EmitDemoHotkey(string action, string state, int code)
        {
            long rev;
            lock (_gate)
            {
                if (_state.Phase != ConnectionPhase.Connected)
                {
                    return;
                }
                rev = ++_hotkeyRevision;
            }

            var evt = new HotkeyEventData
            {
                Id = _instanceId + ":" + rev,
                TimestampUtc = DateTime.UtcNow,
                TimestampRaw = DateTime.UtcNow.ToString("o"),
                Action = action,
                State = state,
                Code = code,
                InstanceId = _instanceId,
                Revision = rev
            };
            EventHandler<HotkeyEventData> handler = HotkeyReceived;
            if (handler != null)
            {
                handler(this, evt);
            }
        }

        private void OnTick(object state)
        {
            lock (_gate)
            {
                if (!_running || !_statusActive || _state.Phase != ConnectionPhase.Connected || _state.Snapshot == null)
                {
                    return;
                }
                if (!_state.Snapshot.PackageW.HasValue && !_state.Snapshot.CpuMHz.HasValue)
                {
                    return;
                }
                if (_state.Snapshot.BatteryPercent == 0 && _state.Snapshot.PackageW == 0.0)
                {
                    // Keep zero-value test snapshot stable until user switches scenarios.
                    _state.Snapshot.Revision = ++_revision;
                    _state.Snapshot.TimestampUtc = DateTime.UtcNow;
                    _state.LastConfirmedAtUtc = DateTime.UtcNow;
                    RaiseStateChangedLocked();
                    return;
                }

                _tick++;
                ApplySimulatedTelemetryLocked();
                _state.Snapshot.Revision = ++_revision;
                _state.Snapshot.TimestampUtc = DateTime.UtcNow;
                _state.Snapshot.TimestampRaw = DateTime.UtcNow.ToString("o");
                _state.LastConfirmedAtUtc = DateTime.UtcNow;
                RaiseStateChangedLocked();
            }
        }

        private void ApplySimulatedTelemetryLocked()
        {
            if (_state.Snapshot == null)
            {
                return;
            }
            bool isPerf = string.Equals(_state.Snapshot.Mode, "performance", StringComparison.Ordinal);
            double wave = Math.Sin(_tick * 0.7) * 0.4;
            if (_dualBurnProfile)
            {
                _state.Snapshot.PackageW = Math.Round((isPerf ? 29.9 : 17.1) + wave, 2);
                _state.Snapshot.CpuMHz = Math.Round((isPerf ? 1970 : 1280) + wave * 35);
            }
            else
            {
                _state.Snapshot.PackageW = Math.Round((isPerf ? 8.8 : 5.2) + wave, 2);
                _state.Snapshot.CpuMHz = Math.Round((isPerf ? 2600 : 1900) + wave * 120);
            }
        }

        private void RaiseStateChanged()
        {
            DeviceClientState copy;
            lock (_gate)
            {
                copy = _state.Clone();
            }
            EventHandler<DeviceClientState> handler = StateChanged;
            if (handler != null)
            {
                handler(this, copy);
            }
        }

        private void RaiseStateChangedLocked()
        {
            DeviceClientState copy = _state.Clone();
            EventHandler<DeviceClientState> handler = StateChanged;
            if (handler != null)
            {
                handler(this, copy);
            }
        }
    }
}
