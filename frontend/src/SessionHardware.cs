using System;
using System.Collections.Generic;
using System.Management;
using System.IO;
using System.Text;
using Microsoft.Win32;
using System.Net.NetworkInformation;
using System.Diagnostics;
using System.Threading.Tasks;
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
    public enum RadioPowerState { Unknown = 0, On = 1, Off = 2, Disabled = 3 }
    internal enum WirelessKind { Wifi = 1, Bluetooth = 3 }

    public sealed class RadioToggleResult
    {
        public bool Ok { get; set; }
        public RadioPowerState ConfirmedState { get; set; }
        public string Error { get; set; }
    }

    // The native endpoint owns one radio reference through the entire read/write/read transaction.
    internal sealed class RadioEndpoint : IDisposable
    {
        internal readonly Func<RadioPowerState> Read;
        internal readonly Func<RadioPowerState, CancellationToken, Task<int>> Write;
        private readonly Action _release;

        internal RadioEndpoint(Func<RadioPowerState> read, Func<RadioPowerState, CancellationToken, Task<int>> write, Action release)
        {
            Read = read;
            Write = write;
            _release = release;
        }

        public void Dispose() { if (_release != null) _release(); }
    }

    internal sealed class WirelessRadioController
    {
        private readonly SemaphoreSlim _wifi = new SemaphoreSlim(1, 1), _bluetooth = new SemaphoreSlim(1, 1);
        private readonly Func<WirelessKind, CancellationToken, Task<RadioEndpoint>> _open;
        private readonly Func<Task<int>> _requestAccess;
        private readonly int _timeoutMs;
        private readonly object _accessLock = new object();
        private Task<int> _access;

        internal WirelessRadioController(Func<WirelessKind, CancellationToken, Task<RadioEndpoint>> open,
            Func<Task<int>> requestAccess, int timeoutMs = 10000)
        {
            _open = open;
            _requestAccess = requestAccess;
            _timeoutMs = timeoutMs;
        }

        // Enter directly from the click handler. The first request starts on the interactive STA.
        // Share a pending prompt, reuse consent, and let a later explicit click retry denial.
        private Task<int> Access()
        {
            lock (_accessLock)
            {
                if (_access == null || (_access.IsCompleted &&
                    (_access.Status != TaskStatus.RanToCompletion || _access.Result != 1)))
                    _access = _requestAccess();
                return _access;
            }
        }

        internal async Task<RadioToggleResult> SetAsync(WirelessKind kind, RadioPowerState target, CancellationToken token)
        {
            token.ThrowIfCancellationRequested();
            if (target != RadioPowerState.On && target != RadioPowerState.Off)
                return new RadioToggleResult { Error = "无线电目标必须是开启或关闭。" };
            var gate = kind == WirelessKind.Wifi ? _wifi : _bluetooth;
            if (!await gate.WaitAsync(0))
                return new RadioToggleResult { Error = "上一次无线电操作仍在等待确认，请稍后刷新。" };

            var lifetime = CancellationTokenSource.CreateLinkedTokenSource(token);
            lifetime.CancelAfter(_timeoutMs);
            Task deadline = Task.Delay(Timeout.Infinite, lifetime.Token);
            Task<RadioToggleResult> transaction = CompleteAsync(kind, target, lifetime.Token, gate);
            try
            {
                if (await Task.WhenAny(transaction, deadline).ConfigureAwait(false) == transaction)
                    return await transaction.ConfigureAwait(false);
                return new RadioToggleResult { Error = token.IsCancellationRequested ?
                    "无线电操作已取消，结果未知，请稍后刷新。" : "无线电操作超时，结果未知，请稍后刷新。" };
            }
            finally
            {
                lifetime.Cancel();
                // An abandoned transaction only holds its private token. It owns the gate until readback.
                DisposeAfter(transaction, lifetime);
            }
        }

        private static async void DisposeAfter(Task transaction, CancellationTokenSource owner)
        {
            try { await transaction.ConfigureAwait(false); }
            catch (OperationCanceledException) { }
            finally { owner.Dispose(); }
        }

        private async Task<RadioToggleResult> CompleteAsync(WirelessKind kind, RadioPowerState target,
            CancellationToken token, SemaphoreSlim gate)
        {
            try
            {
                if (await Access().ConfigureAwait(false) != 1) throw new UnauthorizedAccessException();
                return await Task.Run(async delegate
                {
                    token.ThrowIfCancellationRequested();
                    using (RadioEndpoint radio = await _open(kind, token).ConfigureAwait(false))
                    {
                        token.ThrowIfCancellationRequested();
                        RadioPowerState current = radio.Read();
                        token.ThrowIfCancellationRequested();
                        if (current == RadioPowerState.Disabled)
                            return new RadioToggleResult { ConfirmedState = current, Error = "硬件开关已禁用无线电，请检查设备开关。" };
                        if (current == RadioPowerState.Unknown)
                            return new RadioToggleResult { Error = "无线电状态未知，无法切换。" };
                        if (current != target)
                        {
                            try
                            {
                                if (await radio.Write(target, token).ConfigureAwait(false) != 1)
                                    throw new UnauthorizedAccessException();
                            }
                            catch
                            {
                                // The native operation is terminal. Reconcile even on native cancellation/error.
                                try { radio.Read(); }
                                catch (Exception) { /* Preserve the original write failure and unknown state. */ }
                                throw;
                            }
                            var settling = Stopwatch.StartNew();
                            while ((current = radio.Read()) != target && current != RadioPowerState.Disabled &&
                                settling.ElapsedMilliseconds < 2000)
                                await Task.Delay(100).ConfigureAwait(false);
                        }
                        return new RadioToggleResult { ConfirmedState = current, Ok = current == target,
                            Error = current == target ? null : "无线电读回与目标不一致，当前状态：" + Formatting.FormatRadioState(current) };
                    }
                }).ConfigureAwait(false);
            }
            catch (OperationCanceledException) { return new RadioToggleResult { Error = "无线电操作已取消或超时，结果未知，请稍后刷新。" }; }
            catch (UnauthorizedAccessException)
            {
                lock (_accessLock)
                    if (_access != null && _access.Status == TaskStatus.RanToCompletion && _access.Result == 1) _access = null;
                return new RadioToggleResult { Error = "Windows 已拒绝无线电访问，请检查系统设置后重试。" };
            }
            catch (TimeoutException) { return new RadioToggleResult { Error = "无线电操作超时，结果未知，请稍后刷新。" }; }
            catch (Exception ex) { return new RadioToggleResult { Error = "无法切换无线电：" + ex.Message }; }
            finally { gate.Release(); }
        }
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
        public RadioPowerState? WifiRadioState { get; set; }
        public string WifiSsid { get; set; }
        public bool WifiSsidAccessDenied { get; set; }
        public bool WifiCanToggle { get; set; }
        public RadioPowerState? BluetoothRadioState { get; set; }
        public bool BluetoothCanToggle { get; set; }
        public bool? WifiConnected { get; set; }
        public bool? BluetoothPresent { get; set; }
    }
    // Reserve on the submitting thread, before any debounce, dispatcher hop or Task.Run.
    internal sealed class OrderedDeviceWrites
    {
        private readonly object _gate;
        private long _latest;
        internal OrderedDeviceWrites(object gate) { _gate = gate; }
        internal long Reserve() { return Interlocked.Increment(ref _latest); }
        internal T Run<T>(long sequence, CancellationToken token, Func<T> write, T superseded)
        {
            lock (_gate)
            {
                token.ThrowIfCancellationRequested();
                return sequence == Interlocked.Read(ref _latest) ? write() : superseded;
            }
        }
    }

    internal sealed class DisplayRefreshController
    {
        internal readonly OrderedDeviceWrites Requests = new OrderedDeviceWrites(new object());
        private readonly Func<DisplayRefreshInfo> _read;
        private readonly Func<int, CancellationToken, RefreshRateResult> _write;

        internal DisplayRefreshController(Func<DisplayRefreshInfo> read, Func<int, CancellationToken, RefreshRateResult> write)
        {
            _read = read;
            _write = write;
        }

        internal RefreshRateResult ApplyAutoRefreshRateIfNeeded(bool isOnAc, long sequence, CancellationToken ct)
        {
            return Requests.Run(sequence, ct, delegate
            {
                ct.ThrowIfCancellationRequested();
                DisplayRefreshInfo display = _read();
                int? target = SessionHardware.SelectAutoRefreshRate(isOnAc, display.CurrentHz, display.SupportedHz);
                ct.ThrowIfCancellationRequested();
                return target.HasValue ? _write(target.Value, ct) : null;
            }, null);
        }

        internal RefreshRateResult SetRefreshRate(int targetHz, long sequence, CancellationToken ct)
        {
            return Requests.Run(sequence, ct, delegate
            {
                ct.ThrowIfCancellationRequested();
                if (Array.IndexOf(_read().SupportedHz, targetHz) < 0)
                    return new RefreshRateResult { Error = "不支持的刷新率" };
                ct.ThrowIfCancellationRequested();
                return _write(targetHz, ct);
            }, new RefreshRateResult { Error = "已有更新的刷新率请求。" });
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
            return Display.SetRefreshRate(targetHz, Display.Requests.Reserve(), CancellationToken.None);
        }

        internal static long ReserveRefreshRate() { return Display.Requests.Reserve(); }

        internal static RefreshRateResult SetRefreshRate(int targetHz, long sequence, CancellationToken token)
        {
            return Display.SetRefreshRate(targetHz, sequence, token);
        }

        private static readonly DisplayRefreshController Display = new DisplayRefreshController(ReadDisplayRefreshInfo, WriteDisplayRate);

        internal static RefreshRateResult ApplyAutoRefreshRateIfNeeded(bool isOnAc, long sequence, CancellationToken ct)
        {
            return Display.ApplyAutoRefreshRateIfNeeded(isOnAc, sequence, ct);
        }

        private static RefreshRateResult WriteDisplayRate(int targetHz, CancellationToken ct)
        {
            var result = new RefreshRateResult();
            try
            {
                bool created;
                using (var guard = new Mutex(false, @"Local\MechrevoControl.DisplayChange", out created))
                {
                    if (!created) return new RefreshRateResult { Error = "已有刷新率切换正在进行。" };
                    ct.ThrowIfCancellationRequested();
                    return CommitDisplayRate(targetHz, ct);
                }
            }
            catch (OperationCanceledException) { throw; }
            catch (Exception ex) { result.Error = ex.Message; }
            return result;
        }

        private static RefreshRateResult CommitDisplayRate(int targetHz, CancellationToken ct)
        {
            var result = new RefreshRateResult();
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
        internal static bool? ConfirmMicTarget(bool targetMuted, Func<bool> read, Action<bool> write, CancellationToken token)
        {
            if (read() == targetMuted) return null; // The displayed precondition no longer matches this endpoint.
            token.ThrowIfCancellationRequested();
            write(targetMuted);
            return read() == targetMuted ? (bool?)targetMuted : null;
        }

        private static bool? Mic(bool? set, CancellationToken token)
        {
            IMMDeviceEnumerator enumerator = null; IMMDevice device = null; object volumeObject = null;
            try {
                enumerator = (IMMDeviceEnumerator)new MMDeviceEnumerator();
                int hr = enumerator.GetDefaultAudioEndpoint(1, 2, out device);
                if (hr < 0) hr = enumerator.GetDefaultAudioEndpoint(1, 1, out device);
                Marshal.ThrowExceptionForHR(hr);
                Guid iid = typeof(IAudioEndpointVolume).GUID; Marshal.ThrowExceptionForHR(device.Activate(ref iid, 23, IntPtr.Zero, out volumeObject));
                var volume = (IAudioEndpointVolume)volumeObject;
                Func<bool> read = delegate { bool muted; Marshal.ThrowExceptionForHR(volume.GetMute(out muted)); return muted; };
                if (!set.HasValue) return read();
                return ConfirmMicTarget(set.Value, read, delegate(bool target)
                {
                    Guid context = Guid.Empty;
                    Marshal.ThrowExceptionForHR(volume.SetMute(target, ref context));
                }, token);
            } catch (OperationCanceledException) { throw; }
            catch { return null; }
            finally { if (volumeObject != null) Marshal.ReleaseComObject(volumeObject); if (device != null) Marshal.ReleaseComObject(device); if (enumerator != null) Marshal.ReleaseComObject(enumerator); }
        }
        public static bool? ReadMicMuted() { return Mic(null, CancellationToken.None); }
        public static bool? SetMicMuted(bool mute) { return SetMicMuted(mute, CancellationToken.None); }
        private static readonly object MicGate = new object();

        internal static bool? SetMicMuted(bool targetMuted, CancellationToken token)
        {
            lock (MicGate)
            {
                token.ThrowIfCancellationRequested();
                return Mic(targetMuted, token);
            }
        }

        private static bool Speaker(int? setVolume, bool? setMute, CancellationToken token, out int? percent, out bool? muted)
        {
            percent = null; muted = null;
            IMMDeviceEnumerator enumerator = null; IMMDevice device = null; object volumeObject = null;
            try {
                enumerator = (IMMDeviceEnumerator)new MMDeviceEnumerator();
                Marshal.ThrowExceptionForHR(enumerator.GetDefaultAudioEndpoint(0, 1, out device));
                Guid iid = typeof(IAudioEndpointVolume).GUID; Marshal.ThrowExceptionForHR(device.Activate(ref iid, 23, IntPtr.Zero, out volumeObject));
                var volume = (IAudioEndpointVolume)volumeObject; Guid context = Guid.Empty;
                token.ThrowIfCancellationRequested();
                if (setVolume.HasValue) Marshal.ThrowExceptionForHR(volume.SetMasterVolumeLevelScalar(setVolume.Value / 100f, ref context));
                if (setMute.HasValue) Marshal.ThrowExceptionForHR(volume.SetMute(setMute.Value, ref context));
                float level; bool value; Marshal.ThrowExceptionForHR(volume.GetMasterVolumeLevelScalar(out level)); Marshal.ThrowExceptionForHR(volume.GetMute(out value));
                percent = (int)Math.Round(level * 100); muted = value; return true;
            } catch (OperationCanceledException) { throw; }
            catch { return false; }
            finally { if (volumeObject != null) Marshal.ReleaseComObject(volumeObject); if (device != null) Marshal.ReleaseComObject(device); if (enumerator != null) Marshal.ReleaseComObject(enumerator); }
        }
        public static void ReadSpeakerState(out int? percent, out bool? muted) { Speaker(null, null, CancellationToken.None, out percent, out muted); }
        private static readonly object SpeakerGate = new object();
        internal static readonly OrderedDeviceWrites VolumeRequests = new OrderedDeviceWrites(SpeakerGate);
        internal static readonly OrderedDeviceWrites MuteRequests = new OrderedDeviceWrites(SpeakerGate);
        internal static readonly OrderedDeviceWrites BrightnessRequests = new OrderedDeviceWrites(new object());

        public static bool SetSpeakerVolume(int percent) { return SetSpeakerVolume(percent, VolumeRequests.Reserve(), CancellationToken.None); }
        internal static bool SetSpeakerVolume(int percent, long sequence, CancellationToken token)
        { return VolumeRequests.Run(sequence, token, () => WriteSpeakerVolume(percent, token), false); }
        private static bool WriteSpeakerVolume(int percent, CancellationToken token) { if (percent < 0 || percent > 100) return false; int? actual; bool? muted; return Speaker(percent, null, token, out actual, out muted) && actual == percent; }
        public static bool SetSpeakerMute(bool mute) { return SetSpeakerMute(mute, MuteRequests.Reserve(), CancellationToken.None); }
        internal static bool SetSpeakerMute(bool mute, long sequence, CancellationToken token)
        { return MuteRequests.Run(sequence, token, () => WriteSpeakerMute(mute, token), false); }
        private static bool WriteSpeakerMute(bool mute, CancellationToken token) { int? actual; bool? muted; return Speaker(null, mute, token, out actual, out muted) && muted == mute; }
        public static int? ReadBrightnessPercent() {
            try { using (var search = new ManagementObjectSearcher(@"root\wmi", "SELECT CurrentBrightness FROM WmiMonitorBrightness")) using (var rows = search.Get()) { foreach (ManagementObject row in rows) using (row) return Convert.ToInt32(row["CurrentBrightness"]); } } catch { } return null;
        }
        public static bool SetBrightnessPercent(int percent) { return SetBrightnessPercent(percent, BrightnessRequests.Reserve(), CancellationToken.None); }
        internal static bool SetBrightnessPercent(int percent, long sequence, CancellationToken token)
        { return BrightnessRequests.Run(sequence, token, () => WriteBrightnessPercent(percent, token), false); }
        private static bool WriteBrightnessPercent(int percent, CancellationToken token)
        {
            if (percent < 0 || percent > 100) return false;
            try
            {
                using (var search = new ManagementObjectSearcher(@"root\wmi", "SELECT * FROM WmiMonitorBrightnessMethods"))
                using (var rows = search.Get())
                {
                    foreach (ManagementObject row in rows)
                    using (row)
                    using (ManagementBaseObject args = row.GetMethodParameters("WmiSetBrightness"))
                    {
                        args["Timeout"] = 0u;
                        args["Brightness"] = (byte)percent;
                        token.ThrowIfCancellationRequested();
                        using (ManagementBaseObject result = row.InvokeMethod("WmiSetBrightness", args, null))
                            return result != null && Convert.ToUInt32(result["ReturnValue"]) == 0;
                    }
                }
            }
            catch (OperationCanceledException) { throw; }
            catch { return false; }
            return false;
        }
        private const string RunKey = @"Software\Microsoft\Windows\CurrentVersion\Run";
        public static bool? ReadStartupEnabled() { try { using (RegistryKey key = Registry.CurrentUser.OpenSubKey(RunKey, false)) return key != null && key.GetValue("MechrevoControl") != null; } catch { return null; } }
        internal static string StartupCommand(string exePath, Func<string, bool> exists)
        {
            if (String.IsNullOrEmpty(exePath) || exePath.IndexOf('"') >= 0 || !Path.IsPathRooted(exePath)) return null;
            string tray = Path.Combine(Path.GetDirectoryName(exePath), "MechrevoTray.exe");
            return exists(tray) ? "\"" + tray + "\"" : "\"" + exePath + "\" --minimized";
        }

        public static bool SetStartupEnabled(bool enabled, string exePath)
        {
            try
            {
                string command = enabled ? StartupCommand(exePath, File.Exists) : null;
                if (enabled && command == null) return false;
                using (RegistryKey key = Registry.CurrentUser.CreateSubKey(RunKey))
                {
                    if (key == null) return false;
                    if (enabled) key.SetValue("MechrevoControl", command, RegistryValueKind.String);
                    else key.DeleteValue("MechrevoControl", false);
                    return true;
                }
            }
            catch { return false; }
        }
        public static string ExportDiagnosticsReport(DeviceClientState state, SessionHardwareSnapshot session, HotkeyEventData lastHotkey, bool? winKeyLocked, string appVersion) {
            string path = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory), "MechrevoControl-Diag-" + DateTime.Now.ToString("yyyyMMdd-HHmmss") + ".txt");
            File.WriteAllText(path, BuildDiagnosticsReport(state, session, lastHotkey, winKeyLocked, appVersion), new UTF8Encoding(false));
            return path;
        }

        internal static string BuildDiagnosticsReport(DeviceClientState state, SessionHardwareSnapshot session, HotkeyEventData lastHotkey, bool? winKeyLocked, string appVersion)
        {
            var report = new StringBuilder(); report.AppendLine("机械革命控制台诊断报告"); report.AppendLine("前端版本: " + appVersion); report.AppendLine("时间: " + DateTime.Now.ToString("o"));
            report.AppendLine("连接: " + (state != null ? state.Phase.ToString() : "未知")); DeviceSnapshot snap = state != null ? state.Snapshot : null;
            report.AppendLine("后端版本: " + (snap != null ? snap.ServiceVersion : "未知")); report.AppendLine("模式: " + Formatting.FormatMode(snap != null ? snap.Mode : null));
            report.AppendLine("电池设计容量: " + Formatting.FormatMWh(snap != null ? snap.BatteryDesignMWh : null)); report.AppendLine("电池满充容量: " + Formatting.FormatMWh(snap != null ? snap.BatteryFullMWh : null));
            report.AppendLine("电池健康: " + Formatting.FormatPercent(snap != null ? snap.BatteryHealthPercent : null)); report.AppendLine("循环次数: " + Formatting.FormatCycles(snap != null ? snap.BatteryCycles : null));
            report.AppendLine("亮度: " + (session != null ? Formatting.FormatPercent(session.BrightnessPercent) : "不可用")); report.AppendLine("扬声器: " + (session != null ? Formatting.FormatSpeaker(session.SpeakerVolumePercent, session.SpeakerMuted) : "不可用"));
            report.AppendLine("Wi-Fi 无线电: " + Formatting.FormatRadioState(session == null ? null : session.WifiRadioState));
            report.AppendLine("Wi-Fi 连接: " + Formatting.FormatWifiSummary(session));
            report.AppendLine("SSID: " + (WindowsWlan.DisplaySsid(session == null ? null : session.WifiSsid) ?? "不可用"));
            report.AppendLine("蓝牙无线电: " + Formatting.FormatBluetoothSummary(session));
            report.AppendLine("Win 键锁: " + (winKeyLocked.HasValue ? (winKeyLocked.Value ? "开启" : "关闭") : "未知")); report.AppendLine("最近热键: " + (lastHotkey != null ? lastHotkey.Action : "未知"));
            return report.ToString();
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
        internal static bool IsAllowedSettingsUri(string uri)
        {
            return uri == "ms-settings:network-wifi" || uri == "ms-settings:bluetooth" ||
                   uri == "ms-settings:display" || uri == "ms-settings:sound";
        }

        public static bool OpenWindowsSettings(string uri)
        {
            if (!IsAllowedSettingsUri(uri)) return false;
            try
            {
                using (Process.Start(new ProcessStartInfo(uri) { UseShellExecute = true })) { }
                return true;
            }
            catch (Exception) { return false; }
        }

        private static readonly WirelessRadioController Wireless = new WirelessRadioController(WindowsRadios.OpenAsync, WindowsRadios.RequestAccessAsync);

        // Task pool workers are MTA. A synchronous caller (including an STA shell) can also request a snapshot.
        private static T InBackgroundMta<T>(Func<T> work, CancellationToken token)
        {
            if (Thread.CurrentThread.IsThreadPoolThread && Thread.CurrentThread.GetApartmentState() == ApartmentState.MTA)
                return work();
            return Task.Run(work, token).GetAwaiter().GetResult();
        }

        internal static Task<RadioToggleResult> SetRadioStateAsync(WirelessKind kind, RadioPowerState target, CancellationToken token)
        {
            return Wireless.SetAsync(kind, target, token);
        }

        public static SessionHardwareSnapshot ReadSnapshot() { return ReadSnapshot(CancellationToken.None); }

        internal static SessionHardwareSnapshot ReadSnapshot(CancellationToken token, bool requestWifiDetails = false)
        {
            token.ThrowIfCancellationRequested();
            DisplayRefreshInfo d = ReadDisplayRefreshInfo();
            int? speaker;
            bool? muted;
            ReadSpeakerState(out speaker, out muted);
            var result = new SessionHardwareSnapshot {
                BrightnessPercent = ReadBrightnessPercent(), SpeakerVolumePercent = speaker, SpeakerMuted = muted,
                StartupEnabled = ReadStartupEnabled(), DisplayWidth = d.DisplayWidth, DisplayHeight = d.DisplayHeight,
                RefreshHz = d.CurrentHz, SupportedRefreshHz = d.SupportedHz, MicMuted = ReadMicMuted(),
                CameraConnected = ReadCameraConnected()
            };
            token.ThrowIfCancellationRequested();
            InBackgroundMta(delegate
            {
                WindowsRadios.Read(result, token);
                token.ThrowIfCancellationRequested();
                WindowsRadios.ReadConnectedSsid(result, token);
                WindowsWlan.ReadConnection(result, requestWifiDetails);
                if (!result.WifiConnected.HasValue) result.WifiConnected = ReadWifiConnected();
                return true;
            }, token);
            if (!result.BluetoothPresent.HasValue) result.BluetoothPresent = ReadBluetoothPresent();
            return result;
        }
    }
}
