using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Security.Principal;
using System.Security.AccessControl;
using System.Text.RegularExpressions;
using System.Threading;
using System.Threading.Tasks;
using System.Diagnostics;

namespace MechrevoControl.Frontend
{
    internal sealed class SessionOptions
    {
        internal bool Demo, Minimized, WindowOnly, ReadOnly;
        internal string OpenToken;
        internal string Pipe = IpcProtocol.DefaultPipeName;

        internal static SessionOptions Parse(string[] args)
        {
            var options = new SessionOptions();
            foreach (string arg in args ?? new string[0])
            {
                if (String.Equals(arg, "--demo", StringComparison.OrdinalIgnoreCase)) options.Demo = true;
                else if (String.Equals(arg, "--minimized", StringComparison.OrdinalIgnoreCase)) options.Minimized = true;
                else if (String.Equals(arg, "--window-only", StringComparison.OrdinalIgnoreCase)) options.WindowOnly = true;
                else if (String.Equals(arg, "--allow-elevated", StringComparison.OrdinalIgnoreCase)) options.ReadOnly = true;
                else if (arg != null && arg.StartsWith("--open-token=", StringComparison.Ordinal))
                {
                    options.OpenToken = arg.Substring("--open-token=".Length);
                    if (!Regex.IsMatch(options.OpenToken, @"\A[0-9]{1,10}-[0-9]{1,20}\z")) return null;
                }
                else if (arg != null && arg.StartsWith("--pipe=", StringComparison.OrdinalIgnoreCase))
                {
                    string name = arg.Substring("--pipe=".Length);
                    if (!Regex.IsMatch(name, @"\A(?!\.)[a-zA-Z0-9_.-]{1,200}(?<!\.)\z")) return null;
                    options.Pipe = name;
                }
            }
            return options;
        }

        internal bool HostedByTray(Func<bool> running)
        {
            return !Demo && !ReadOnly && (WindowOnly || running());
        }

        internal string LegacySuffix
        {
            get
            {
                // 1.0 kept the original casing and flattened dots. Never let a custom
                // pipe alias target the production window through that lossy mapping.
                if (Demo || ReadOnly) return null;
                string legacy = "Live_" + Pipe.Replace('.', '_');
                if (String.Equals(legacy, "Live_Mechrevo_Control_v1", StringComparison.OrdinalIgnoreCase) &&
                    !String.Equals(Pipe, IpcProtocol.DefaultPipeName, StringComparison.OrdinalIgnoreCase)) return null;
                return legacy == InstanceSuffix ? null : legacy;
            }
        }

        internal string InstanceSuffix
        {
            get
            {
                // Preserve the original installer's exit endpoint for the production pipe.
                if (ReadOnly) return (Demo ? "DemoDiagnostic_" : "Diagnostic_") + Pipe.ToLowerInvariant();
                if (Demo) return "Demo";
                return String.Equals(Pipe, IpcProtocol.DefaultPipeName, StringComparison.OrdinalIgnoreCase)
                    ? "Live_Mechrevo_Control_v1" : "LivePipe_" + Pipe.ToLowerInvariant();
            }
        }
    }

    internal sealed class TraySession
    {
        private readonly string key;
        internal TraySession(string pipe) { key = pipe.ToLowerInvariant(); }
        internal string Name(string kind) { return @"Local\MechrevoControl.Tray." + kind + "." + key; }
        internal string ChangedName { get { return @"Local\MechrevoControl.Frontend.TrayChanged." + key; } }

        internal bool Running() { return State("HostReady") == true; }

        internal bool? WinKeyActive() { return Running() ? State("WinKeyActive") : null; }

        private bool? State(string kind)
        {
            using (var signal = SessionEntry.OpenEvent(Name(kind), EventWaitHandleRights.Synchronize))
                return signal == null ? (bool?)null : signal.WaitOne(0);
        }

        internal bool Signal(string kind)
        {
            return Running() && SessionEntry.Signal(Name(kind));
        }

        internal async Task<bool> RequestWinKeyAsync(bool target, CancellationToken token, int timeoutMs = 1800)
        {
            token.ThrowIfCancellationRequested();
            if (!Running()) return false;
            // Withdraw an unconsumed opposite target left by a previous timeout.
            using (var old = SessionEntry.OpenEvent(Name(target ? "WinKeyOff" : "WinKeyOn"), EventWaitHandleRights.Modify))
                if (old != null && !old.Reset()) return false;
            using (var ack = SessionEntry.OpenEvent(Name("WinKeyAck"),
                EventWaitHandleRights.Synchronize | EventWaitHandleRights.Modify))
            {
                if (ack == null || !ack.Reset() || !Signal(target ? "WinKeyOn" : "WinKeyOff")) return false;
                var elapsed = Stopwatch.StartNew();
                while (elapsed.ElapsedMilliseconds < timeoutMs && Running())
                {
                    if (ack.WaitOne(0) && WinKeyActive() == target) return true;
                    await Task.Delay(30, token).ConfigureAwait(false);
                }
                return false;
            }
        }
    }

    internal static class SessionEntry
    {
        [DllImport("advapi32.dll", SetLastError = true)]
        private static extern bool GetTokenInformation(IntPtr token, int kind, out int value, int size, out int returned);

        internal delegate bool QueryToken(int kind, out int value, out int returned);

        internal static int ReadElevationType()
        {
            using (WindowsIdentity identity = WindowsIdentity.GetCurrent())
                return CheckElevation(delegate(int kind, out int value, out int returned)
                {
                    return GetTokenInformation(identity.Token, kind, out value, sizeof(int), out returned);
                });
        }

        internal static int CheckElevation(QueryToken query)
        {
            int kind, returned, elevated;
            if (!query(18, out kind, out returned) || returned != sizeof(int) || kind < 1 || kind > 3)
                throw new Win32Exception("无法验证令牌类型。");
            if (kind != 1) return kind;
            if (!query(20, out elevated, out returned) || returned != sizeof(int))
                throw new Win32Exception("无法验证令牌提升状态。");
            return elevated == 0 ? 1 : 2;
        }

        internal static bool AllowStart(string[] args, Func<int> readElevation)
        {
            int kind = readElevation();
            return kind == 1 || kind == 3 || (kind == 2 && args != null && Array.Exists(args,
                arg => string.Equals(arg, "--allow-elevated", StringComparison.OrdinalIgnoreCase)));
        }

        internal static EventWaitHandle OpenEvent(string name, EventWaitHandleRights rights)
        {
            try
            {
                EventWaitHandle handle;
                return EventWaitHandle.TryOpenExisting(name, rights, out handle) ? handle : null;
            }
            catch (UnauthorizedAccessException) { return null; }
        }

        internal static bool Signal(string name)
        {
            using (var handle = OpenEvent(name, EventWaitHandleRights.Modify))
                return handle != null && handle.Set();
        }

        internal static string WriteName(string pipe)
        {
            return @"Local\MechrevoControl.ControlWrite." + pipe.ToLowerInvariant();
        }

        internal const string BusyMessage = "另一端正在执行控制操作，请稍候";

        internal static bool Enter(Mutex gate, int timeout)
        {
            try { return gate.WaitOne(timeout); }
            catch (AbandonedMutexException) { return true; }
        }

        // A Windows mutex must be released by its acquiring thread. Only this short-lived
        // worker waits for the async preflight, single RPC and readback. Never block the UI.
        internal static Task<T> ControlWrite<T>(string pipe, Func<Task<T>> action, T busy, CancellationToken token)
        {
            return Task.Factory.StartNew(delegate
            {
                using (var gate = new Mutex(false, WriteName(pipe)))
                {
                    if (!Enter(gate, 0)) return busy;
                    try
                    {
                        token.ThrowIfCancellationRequested();
                        return action().GetAwaiter().GetResult();
                    }
                    finally { gate.ReleaseMutex(); }
                }
            }, token, TaskCreationOptions.LongRunning, TaskScheduler.Default);
        }
    }

    internal sealed class FrontendInstance : IDisposable
    {
        private const string Prefix = @"Local\MechrevoControl.Frontend.";
        private readonly Mutex owner;
        private readonly EventWaitHandle version, closing, acknowledged;
        internal readonly EventWaitHandle Activate;

        private FrontendInstance(string suffix, Mutex mutex)
        {
            owner = mutex;
            Activate = new EventWaitHandle(false, EventResetMode.AutoReset, Prefix + "Activate." + suffix);
            acknowledged = new EventWaitHandle(false, EventResetMode.AutoReset, Prefix + "Activated." + suffix);
            closing = new EventWaitHandle(false, EventResetMode.ManualReset, Prefix + "Closing." + suffix);
            closing.Reset();
            version = new EventWaitHandle(true, EventResetMode.ManualReset, Prefix + "V11." + suffix);
            version.Set();
        }

        private static bool LegacyRunning(string suffix)
        {
            Mutex mutex;
            if (!Mutex.TryOpenExisting(Prefix + suffix, MutexRights.Synchronize, out mutex)) return false;
            mutex.Dispose();
            using (var marker = SessionEntry.OpenEvent(Prefix + "V11." + suffix, EventWaitHandleRights.Synchronize))
                return marker == null;
        }

        // Serialize contenders, not the lifetime of the window. A losing handle must
        // close immediately or it would keep the previous instance marker alive.
        internal static FrontendInstance Claim(string suffix, bool hosted, int timeout = 3000, string legacySuffix = null)
        {
            var elapsed = Stopwatch.StartNew();
            using (var gate = new Mutex(false, Prefix + "Entry." + suffix))
            {
                if (!SessionEntry.Enter(gate, timeout)) throw new TimeoutException("等待主窗口交接超时。");
                try
                {
                    bool stoppingLegacy = false, foundLegacy = false;
                    if (hosted && legacySuffix != null)
                    {
                        bool sent = false;
                        while (LegacyRunning(legacySuffix))
                        {
                            if (!sent) sent = SessionEntry.Signal(Prefix + "Exit." + legacySuffix);
                            if (elapsed.ElapsedMilliseconds >= timeout)
                                throw new TimeoutException("旧版控制台退出超时，请先退出 1.0.0 主窗口及托盘后再打开。");
                            Thread.Sleep(20);
                        }
                    }
                    while (elapsed.ElapsedMilliseconds < timeout)
                    {
                        bool created;
                        var mutex = new Mutex(false, Prefix + suffix, out created);
                        if (created) return new FrontendInstance(suffix, mutex);
                        mutex.Dispose();
                        using (var v11 = SessionEntry.OpenEvent(Prefix + "V11." + suffix, EventWaitHandleRights.Synchronize))
                        {
                            if (v11 == null)
                            {
                                if (!hosted && SessionEntry.Signal(Prefix + "Activate." + suffix)) return null;
                                foundLegacy = hosted;
                                if (hosted && !stoppingLegacy)
                                    stoppingLegacy = SessionEntry.Signal(Prefix + "Exit." + suffix);
                            }
                            else
                            {
                                using (var end = SessionEntry.OpenEvent(Prefix + "Closing." + suffix, EventWaitHandleRights.Synchronize))
                                using (var ack = SessionEntry.OpenEvent(Prefix + "Activated." + suffix,
                                    EventWaitHandleRights.Modify | EventWaitHandleRights.Synchronize))
                                {
                                    if (end != null && !end.WaitOne(0) && ack != null && ack.Reset() &&
                                        SessionEntry.Signal(Prefix + "Activate." + suffix))
                                    {
                                        int left = Math.Max(0, timeout - (int)elapsed.ElapsedMilliseconds);
                                        if (WaitHandle.WaitAny(new WaitHandle[] { end, ack }, Math.Min(500, left)) == 1 &&
                                            !end.WaitOne(0)) return null;
                                    }
                                }
                            }
                        }
                        Thread.Sleep(20);
                    }
                    throw new TimeoutException(foundLegacy
                        ? "旧版控制台退出超时，请先退出 1.0.0 主窗口及托盘后再打开。"
                        : "主窗口未确认激活或退出，请稍后重试。");
                }
                finally { gate.ReleaseMutex(); }
            }
        }

        internal void Confirm() { if (!closing.WaitOne(0)) acknowledged.Set(); }
        private bool disposed;
        internal void BeginClose() { closing.Set(); }
        public void Dispose()
        {
            if (disposed) return;
            disposed = true;
            BeginClose();
            Activate.Dispose();
            acknowledged.Dispose();
            owner.Dispose();
            closing.Dispose();
            version.Dispose();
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
