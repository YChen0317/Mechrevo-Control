using System;
using System.Threading;
using System.Threading.Tasks;

namespace MechrevoControl.Frontend
{
    public sealed class DemoDeviceClient : IDeviceClient
    {
        private readonly object _gate = new object();
        private readonly string _instanceId = Guid.NewGuid().ToString();
        private Timer _timer;
        private long _revision = 1;
        private long _hotkeyRevision = 0;
        private bool _running;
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
                ServiceVersion = "0.3.1-demo",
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
                CpuMHz = 2100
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
                _timer = new Timer(OnTick, null, 1500, 2000);
            }
            RaiseStateChanged();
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
                    ServiceVersion = "0.3.1-demo",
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
                    ServiceVersion = "0.3.1-demo",
                    InstanceId = _instanceId,
                    DeviceGeneration = 1,
                    Revision = ++_revision,
                    TimestampUtc = DateTime.UtcNow,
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
                if (!_running || _state.Phase != ConnectionPhase.Connected || _state.Snapshot == null)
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
