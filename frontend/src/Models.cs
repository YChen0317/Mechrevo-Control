using System;
using System.Collections.Generic;
using System.IO;
using System.Runtime.InteropServices;
using Microsoft.Win32.SafeHandles;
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
        public const string Version = "1.1.0";
    }

    [Flags]
    internal enum PreferenceField
    {
        OsdEnabled = 1, CloseToTray = 2, ShowCpuFrequency = 4, AutoRefreshByPower = 8, OsdDurationMs = 16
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

        private const int MaxBytes = 65536;
        private const uint OpenReparsePoint = 0x00200000;
        private static readonly UTF8Encoding Utf8 = new UTF8Encoding(false, true);

        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern SafeFileHandle CreateFile(string name, uint access, FileShare share, IntPtr security,
            FileMode mode, uint flags, IntPtr template);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool GetFileInformationByHandleEx(SafeFileHandle file, int kind,
            out AttributeTagInfo info, int size);

        [StructLayout(LayoutKind.Sequential)]
        private struct AttributeTagInfo { internal FileAttributes Attributes; internal uint Tag; }

        internal static bool Regular(FileAttributes attrs, bool directory)
        {
            return (attrs & (FileAttributes.ReparsePoint | FileAttributes.Device)) == 0 &&
                ((attrs & FileAttributes.Directory) != 0) == directory;
        }

        private static bool Exists(string path, bool directory = false)
        {
            FileAttributes attrs;
            try { attrs = File.GetAttributes(path); }
            catch (FileNotFoundException) { return false; }
            catch (DirectoryNotFoundException) { return false; }
            if (!Regular(attrs, directory)) throw new InvalidDataException();
            return true;
        }

        // Open the final component without following a link, then check the actual handle.
        private static FileStream OpenRegular(string path, bool writerLock)
        {
            var handle = CreateFile(path, writerLock ? 0x40000000u : 0x80000000u,
                writerLock ? FileShare.None : FileShare.Read | FileShare.Delete, IntPtr.Zero,
                writerLock ? FileMode.OpenOrCreate : FileMode.Open, OpenReparsePoint, IntPtr.Zero);
            try
            {
                AttributeTagInfo info;
                if (handle.IsInvalid || !GetFileInformationByHandleEx(handle, 9, out info, 8) ||
                    !Regular(info.Attributes, false)) throw new IOException();
                return new FileStream(handle, writerLock ? FileAccess.Write : FileAccess.Read);
            }
            catch { handle.Dispose(); throw; }
        }

        private static Dictionary<string, object> ReadSettings(string path)
        {
            using (var file = OpenRegular(path, false))
            using (var reader = new StreamReader(file, Utf8, false))
            {
                if (file.Length > MaxBytes) throw new InvalidDataException();
                string json = reader.ReadToEnd().TrimStart('\uFEFF');
                var data = new JavaScriptSerializer().DeserializeObject(json) as Dictionary<string, object>;
                if (data == null) throw new InvalidDataException();
                return data;
            }
        }

        private void Apply(Dictionary<string, object> data)
        {
            object val;
            OsdEnabled = !data.TryGetValue("osdEnabled", out val) || !(val is bool) || (bool)val;
            CloseToTray = !data.TryGetValue("closeToTray", out val) || !(val is bool) || (bool)val;
            ShowCpuFrequency = !data.TryGetValue("showCpuFrequency", out val) || !(val is bool) || (bool)val;
            AutoRefreshByPower = data.TryGetValue("autoRefreshByPower", out val) && val is bool && (bool)val;
            OsdDurationMs = data.TryGetValue("osdDurationMs", out val) && val is int &&
                (int)val >= 600 && (int)val <= 5000 ? (int)val : 1800;
        }

        internal bool Reload(string path)
        {
            try
            {
                path = Path.GetFullPath(path);
                if (!Exists(Path.GetDirectoryName(path), true)) return false;
                Exists(path + ".lock");
                if (!Exists(path)) return false;
                Apply(ReadSettings(path));
                return true;
            }
            catch { return false; }
        }

        public static UserPreferences Load(string path)
        {
            var prefs = new UserPreferences();
            prefs.Reload(path);
            return prefs;
        }

        private static bool Complete(string path)
        {
            if (!Exists(path)) return false;
            try { ReadSettings(path); return true; }
            catch { return false; }
        }

        internal static bool Recover(string path, string backup, string temp)
        {
            if (!Exists(path))
            {
                if (Complete(backup)) File.Move(backup, path);
                else if (temp != null && Complete(temp)) File.Move(temp, path);
            }
            // If another handle prevents verification, leave every recovery copy untouched.
            if (!Complete(path)) return false;
            if (temp != null && Exists(temp)) File.Delete(temp);
            if (Exists(backup)) File.Delete(backup);
            return true;
        }

        internal bool Save(string path, PreferenceField changed)
        {
            if (String.IsNullOrEmpty(path) || changed == 0) return false;
            try
            {
                path = Path.GetFullPath(path);
                string dir = Path.GetDirectoryName(path);
                if (!Exists(dir, true)) Directory.CreateDirectory(dir);
                if (!Exists(dir, true)) return false;
                Exists(path + ".lock");
                using (OpenRegular(path + ".lock", true))
                {
                    string backup = path + ".bak";
                    if (Exists(backup) && !Recover(path, backup, null)) return false;
                    bool exists = Exists(path);
                    var payload = exists ? ReadSettings(path) : new Dictionary<string, object>();
                    if ((changed & PreferenceField.OsdEnabled) != 0) payload["osdEnabled"] = OsdEnabled;
                    if ((changed & PreferenceField.CloseToTray) != 0) payload["closeToTray"] = CloseToTray;
                    if ((changed & PreferenceField.ShowCpuFrequency) != 0) payload["showCpuFrequency"] = ShowCpuFrequency;
                    if ((changed & PreferenceField.AutoRefreshByPower) != 0) payload["autoRefreshByPower"] = AutoRefreshByPower;
                    if ((changed & PreferenceField.OsdDurationMs) != 0) payload["osdDurationMs"] = OsdDurationMs;
                    byte[] bytes = Utf8.GetBytes(new JavaScriptSerializer().Serialize(payload));
                    if (bytes.Length > MaxBytes) return false;
                    string temp = path + "." + Guid.NewGuid().ToString("N") + ".tmp";
                    using (var file = new FileStream(temp, FileMode.CreateNew, FileAccess.Write, FileShare.None))
                    {
                        file.Write(bytes, 0, bytes.Length);
                        file.Flush(true);
                    }
                    try
                    {
                        if (exists) File.Replace(temp, path, backup);
                        else File.Move(temp, path);
                    }
                    catch
                    {
                        Recover(path, backup, temp);
                        return false;
                    }
                    Apply(payload);
                    // A cleanup failure must not roll back a successfully committed UI change.
                    try { if (exists && Complete(path) && Exists(backup)) File.Delete(backup); }
                    catch (IOException) { }
                    catch (UnauthorizedAccessException) { }
                    return true;
                }
            }
            catch { return false; }
        }
    }
}
