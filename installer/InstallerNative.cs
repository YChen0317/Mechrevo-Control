using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.IO.Pipes;
using System.Runtime.InteropServices;
using System.Security.Principal;
using System.Text;
using System.Threading.Tasks;
using System.Web.Script.Serialization;
using Microsoft.Win32.SafeHandles;

namespace Mechrevo.Installer
{
    // Pin the ProgramData child before trusting its ACL. Both attributes and
    // security come from the same non-following, non-delete-sharing handle.
    public sealed class StoreLease : IDisposable
    {
        private readonly SafeFileHandle handle;
        public readonly byte[] Descriptor;

        [StructLayout(LayoutKind.Sequential)]
        private struct FileTag { public uint Attributes, Tag; }
        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern SafeFileHandle CreateFile(string path, int access, int share,
            IntPtr security, int disposition, int flags, IntPtr template);
        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool GetFileInformationByHandleEx(SafeFileHandle file, int kind, out FileTag info, int size);
        [DllImport("advapi32.dll")]
        private static extern int GetSecurityInfo(SafeFileHandle handle, int objectType, int flags, IntPtr owner,
            IntPtr group, IntPtr dacl, IntPtr sacl, out IntPtr security);
        [DllImport("advapi32.dll")]
        private static extern int GetSecurityDescriptorLength(IntPtr security);
        [DllImport("kernel32.dll")]
        private static extern IntPtr LocalFree(IntPtr pointer);

        public StoreLease(string path)
        {
            handle = CreateFile(path, 0x20081, 3, IntPtr.Zero, 3, 0x02200000, IntPtr.Zero);
            if (handle.IsInvalid) throw new Win32Exception();
            try {
                FileTag tag;
                if (!GetFileInformationByHandleEx(handle, 9, out tag, Marshal.SizeOf(typeof(FileTag)))) throw new Win32Exception();
                if ((tag.Attributes & 0x410) != 0x10) throw new IOException("Invalid installer store");
                IntPtr descriptor;
                int error = GetSecurityInfo(handle, 1, 5, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, out descriptor);
                if (error != 0) throw new Win32Exception(error);
                try {
                    Descriptor = new byte[GetSecurityDescriptorLength(descriptor)];
                    Marshal.Copy(descriptor, Descriptor, 0, Descriptor.Length);
                } finally { LocalFree(descriptor); }
            } catch { handle.Dispose(); throw; }
        }

        public void Dispose() { handle.Dispose(); }
    }

    public static class Paths
    {
        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern SafeFileHandle CreateFile(string path, int access, int share, IntPtr security,
            int disposition, int flags, IntPtr template);
        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern int GetFinalPathNameByHandle(SafeFileHandle handle, StringBuilder name, int size, int flags);

        public static string Resolve(string path)
        {
            string ancestor = path;
            while (!Directory.Exists(ancestor) && !File.Exists(ancestor))
            {
                ancestor = Path.GetDirectoryName(ancestor);
                if (ancestor == null) throw new DirectoryNotFoundException(path);
            }
            using (var handle = CreateFile(ancestor, 0, 7, IntPtr.Zero, 3, 0x02000000, IntPtr.Zero))
            {
                if (handle.IsInvalid) throw new Win32Exception();
                var name = new StringBuilder(32768);
                int size = GetFinalPathNameByHandle(handle, name, name.Capacity, 0);
                if (size <= 0 || size >= name.Capacity) throw new Win32Exception();
                string final = name.ToString();
                if (!final.StartsWith(@"\\?\", StringComparison.Ordinal)) throw new IOException("Invalid volume path");
                return Path.Combine(final.Substring(4), path.Substring(ancestor.Length).TrimStart('\\'));
            }
        }
    }

    public static class Desktop
    {
        [DllImport("user32.dll")]
        private static extern IntPtr GetShellWindow();
        [DllImport("user32.dll")]
        private static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
        [DllImport("shell32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern IntPtr CommandLineToArgvW(string line, out int count);
        [DllImport("kernel32.dll")]
        private static extern IntPtr LocalFree(IntPtr pointer);

        public static string InstanceSuffix(string line)
        {
            if (string.IsNullOrEmpty(line)) return null;
            int count;
            IntPtr argv = CommandLineToArgvW(line, out count);
            if (argv == IntPtr.Zero) throw new Win32Exception();
            try {
                string pipe = "Mechrevo.Control.v1";
                for (int i = 1; i < count; i++) {
                    string arg = Marshal.PtrToStringUni(Marshal.ReadIntPtr(argv, i * IntPtr.Size));
                    if (string.Equals(arg, "--demo", StringComparison.OrdinalIgnoreCase)) return "Demo";
                    if (arg.StartsWith("--pipe=", StringComparison.OrdinalIgnoreCase)) pipe = arg.Substring(7);
                }
                return "Live_" + pipe.Replace('.', '_');
            } finally { LocalFree(argv); }
        }

        public static uint ShellPid()
        {
            uint pid;
            GetWindowThreadProcessId(GetShellWindow(), out pid);
            return pid;
        }
    }

    public static class Transport
    {
        public static string Request(string name, bool disable, int timeout)
        {
            var clock = Stopwatch.StartNew();
            using (var pipe = new NamedPipeClientStream(".", name,
                PipeAccessRights.ReadWrite | PipeAccessRights.Synchronize, PipeOptions.Asynchronous,
                TokenImpersonationLevel.Identification, HandleInheritability.None))
            {
                pipe.Connect(timeout);
                var id = Guid.NewGuid().ToString("N");
                var json = new JavaScriptSerializer();
                var args = new Dictionary<string, object> {
                    { "v", 1 }, { "requestId", id }, { "method", disable ? "setDailySmooth" : "getSnapshot" }
                };
                if (disable) args["enabled"] = false;
                var utf8 = new UTF8Encoding(false, true);
                byte[] request = utf8.GetBytes(json.Serialize(args) + "\n");
                Wait(pipe.WriteAsync(request, 0, request.Length), clock, timeout);
                var bytes = new List<byte>();
                var buffer = new byte[2048];
                while (bytes.Count < 65536)
                {
                    var read = pipe.ReadAsync(buffer, 0, buffer.Length);
                    Wait(read, clock, timeout);
                    int count = read.GetAwaiter().GetResult();
                    if (count == 0) throw new EndOfStreamException();
                    for (int i = 0; i < count; i++)
                    {
                        if (buffer[i] != 10) { bytes.Add(buffer[i]); continue; }
                        var reply = json.Deserialize<Dictionary<string, object>>(utf8.GetString(bytes.ToArray()));
                        if (!object.Equals(reply["v"], 1) || !object.Equals(reply["requestId"], id)
                            || !reply.ContainsKey("result")) throw new IOException("Invalid IPC response");
                        return json.Serialize(reply["result"]);
                    }
                }
                throw new IOException("IPC response too large");
            }
        }

        private static void Wait(Task io, Stopwatch clock, int timeout)
        {
            int remaining = (int)Math.Max(0L, timeout - clock.ElapsedMilliseconds);
            if (!io.Wait(remaining)) throw new TimeoutException("IPC timeout");
        }
    }

    public static class Recovery
    {
        [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
        private struct Failure {
            public uint Reset;
            public IntPtr Message, Command;
            public int Count;
            public IntPtr Actions;
        }

        public sealed class Policy {
            public uint Reset;
            public string Message, Command;
            public int[] Actions;
        }

        [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern IntPtr OpenSCManager(string host, string database, int access);
        [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern IntPtr OpenService(IntPtr scm, string name, int access);
        [DllImport("advapi32.dll", SetLastError = true)]
        private static extern bool CloseServiceHandle(IntPtr handle);
        [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern bool QueryServiceConfig2(IntPtr service, int info, IntPtr buffer, int size, out int needed);
        [DllImport("advapi32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern bool ChangeServiceConfig2(IntPtr service, int info, ref Failure value);
        [DllImport("advapi32.dll", SetLastError = true)]
        private static extern bool ControlService(IntPtr service, int code, [Out] int[] status);

        private static void WithService(int access, Action<IntPtr> action)
        {
            IntPtr scm = OpenSCManager(null, null, 1);
            if (scm == IntPtr.Zero) throw new Win32Exception();
            try {
                IntPtr svc = OpenService(scm, "MechrevoControl", access);
                if (svc == IntPtr.Zero) throw new Win32Exception();
                try { action(svc); } finally { CloseServiceHandle(svc); }
            } finally { CloseServiceHandle(scm); }
        }

        public static bool Exists()
        {
            IntPtr scm = OpenSCManager(null, null, 1);
            if (scm == IntPtr.Zero) throw new Win32Exception();
            try {
                IntPtr svc = OpenService(scm, "MechrevoControl", 4);
                if (svc != IntPtr.Zero) { CloseServiceHandle(svc); return true; }
                int code = Marshal.GetLastWin32Error();
                if (code == 1060) return false;
                if (code == 1072) return true;
                throw new Win32Exception(code);
            } finally { CloseServiceHandle(scm); }
        }

        public static void Stop()
        {
            WithService(32, delegate(IntPtr svc) {
                if (!ControlService(svc, 1, new int[7]) && Marshal.GetLastWin32Error() != 1062)
                    throw new Win32Exception();
            });
        }

        public static string Capture()
        {
            var policy = new Policy();
            WithService(1, delegate(IntPtr svc) {
                int size;
                QueryServiceConfig2(svc, 2, IntPtr.Zero, 0, out size);
                if (size == 0) throw new Win32Exception();
                IntPtr buffer = Marshal.AllocHGlobal(size);
                try {
                    if (!QueryServiceConfig2(svc, 2, buffer, size, out size)) throw new Win32Exception();
                    var info = (Failure)Marshal.PtrToStructure(buffer, typeof(Failure));
                    policy.Reset = info.Reset;
                    policy.Message = Marshal.PtrToStringUni(info.Message);
                    policy.Command = Marshal.PtrToStringUni(info.Command);
                    policy.Actions = new int[checked(info.Count * 2)];
                    if (info.Count > 0) Marshal.Copy(info.Actions, policy.Actions, 0, policy.Actions.Length);
                } finally { Marshal.FreeHGlobal(buffer); }
            });
            return new JavaScriptSerializer().Serialize(policy);
        }

        public static void Apply(string snapshot)
        {
            var policy = snapshot == null ? new Policy { Actions = new int[0] }
                : new JavaScriptSerializer().Deserialize<Policy>(snapshot);
            WithService(2 | 16, delegate(IntPtr svc) {
                var info = new Failure { Reset = policy.Reset, Count = policy.Actions.Length / 2 };
                // A non-null pointer with zero actions clears the recovery list in SCM.
                info.Actions = Marshal.AllocHGlobal(Math.Max(1, policy.Actions.Length * 4));
                try {
                    Marshal.Copy(policy.Actions, 0, info.Actions, policy.Actions.Length);
                    info.Message = Marshal.StringToHGlobalUni(policy.Message);
                    info.Command = Marshal.StringToHGlobalUni(policy.Command);
                    if (!ChangeServiceConfig2(svc, 2, ref info)) throw new Win32Exception();
                } finally {
                    Marshal.FreeHGlobal(info.Actions);
                    Marshal.FreeHGlobal(info.Message);
                    Marshal.FreeHGlobal(info.Command);
                }
            });
        }
        public static void Clear() { Apply(null); }
    }
}
