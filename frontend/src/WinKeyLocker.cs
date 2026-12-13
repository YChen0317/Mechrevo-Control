using System;
using System.Runtime.InteropServices;
using System.Threading;

namespace MechrevoControl.Frontend
{
    public sealed class WinKeyLocker : IDisposable
    {
        private delegate IntPtr LowLevelKeyboardProc(int code, IntPtr wParam, IntPtr lParam);
        [DllImport("user32.dll", SetLastError = true)] private static extern IntPtr SetWindowsHookExW(int id, LowLevelKeyboardProc callback, IntPtr module, uint threadId);
        [DllImport("user32.dll", SetLastError = true)] private static extern bool UnhookWindowsHookEx(IntPtr hook);
        [DllImport("user32.dll")] private static extern IntPtr CallNextHookEx(IntPtr hook, int code, IntPtr wParam, IntPtr lParam);
        [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] private static extern IntPtr GetModuleHandleW(string name);
        private readonly LowLevelKeyboardProc _callback;
        private readonly int _threadId;
        private IntPtr _hook;
        private Mutex _ownership;
        private bool _disposed;
        public WinKeyLocker() { _threadId = Thread.CurrentThread.ManagedThreadId; _callback = HookCallback; }
        public bool IsHookActive { get { return _hook != IntPtr.Zero; } }
        public bool Enabled { get { return IsHookActive; } }
        public bool Enable() {
            if (_disposed) throw new ObjectDisposedException("WinKeyLocker");
            if (Thread.CurrentThread.ManagedThreadId != _threadId || Thread.CurrentThread.GetApartmentState() != ApartmentState.STA) return false;
            if (!IsHookActive)
            {
                bool created;
                try { _ownership = new Mutex(false, @"Local\MechrevoControl.WinKeyHook", out created); }
                catch (UnauthorizedAccessException) { return false; }
                if (created) _hook = SetWindowsHookExW(13, _callback, GetModuleHandleW(null), 0);
                if (!IsHookActive) ReleaseOwnership();
            }
            return IsHookActive;
        }
        private void ReleaseOwnership()
        {
            if (_ownership != null) _ownership.Dispose();
            _ownership = null;
        }
        public void Disable()
        {
            if (!IsHookActive) return;
            if (!UnhookWindowsHookEx(_hook))
            {
                int error = Marshal.GetLastWin32Error();
                if (error != 6 && error != 1404) return;
            }
            _hook = IntPtr.Zero;
            ReleaseOwnership();
        }
        public void Dispose() { Disable(); _disposed = true; }
        private IntPtr HookCallback(int code, IntPtr wParam, IntPtr lParam) {
            if (code >= 0 && IsHookActive) { int key = Marshal.ReadInt32(lParam); if (key == 0x5B || key == 0x5C) return new IntPtr(1); }
            return CallNextHookEx(_hook, code, wParam, lParam);
        }
    }
}
