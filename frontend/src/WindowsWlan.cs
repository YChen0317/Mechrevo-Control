using System;
using System.Runtime.InteropServices;
using System.Globalization;
using System.Text;

namespace MechrevoControl.Frontend
{
    internal static class WindowsWlan
    {
        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        private struct InterfaceInfo
        {
            public Guid Id;
            [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 256)] public string Description;
            public int State;
        }

        [DllImport("wlanapi.dll")] private static extern int WlanOpenHandle(int version, IntPtr reserved, out int negotiated, out IntPtr handle);
        [DllImport("wlanapi.dll")] private static extern int WlanEnumInterfaces(IntPtr handle, IntPtr reserved, out IntPtr list);
        [DllImport("wlanapi.dll")] private static extern int WlanQueryInterface(IntPtr handle, ref Guid id, int opcode, IntPtr reserved, out int size, out IntPtr buffer, IntPtr valueType);
        [DllImport("wlanapi.dll")] private static extern void WlanFreeMemory(IntPtr buffer);
        [DllImport("wlanapi.dll")] private static extern int WlanCloseHandle(IntPtr handle, IntPtr reserved);

        private static string ReadSsid(IntPtr handle, Guid id, out bool denied)
        {
            // WLAN_CONNECTION_ATTRIBUTES starts with two DWORDs, WCHAR profile[256], then DOT11_SSID.
            const int ssidOffset = 8 + 256 * 2;
            IntPtr buffer;
            int size;
            int error = WlanQueryInterface(handle, ref id, 7, IntPtr.Zero, out size, out buffer, IntPtr.Zero);
            denied = error == 5;
            if (error != 0) return null;
            try
            {
                if (size < ssidOffset + 4) return null;
                int length = Marshal.ReadInt32(buffer, ssidOffset);
                if (length <= 0 || length > 32 || length > size - ssidOffset - 4) return null;
                byte[] bytes = new byte[length];
                Marshal.Copy(IntPtr.Add(buffer, ssidOffset + 4), bytes, 0, length);
                return DecodeSsid(bytes);
            }
            finally { WlanFreeMemory(buffer); }
        }

        internal static string DecodeSsid(byte[] bytes)
        {
            if (bytes == null || bytes.Length == 0 || bytes.Length > 32) return null;
            try
            {
                return DisplaySsid(new UTF8Encoding(false, true).GetString(bytes));
            }
            catch (DecoderFallbackException) { return BitConverter.ToString(bytes); }
        }

        internal static string DisplaySsid(string ssid)
        {
            if (String.IsNullOrEmpty(ssid)) return null;
            var text = new StringBuilder(ssid.Length);
            foreach (char ch in ssid)
            {
                var category = Char.GetUnicodeCategory(ch);
                if (Char.IsControl(ch) || category == UnicodeCategory.Format ||
                    category == UnicodeCategory.LineSeparator || category == UnicodeCategory.ParagraphSeparator)
                    text.Append("\\u").Append(((int)ch).ToString("X4", CultureInfo.InvariantCulture));
                else text.Append(ch);
            }
            return text.ToString();
        }

        internal static void RecordSsid(SessionHardwareSnapshot snapshot, string ssid, bool denied)
        {
            if (snapshot.WifiSsid != null) return;
            snapshot.WifiSsid = DisplaySsid(ssid);
            snapshot.WifiSsidAccessDenied = snapshot.WifiSsid == null && (snapshot.WifiSsidAccessDenied || denied);
        }

        private static RadioPowerState? ReadRadioState(IntPtr handle, Guid id)
        {
            IntPtr buffer;
            int size;
            if (WlanQueryInterface(handle, ref id, 4, IntPtr.Zero, out size, out buffer, IntPtr.Zero) != 0) return null;
            try
            {
                if (size < 4) return null;
                int count = Marshal.ReadInt32(buffer);
                if (count < 1 || count > (size - 4) / 12) return null;
                bool allHardwareOff = true, unknown = false;
                for (int i = 0; i < count; i++)
                {
                    // WLAN_PHY_RADIO_STATE contains the PHY index, software state and hardware state.
                    int software = Marshal.ReadInt32(buffer, 8 + i * 12);
                    int hardware = Marshal.ReadInt32(buffer, 12 + i * 12);
                    if (hardware == 1 && software == 1) return RadioPowerState.On;
                    allHardwareOff &= hardware == 2;
                    unknown |= hardware != 2 && (hardware != 1 || software != 2);
                }
                if (unknown) return RadioPowerState.Unknown;
                return allHardwareOff ? RadioPowerState.Disabled : RadioPowerState.Off;
            }
            finally { WlanFreeMemory(buffer); }
        }

        internal static void ReadConnection(SessionHardwareSnapshot snapshot, bool requestDetails)
        {
            IntPtr handle = IntPtr.Zero, list = IntPtr.Zero;
            try
            {
                int version;
                if (WlanOpenHandle(2, IntPtr.Zero, out version, out handle) != 0) return;
                if (WlanEnumInterfaces(handle, IntPtr.Zero, out list) != 0) return;
                int count = Marshal.ReadInt32(list);
                int stride = Marshal.SizeOf(typeof(InterfaceInfo));
                snapshot.WifiConnected = snapshot.WifiSsid != null;
                for (int i = 0; i < count; i++)
                {
                    IntPtr item = IntPtr.Add(list, checked(8 + i * stride));
                    var adapter = (InterfaceInfo)Marshal.PtrToStructure(item, typeof(InterfaceInfo));
                    if (count == 1 && !snapshot.WifiRadioState.HasValue)
                        snapshot.WifiRadioState = ReadRadioState(handle, adapter.Id);
                    if (adapter.State != 1 && adapter.State != 2) continue; // connected / ad hoc network formed
                    snapshot.WifiConnected = true;
                    if (!requestDetails || snapshot.WifiSsid != null) break;
                    bool denied;
                    string ssid = ReadSsid(handle, adapter.Id, out denied);
                    RecordSsid(snapshot, ssid, denied);
                    if (snapshot.WifiSsid != null) break;
                }
            }
            catch (Exception) { /* Native WLAN may be absent, stopped, or restricted by privacy settings. */ }
            finally
            {
                if (list != IntPtr.Zero) WlanFreeMemory(list);
                if (handle != IntPtr.Zero) WlanCloseHandle(handle, IntPtr.Zero);
            }
        }
    }
}

