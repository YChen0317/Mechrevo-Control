using System;
using System.Collections.Generic;
using System.IO;
using System.Text;
using System.Web.Script.Serialization;

[assembly: System.Reflection.AssemblyVersion(MechrevoControl.Frontend.AppInfo.Version)]

namespace MechrevoControl.Frontend
{
    public enum ConnectionPhase
    {
        Connecting,
        Connected,
        Reconnecting,
        Disconnected
    }

    public enum OsdTone
    {
        Neutral,
        Positive,
        Warning,
        Info
    }

    public sealed class DeviceSnapshot
    {
        public string ServiceVersion { get; set; }
        public string InstanceId { get; set; }
        public int? DeviceGeneration { get; set; }
        public long Revision { get; set; }
        public DateTime? TimestampUtc { get; set; }
        public string TimestampRaw { get; set; }
        public string Model { get; set; }
        public string Mode { get; set; }
        public string ModeError { get; set; }
        public bool? Ac { get; set; }
        public double? BatteryPercent { get; set; }
        public bool? Charging { get; set; }
        public double? PackageW { get; set; }
        public double? CpuMHz { get; set; }

        public double? CpuPercent { get; set; }
        public double? BatteryRateW { get; set; }
        public int? Fan1Raw { get; set; }
        public int? Fan2Raw { get; set; }
        public int? EcTempRaw { get; set; }
        public double? AcpiTempC { get; set; }
        public int? TypeCVbusRaw { get; set; }
        public string Policy { get; set; }
        public bool? SmartOnBattery { get; set; }
        public bool? DailySmooth { get; set; }

        public int? BatteryDesignMWh { get; set; }
        public int? BatteryFullMWh { get; set; }
        public double? BatteryHealthPercent { get; set; }
        public int? BatteryCycles { get; set; }
        public int? ChargeLimitMin { get; set; }
        public int? ChargeLimitMax { get; set; }
        public int? ChargeMode { get; set; }
        public bool? TouchpadEnabled { get; set; }
        public int? FnLockRaw { get; set; }
        public string KeyboardBacklight { get; set; }

        public DeviceSnapshot Clone()
        {
            return new DeviceSnapshot
            {
                ServiceVersion = ServiceVersion,
                InstanceId = InstanceId,
                DeviceGeneration = DeviceGeneration,
                Revision = Revision,
                TimestampUtc = TimestampUtc,
                TimestampRaw = TimestampRaw,
                Model = Model,
                Mode = Mode,
                ModeError = ModeError,
                Ac = Ac,
                BatteryPercent = BatteryPercent,
                Charging = Charging,
                PackageW = PackageW,
                CpuMHz = CpuMHz,
                CpuPercent = CpuPercent,
                BatteryRateW = BatteryRateW,
                Fan1Raw = Fan1Raw,
                Fan2Raw = Fan2Raw,
                EcTempRaw = EcTempRaw,
                AcpiTempC = AcpiTempC,
                TypeCVbusRaw = TypeCVbusRaw,
                Policy = Policy,
                SmartOnBattery = SmartOnBattery,
                DailySmooth = DailySmooth,
                BatteryDesignMWh = BatteryDesignMWh,
                BatteryFullMWh = BatteryFullMWh,
                BatteryHealthPercent = BatteryHealthPercent,
                BatteryCycles = BatteryCycles,
                ChargeLimitMin = ChargeLimitMin,
                ChargeLimitMax = ChargeLimitMax,
                ChargeMode = ChargeMode,
                TouchpadEnabled = TouchpadEnabled,
                FnLockRaw = FnLockRaw,
                KeyboardBacklight = KeyboardBacklight
            };
        }
    }

    public sealed class FeatureCapability
    {
        public bool Readable { get; set; }
        public bool Writable { get; set; }
        public string[] Values { get; set; }
        public string Reason { get; set; }

        public FeatureCapability()
        {
            Values = new string[0];
        }

        public FeatureCapability Clone()
        {
            string[] copy = new string[Values != null ? Values.Length : 0];
            if (Values != null && Values.Length > 0)
            {
                Array.Copy(Values, copy, Values.Length);
            }
            return new FeatureCapability
            {
                Readable = Readable,
                Writable = Writable,
                Values = copy,
                Reason = Reason
            };
        }
    }

    public sealed class DeviceCapabilities
    {
        public FeatureCapability Mode { get; set; }
        public FeatureCapability Ac { get; set; }
        public FeatureCapability BatteryPercent { get; set; }
        public FeatureCapability Charging { get; set; }
        public FeatureCapability PackageW { get; set; }
        public FeatureCapability CpuMHz { get; set; }
        public FeatureCapability Hotkeys { get; set; }
        public FeatureCapability CpuPercent { get; set; }
        public FeatureCapability BatteryRateW { get; set; }
        public FeatureCapability Fan1Raw { get; set; }
        public FeatureCapability Fan2Raw { get; set; }
        public FeatureCapability EcTempRaw { get; set; }
        public FeatureCapability AcpiTempC { get; set; }
        public FeatureCapability TypeCVbusRaw { get; set; }
        public FeatureCapability Policy { get; set; }
        public FeatureCapability DailySmooth { get; set; }
        public FeatureCapability BatteryDesignMWh { get; set; }
        public FeatureCapability BatteryFullMWh { get; set; }
        public FeatureCapability BatteryHealthPercent { get; set; }
        public FeatureCapability BatteryCycles { get; set; }
        public FeatureCapability ChargeLimit { get; set; }
        public FeatureCapability TouchpadEnabled { get; set; }
        public FeatureCapability FnLockRaw { get; set; }
        public FeatureCapability KeyboardBacklight { get; set; }
        public Dictionary<string, FeatureCapability> All { get; set; }

        public DeviceCapabilities()
        {
            All = new Dictionary<string, FeatureCapability>(StringComparer.Ordinal);
        }

        public FeatureCapability Get(string key)
        {
            if (All == null || string.IsNullOrEmpty(key))
            {
                return null;
            }
            FeatureCapability cap;
            return All.TryGetValue(key, out cap) ? cap : null;
        }

        public DeviceCapabilities Clone()
        {
            var copy = new DeviceCapabilities();
            if (All != null)
            {
                foreach (var kv in All)
                {
                    copy.All[kv.Key] = kv.Value != null ? kv.Value.Clone() : null;
                }
            }
            copy.Mode = copy.Get("mode");
            copy.Ac = copy.Get("ac");
            copy.BatteryPercent = copy.Get("batteryPercent");
            copy.Charging = copy.Get("charging");
            copy.PackageW = copy.Get("packageW");
            copy.CpuMHz = copy.Get("cpuMHz");
            copy.Hotkeys = copy.Get("hotkeys");
            copy.CpuPercent = copy.Get("cpuPercent");
            copy.BatteryRateW = copy.Get("batteryRateW");
            copy.Fan1Raw = copy.Get("fan1Raw");
            copy.Fan2Raw = copy.Get("fan2Raw");
            copy.EcTempRaw = copy.Get("ecTempRaw");
            copy.AcpiTempC = copy.Get("acpiTempC");
            copy.TypeCVbusRaw = copy.Get("typeCVbusRaw");
            copy.Policy = copy.Get("policy");
            copy.DailySmooth = copy.Get("dailySmooth");
            copy.BatteryDesignMWh = copy.Get("batteryDesignMWh");
            copy.BatteryFullMWh = copy.Get("batteryFullMWh");
            copy.BatteryHealthPercent = copy.Get("batteryHealthPercent");
            copy.BatteryCycles = copy.Get("batteryCycles");
            copy.ChargeLimit = copy.Get("chargeLimit");
            copy.TouchpadEnabled = copy.Get("touchpadEnabled");
            copy.FnLockRaw = copy.Get("fnLockRaw");
            copy.KeyboardBacklight = copy.Get("keyboardBacklight");

            return copy;
        }
    }

    public sealed class HotkeyEventData
    {
        public string Id { get; set; }
        public DateTime? TimestampUtc { get; set; }
        public string TimestampRaw { get; set; }
        public bool SessionMeasured { get; set; }
        public string Action { get; set; }
        public string State { get; set; }
        public int? Code { get; set; }
        public string InstanceId { get; set; }
        public long Revision { get; set; }
    }

    public sealed class HotkeyHeartbeatData
    {
        public string InstanceId { get; set; }
        public long Revision { get; set; }
        public bool Available { get; set; }
    }

    public sealed class IpcError
    {
        public string Code { get; set; }
        public string Message { get; set; }
    }

    public sealed class ModeSwitchResult
    {
        public bool Success { get; set; }
        public string ConfirmedMode { get; set; }
        public string ErrorCode { get; set; }
        public string ErrorMessage { get; set; }
        public bool OutcomeUnknown { get; set; }
    }

    public sealed class PolicySwitchResult
    {
        public bool Success { get; set; }
        public string Policy { get; set; }
        public bool? SmartOnBattery { get; set; }
        public string Mode { get; set; }
        public string ErrorCode { get; set; }
        public string ErrorMessage { get; set; }
        public bool OutcomeUnknown { get; set; }
    }
    public sealed class DailySmoothResult
    {
        public bool Success { get; set; }
        public bool? DailySmooth { get; set; }
        public string ErrorCode { get; set; }
        public string ErrorMessage { get; set; }
        public bool OutcomeUnknown { get; set; }
    }
    public sealed class OsdPayload
    {
        public string Title { get; set; }
        public string StatusText { get; set; }
        public string IconKind { get; set; }
        public bool IsStateUnknown { get; set; }
        public int LevelIndex { get; set; }
        public int LevelCount { get; set; }
        public OsdTone Tone { get; set; }
    }

    public sealed class DeviceClientState
    {
        public bool IsDemo { get; set; }
        public string SourceLabel { get; set; }
        public ConnectionPhase Phase { get; set; }
        public bool IsSnapshotStale { get; set; }
        public string StaleReason { get; set; }
        public bool HotkeyStreamAvailable { get; set; }
        public string HotkeyStreamReason { get; set; }
        public DeviceSnapshot Snapshot { get; set; }
        public DeviceCapabilities Capabilities { get; set; }
        public IpcError LastError { get; set; }
        public DateTime? LastConfirmedAtUtc { get; set; }

        public bool WriteConfirmedSnapshotPending { get; set; }

        internal bool CanWrite(string key)
        {
            FeatureCapability cap = Capabilities == null ? null : Capabilities.Get(key);
            return Phase == ConnectionPhase.Connected && !IsSnapshotStale && !WriteConfirmedSnapshotPending &&
                Snapshot != null && cap != null && cap.Writable;
        }

        internal bool? PolicyBatteryTarget(bool? explicitChoice)
        {
            if (!CanWrite("policy") || (Snapshot.Policy != "smart" && Snapshot.Policy != "manual")) return null;
            return explicitChoice ?? Snapshot.SmartOnBattery;
        }

        internal bool NeedsTrayProbe(bool windowOpen)
        {
            return !windowOpen || WriteConfirmedSnapshotPending || IsSnapshotStale ||
                Phase == ConnectionPhase.Reconnecting || Phase == ConnectionPhase.Disconnected;
        }

        public DeviceClientState Clone()
        {
            return new DeviceClientState
            {
                IsDemo = IsDemo,
                SourceLabel = SourceLabel,
                Phase = Phase,
                IsSnapshotStale = IsSnapshotStale,
                WriteConfirmedSnapshotPending = WriteConfirmedSnapshotPending,
                StaleReason = StaleReason,
                HotkeyStreamAvailable = HotkeyStreamAvailable,
                HotkeyStreamReason = HotkeyStreamReason,
                Snapshot = Snapshot != null ? Snapshot.Clone() : null,
                Capabilities = Capabilities != null ? Capabilities.Clone() : null,
                LastError = LastError != null ? new IpcError { Code = LastError.Code, Message = LastError.Message } : null,
                LastConfirmedAtUtc = LastConfirmedAtUtc
            };
        }
    }

    public static class AppInfo
    {
        public const string Version = "0.8.0";
    }

    public sealed class UserPreferences
    {
        public bool OsdEnabled { get; set; }
        public bool CloseToTray { get; set; }
        public bool ShowCpuFrequency { get; set; }
        public bool AutoRefreshByPower { get; set; }
        public int OsdDurationMs { get; set; }

        public UserPreferences()
        {
            OsdEnabled = true;
            CloseToTray = true;
            ShowCpuFrequency = true;
            OsdDurationMs = 1800;
        }

        public static string GetDefaultPath()
        {
            string appData = Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData);
            return Path.Combine(Path.Combine(appData, "MechrevoControl"), "settings.json");
        }

        public static UserPreferences Load(string path)
        {
            var prefs = new UserPreferences();
            try
            {
                if (string.IsNullOrEmpty(path) || !File.Exists(path))
                {
                    return prefs;
                }
                string json = File.ReadAllText(path, new UTF8Encoding(false, true));
                var serializer = new JavaScriptSerializer();
                var dict = serializer.Deserialize<Dictionary<string, object>>(json);
                if (dict == null)
                {
                    return prefs;
                }
                object val;
                if (dict.TryGetValue("osdEnabled", out val) && val is bool)
                {
                    prefs.OsdEnabled = (bool)val;
                }
                if (dict.TryGetValue("closeToTray", out val) && val is bool)
                {
                    prefs.CloseToTray = (bool)val;
                }
                if (dict.TryGetValue("showCpuFrequency", out val) && val is bool)
                {
                    prefs.ShowCpuFrequency = (bool)val;
                }
                if (dict.TryGetValue("autoRefreshByPower", out val) && val is bool)
                {
                    prefs.AutoRefreshByPower = (bool)val;
                }
                if (dict.TryGetValue("osdDurationMs", out val))
                {
                    int ms = Convert.ToInt32(val);
                    if (ms >= 600 && ms <= 5000)
                    {
                        prefs.OsdDurationMs = ms;
                    }
                }
            }
            catch
            {
            }
            return prefs;
        }

        public void Save(string path)
        {
            try
            {
                if (string.IsNullOrEmpty(path))
                {
                    return;
                }
                string dir = Path.GetDirectoryName(path);
                if (!string.IsNullOrEmpty(dir) && !Directory.Exists(dir))
                {
                    Directory.CreateDirectory(dir);
                }
                var payload = new Dictionary<string, object>();
                payload["osdEnabled"] = OsdEnabled;
                payload["closeToTray"] = CloseToTray;
                payload["showCpuFrequency"] = ShowCpuFrequency;
                payload["autoRefreshByPower"] = AutoRefreshByPower;
                payload["osdDurationMs"] = OsdDurationMs;
                string json = new JavaScriptSerializer().Serialize(payload);
                File.WriteAllText(path, json, new UTF8Encoding(false));
            }
            catch
            {
            }
        }
    }
}
