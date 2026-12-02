using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Security.Principal;
using System.Threading;

namespace MechrevoControl.Frontend
{
    internal static class SessionEntry
    {
        [DllImport("advapi32.dll", SetLastError = true)]
        private static extern bool GetTokenInformation(IntPtr token, int kind, out int value, int size, out int returned);

        internal static int ReadElevationType()
        {
            using (WindowsIdentity identity = WindowsIdentity.GetCurrent())
            {
                int value, returned;
                if (!GetTokenInformation(identity.Token, 18, out value, sizeof(int), out returned))
                    throw new Win32Exception(Marshal.GetLastWin32Error());
                return value;
            }
        }

        internal static bool AllowStart(string[] args, Func<int> readElevation)
        {
            return readElevation() != 2 || (args != null && Array.Exists(args,
                arg => string.Equals(arg, "--allow-elevated", StringComparison.OrdinalIgnoreCase)));
        }
    }

    internal sealed class SessionExit : IDisposable
    {
        private readonly EventWaitHandle signal;
        private readonly RegisteredWaitHandle registration;

        internal SessionExit(string suffix, Action shutdown)
        {
            signal = new EventWaitHandle(false, EventResetMode.AutoReset, @"Local\MechrevoControl.Frontend.Exit." + suffix);
            registration = ThreadPool.RegisterWaitForSingleObject(signal, delegate { shutdown(); }, null, Timeout.Infinite, true);
        }

        public void Dispose()
        {
            registration.Unregister(null);
            signal.Dispose();
        }
    }
}
