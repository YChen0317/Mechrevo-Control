using System;
using System.Collections.Generic;
using System.Management;
using System.IO;
using System.Text;
using Microsoft.Win32;
using System.Net.NetworkInformation;
using System.Runtime.InteropServices;
using System.Threading;

namespace MechrevoControl.Frontend
{
    public sealed class DisplayRefreshInfo
    {
        public int DisplayWidth { get; set; }
        public int DisplayHeight { get; set; }
        public int? CurrentHz { get; set; }
        public int[] SupportedHz { get; set; }
    }
    public sealed class RefreshRateResult
    {
        public bool Ok { get; set; }
        public int? ConfirmedHz { get; set; }
        public string Error { get; set; }
    }
    public sealed class SessionHardwareSnapshot
    {
        public int DisplayWidth { get; set; }
        public int DisplayHeight { get; set; }
        public int? RefreshHz { get; set; }
        public int[] SupportedRefreshHz { get; set; }
        public int? BrightnessPercent { get; set; }
        public int? SpeakerVolumePercent { get; set; }
        public bool? SpeakerMuted { get; set; }
        public bool? StartupEnabled { get; set; }
        public bool? MicMuted { get; set; }
        public bool? CameraConnected { get; set; }
        public bool? WifiConnected { get; set; }
        public bool? BluetoothPresent { get; set; }
    }
    internal sealed class DisplayRefreshController
    {
        private readonly object _displayGate = new object();
        private readonly Func<DisplayRefreshInfo> _read;
        private readonly Func<int, CancellationToken, RefreshRateResult> _write;

        internal DisplayRefreshController(Func<DisplayRefreshInfo> read, Func<int, CancellationToken, RefreshRateResult> write)
        {
            _read = read;
            _write = write;
        }

        internal RefreshRateResult ApplyAutoRefreshRateIfNeeded(bool isOnAc, CancellationToken ct)
        {
            lock (_displayGate)
            {
                ct.ThrowIfCancellationRequested();
                DisplayRefreshInfo display = _read();
                int? target = SessionHardware.SelectAutoRefreshRate(isOnAc, display.CurrentHz, display.SupportedHz);
                ct.ThrowIfCancellationRequested();
                return target.HasValue ? _write(target.Value, ct) : null;
            }
        }

        internal RefreshRateResult SetRefreshRate(int targetHz, CancellationToken ct)
        {
            lock (_displayGate)
            {
                ct.ThrowIfCancellationRequested();
                if (Array.IndexOf(_read().SupportedHz, targetHz) < 0)
                    return new RefreshRateResult { Error = "不支持的刷新率" };
                return _write(targetHz, ct);
            }
        }
    }

    public static class SessionHardware
    {
        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        private struct DEVMODE
        {
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string deviceName;
            public short specVersion, driverVersion, size, driverExtra;
            public int fields, positionX, positionY, displayOrientation, displayFixedOutput;
            public short color, duplex, yResolution, ttOption, collate;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string formName;
            public short logPixels;
            public int bitsPerPel, pelsWidth, pelsHeight, displayFlags, displayFrequency;
            public int icmMethod, icmIntent, mediaType, ditherType, reserved1, reserved2, panningWidth, panningHeight;
        }
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern bool EnumDisplaySettingsW(string device, int mode, ref DEVMODE data);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] private static extern int ChangeDisplaySettingsExW(string device, ref DEVMODE mode, IntPtr hwnd, int flags, IntPtr param);
        private static DEVMODE NewMode() { var d = new DEVMODE(); d.size = (short)Marshal.SizeOf(typeof(DEVMODE)); return d; }
        public static DisplayRefreshInfo ReadDisplayRefreshInfo()
        {
            var result = new DisplayRefreshInfo { SupportedHz = new int[0] };
            try {
                DEVMODE current = NewMode(); if (!EnumDisplaySettingsW(null, -1, ref current)) return result;
                result.DisplayWidth = current.pelsWidth; result.DisplayHeight = current.pelsHeight;
                if (current.displayFrequency > 1) result.CurrentHz = current.displayFrequency;
                var rates = new SortedSet<int>();
                for (int i = 0; ; i++) { DEVMODE mode = NewMode(); if (!EnumDisplaySettingsW(null, i, ref mode)) break; if (mode.pelsWidth == current.pelsWidth && mode.pelsHeight == current.pelsHeight && mode.displayFrequency > 1) rates.Add(mode.displayFrequency); }
                result.SupportedHz = new int[rates.Count]; rates.CopyTo(result.SupportedHz);
            } catch { }
            return result;
        }
        public static int? SelectAutoRefreshRate(bool isOnAc, int? currentHz, int[] supportedHz)
        {
            if (supportedHz == null) return null;
            int min = int.MaxValue;
            int max = 0;
            foreach (int hz in supportedHz)
            {
                if (hz < 60) continue;
                min = Math.Min(min, hz);
                max = Math.Max(max, hz);
            }
            if (min >= max) return null;
            int target = isOnAc ? max : min;
            return currentHz == target ? (int?)null : target;
        }

        public static RefreshRateResult SetRefreshRate(int targetHz)
        {
            return Display.SetRefreshRate(targetHz, CancellationToken.None);
        }

        private static readonly DisplayRefreshController Display = new DisplayRefreshController(ReadDisplayRefreshInfo, WriteDisplayRate);

        internal static RefreshRateResult ApplyAutoRefreshRateIfNeeded(bool isOnAc, CancellationToken ct)
        {
            return Display.ApplyAutoRefreshRateIfNeeded(isOnAc, ct);
        }

        private static RefreshRateResult WriteDisplayRate(int targetHz, CancellationToken ct)
        {
            var result = new RefreshRateResult();
            try
            {
                DEVMODE mode = NewMode();
                if (!EnumDisplaySettingsW(null, -1, ref mode))
                    return new RefreshRateResult { Error = "无法读取显示模式" };
                mode.fields = 0x400000;
                mode.displayFrequency = targetHz;
                int code = ChangeDisplaySettingsExW(null, ref mode, IntPtr.Zero, 2, IntPtr.Zero);
                ct.ThrowIfCancellationRequested();
                if (code == 0) code = ChangeDisplaySettingsExW(null, ref mode, IntPtr.Zero, 0, IntPtr.Zero);
                result.ConfirmedHz = ReadDisplayRefreshInfo().CurrentHz;
                result.Ok = code == 0 && result.ConfirmedHz == targetHz;
                if (!result.Ok) result.Error = "刷新率设置或读回失败 (" + code + ")";
            }
            catch (OperationCanceledException) { throw; }
            catch (Exception ex) { result.Error = ex.Message; }
            return result;
        }
        [ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")] private class MMDeviceEnumerator { }
        [ComImport, Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IMMDeviceEnumerator { [PreserveSig] int EnumAudioEndpoints(int flow, int mask, out IntPtr devices); [PreserveSig] int GetDefaultAudioEndpoint(int flow, int role, out IMMDevice device); }
        [ComImport, Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IMMDevice { [PreserveSig] int Activate(ref Guid iid, int clsctx, IntPtr activation, [MarshalAs(UnmanagedType.IUnknown)] out object instance); }
        [ComImport, Guid("5CDF2C82-841E-4546-9722-0CF74078229A"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IAudioEndpointVolume
        {
            [PreserveSig] int RegisterControlChangeNotify(IntPtr p); [PreserveSig] int UnregisterControlChangeNotify(IntPtr p); [PreserveSig] int GetChannelCount(out uint n);
            [PreserveSig] int SetMasterVolumeLevel(float v, ref Guid c); [PreserveSig] int SetMasterVolumeLevelScalar(float v, ref Guid c); [PreserveSig] int GetMasterVolumeLevel(out float v); [PreserveSig] int GetMasterVolumeLevelScalar(out float v);
            [PreserveSig] int SetChannelVolumeLevel(uint n, float v, ref Guid c); [PreserveSig] int SetChannelVolumeLevelScalar(uint n, float v, ref Guid c); [PreserveSig] int GetChannelVolumeLevel(uint n, out float v); [PreserveSig] int GetChannelVolumeLevelScalar(uint n, out float v);
            [PreserveSig] int SetMute([MarshalAs(UnmanagedType.Bool)] bool mute, ref Guid c); [PreserveSig] int GetMute([MarshalAs(UnmanagedType.Bool)] out bool mute);
        }
        private static bool? Mic(bool? set)
        {
            IMMDeviceEnumerator enumerator = null; IMMDevice device = null; object volumeObject = null;
            try {
                enumerator = (IMMDeviceEnumerator)new MMDeviceEnumerator();
                int hr = enumerator.GetDefaultAudioEndpoint(1, 2, out device);
                if (hr < 0) hr = enumerator.GetDefaultAudioEndpoint(1, 1, out device);
                Marshal.ThrowExceptionForHR(hr);
                Guid iid = typeof(IAudioEndpointVolume).GUID; Marshal.ThrowExceptionForHR(device.Activate(ref iid, 23, IntPtr.Zero, out volumeObject));
                var volume = (IAudioEndpointVolume)volumeObject;
                if (set.HasValue) { Guid context = Guid.Empty; Marshal.ThrowExceptionForHR(volume.SetMute(set.Value, ref context)); }
                bool muted; Marshal.ThrowExceptionForHR(volume.GetMute(out muted)); return muted;
            } catch { return null; }
            finally { if (volumeObject != null) Marshal.ReleaseComObject(volumeObject); if (device != null) Marshal.ReleaseComObject(device); if (enumerator != null) Marshal.ReleaseComObject(enumerator); }
        }
        public static bool? ReadMicMuted() { return Mic(null); }
        public static bool? SetMicMuted(bool mute) { bool? actual = Mic(mute); return actual.HasValue && actual.Value == mute ? actual : null; }
        private static bool Speaker(int? setVolume, bool? setMute, out int? percent, out bool? muted)
        {
            percent = null; muted = null;
            IMMDeviceEnumerator enumerator = null; IMMDevice device = null; object volumeObject = null;
            try {
                enumerator = (IMMDeviceEnumerator)new MMDeviceEnumerator();
                Marshal.ThrowExceptionForHR(enumerator.GetDefaultAudioEndpoint(0, 1, out device));
                Guid iid = typeof(IAudioEndpointVolume).GUID; Marshal.ThrowExceptionForHR(device.Activate(ref iid, 23, IntPtr.Zero, out volumeObject));
                var volume = (IAudioEndpointVolume)volumeObject; Guid context = Guid.Empty;
                if (setVolume.HasValue) Marshal.ThrowExceptionForHR(volume.SetMasterVolumeLevelScalar(setVolume.Value / 100f, ref context));
                if (setMute.HasValue) Marshal.ThrowExceptionForHR(volume.SetMute(setMute.Value, ref context));
                float level; bool value; Marshal.ThrowExceptionForHR(volume.GetMasterVolumeLevelScalar(out level)); Marshal.ThrowExceptionForHR(volume.GetMute(out value));
                percent = (int)Math.Round(level * 100); muted = value; return true;
            } catch { return false; }
            finally { if (volumeObject != null) Marshal.ReleaseComObject(volumeObject); if (device != null) Marshal.ReleaseComObject(device); if (enumerator != null) Marshal.ReleaseComObject(enumerator); }
        }
        public static void ReadSpeakerState(out int? percent, out bool? muted) { Speaker(null, null, out percent, out muted); }
        public static bool SetSpeakerVolume(int percent) { if (percent < 0 || percent > 100) return false; int? actual; bool? muted; return Speaker(percent, null, out actual, out muted) && actual == percent; }
        public static bool SetSpeakerMute(bool mute) { int? actual; bool? muted; return Speaker(null, mute, out actual, out muted) && muted == mute; }
        public static int? ReadBrightnessPercent() {
            try { using (var search = new ManagementObjectSearcher(@"root\wmi", "SELECT CurrentBrightness FROM WmiMonitorBrightness")) using (var rows = search.Get()) { foreach (ManagementObject row in rows) using (row) return Convert.ToInt32(row["CurrentBrightness"]); } } catch { } return null;
        }
        public static bool SetBrightnessPercent(int percent) {
            if (percent < 0 || percent > 100) return false;
            try { using (var search = new ManagementObjectSearcher(@"root\wmi", "SELECT * FROM WmiMonitorBrightnessMethods")) using (var rows = search.Get()) { foreach (ManagementObject row in rows) using (row) { using (ManagementBaseObject args = row.GetMethodParameters("WmiSetBrightness")) { args["Timeout"] = 0u; args["Brightness"] = (byte)percent; using (ManagementBaseObject result = row.InvokeMethod("WmiSetBrightness", args, null)) { return result != null && Convert.ToUInt32(result["ReturnValue"]) == 0; } } } } } catch { } return false;
        }
        private const string RunKey = @"Software\Microsoft\Windows\CurrentVersion\Run";
        public static bool? ReadStartupEnabled() { try { using (RegistryKey key = Registry.CurrentUser.OpenSubKey(RunKey, false)) return key != null && key.GetValue("MechrevoControl") != null; } catch { return null; } }
        public static bool SetStartupEnabled(bool enabled, string exePath) { try { using (RegistryKey key = Registry.CurrentUser.CreateSubKey(RunKey)) { if (key == null) return false; if (enabled) { if (String.IsNullOrEmpty(exePath) || exePath.IndexOf('"') >= 0) return false; key.SetValue("MechrevoControl", "\"" + exePath + "\" --minimized", RegistryValueKind.String); } else key.DeleteValue("MechrevoControl", false); return true; } } catch { return false; } }
        public static string ExportDiagnosticsReport(DeviceClientState state, SessionHardwareSnapshot session, HotkeyEventData lastHotkey, bool winKeyLocked, string appVersion) {
            string path = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory), "MechrevoControl-Diag-" + DateTime.Now.ToString("yyyyMMdd-HHmmss") + ".txt");
            var report = new StringBuilder(); report.AppendLine("机械革命控制台诊断报告"); report.AppendLine("前端版本: " + appVersion); report.AppendLine("时间: " + DateTime.Now.ToString("o"));
            report.AppendLine("连接: " + (state != null ? state.Phase.ToString() : "未知")); DeviceSnapshot snap = state != null ? state.Snapshot : null;
            report.AppendLine("后端版本: " + (snap != null ? snap.ServiceVersion : "未知")); report.AppendLine("模式: " + Formatting.FormatMode(snap != null ? snap.Mode : null));
            report.AppendLine("电池设计容量: " + Formatting.FormatMWh(snap != null ? snap.BatteryDesignMWh : null)); report.AppendLine("电池满充容量: " + Formatting.FormatMWh(snap != null ? snap.BatteryFullMWh : null));
            report.AppendLine("电池健康: " + Formatting.FormatPercent(snap != null ? snap.BatteryHealthPercent : null)); report.AppendLine("循环次数: " + Formatting.FormatCycles(snap != null ? snap.BatteryCycles : null));
            report.AppendLine("亮度: " + (session != null ? Formatting.FormatPercent(session.BrightnessPercent) : "不可用")); report.AppendLine("扬声器: " + (session != null ? Formatting.FormatPercent(session.SpeakerVolumePercent) : "不可用"));
            report.AppendLine("Win 键锁: " + (winKeyLocked ? "开启" : "关闭")); report.AppendLine("最近热键: " + (lastHotkey != null ? lastHotkey.Action : "未知"));
            File.WriteAllText(path, report.ToString(), new UTF8Encoding(false)); return path;
        }
        public static bool? ReadCameraConnected()
        {
            try { using (var search = new ManagementObjectSearcher("SELECT Name, Status FROM Win32_PnPEntity WHERE PNPClass='Camera' OR PNPClass='Image'")) using (var devices = search.Get()) { foreach (ManagementObject device in devices) { using (device) { string name = Convert.ToString(device["Name"]); if (name.IndexOf("virtual", StringComparison.OrdinalIgnoreCase) < 0 && String.Equals(Convert.ToString(device["Status"]), "OK", StringComparison.OrdinalIgnoreCase)) return true; } } return false; } } catch { return null; }
        }
        [StructLayout(LayoutKind.Sequential)] private struct BLUETOOTH_FIND_RADIO_PARAMS { public int size; }
        [DllImport("BluetoothAPIs.dll", SetLastError = true)] private static extern IntPtr BluetoothFindFirstRadio(ref BLUETOOTH_FIND_RADIO_PARAMS p, out IntPtr radio);
        [DllImport("BluetoothAPIs.dll")] private static extern bool BluetoothFindRadioClose(IntPtr find);
        [DllImport("kernel32.dll")] private static extern bool CloseHandle(IntPtr handle);
        public static bool? ReadBluetoothPresent() { try { var p = new BLUETOOTH_FIND_RADIO_PARAMS(); p.size = Marshal.SizeOf(p); IntPtr radio; IntPtr find = BluetoothFindFirstRadio(ref p, out radio); if (find == IntPtr.Zero) return Marshal.GetLastWin32Error() == 259 ? (bool?)false : null; CloseHandle(radio); BluetoothFindRadioClose(find); return true; } catch { return null; } }
        public static bool? ReadWifiConnected() { try { foreach (NetworkInterface n in NetworkInterface.GetAllNetworkInterfaces()) if (n.NetworkInterfaceType == NetworkInterfaceType.Wireless80211 && n.OperationalStatus == OperationalStatus.Up) return true; return false; } catch { return null; } }
        public static SessionHardwareSnapshot ReadSnapshot() { DisplayRefreshInfo d = ReadDisplayRefreshInfo(); int? speaker; bool? muted; ReadSpeakerState(out speaker, out muted); return new SessionHardwareSnapshot { BrightnessPercent = ReadBrightnessPercent(), SpeakerVolumePercent = speaker, SpeakerMuted = muted, StartupEnabled = ReadStartupEnabled(), DisplayWidth = d.DisplayWidth, DisplayHeight = d.DisplayHeight, RefreshHz = d.CurrentHz, SupportedRefreshHz = d.SupportedHz, MicMuted = ReadMicMuted(), CameraConnected = ReadCameraConnected(), WifiConnected = ReadWifiConnected(), BluetoothPresent = ReadBluetoothPresent() }; }
    }
}
