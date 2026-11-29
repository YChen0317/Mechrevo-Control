using System;
using System.Collections.Generic;
using System.Management;
using System.Net.NetworkInformation;
using System.Runtime.InteropServices;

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
        public bool? MicMuted { get; set; }
        public bool? CameraConnected { get; set; }
        public bool? WifiConnected { get; set; }
        public bool? BluetoothPresent { get; set; }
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
        public static RefreshRateResult SetRefreshRate(int targetHz)
        {
            var result = new RefreshRateResult();
            try {
                DisplayRefreshInfo info = ReadDisplayRefreshInfo();
                if (Array.IndexOf(info.SupportedHz, targetHz) < 0) { result.Error = "不支持的刷新率"; return result; }
                DEVMODE mode = NewMode(); if (!EnumDisplaySettingsW(null, -1, ref mode)) { result.Error = "无法读取显示模式"; return result; }
                mode.fields = 0x400000; mode.displayFrequency = targetHz;
                int code = ChangeDisplaySettingsExW(null, ref mode, IntPtr.Zero, 2, IntPtr.Zero);
                if (code == 0) code = ChangeDisplaySettingsExW(null, ref mode, IntPtr.Zero, 0, IntPtr.Zero);
                result.ConfirmedHz = ReadDisplayRefreshInfo().CurrentHz; result.Ok = code == 0 && result.ConfirmedHz == targetHz;
                if (!result.Ok) result.Error = "刷新率设置或读回失败 (" + code + ")";
            } catch (Exception ex) { result.Error = ex.Message; }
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
        public static SessionHardwareSnapshot ReadSnapshot() { DisplayRefreshInfo d = ReadDisplayRefreshInfo(); return new SessionHardwareSnapshot { DisplayWidth = d.DisplayWidth, DisplayHeight = d.DisplayHeight, RefreshHz = d.CurrentHz, SupportedRefreshHz = d.SupportedHz, MicMuted = ReadMicMuted(), CameraConnected = ReadCameraConnected(), WifiConnected = ReadWifiConnected(), BluetoothPresent = ReadBluetoothPresent() }; }
    }
}
