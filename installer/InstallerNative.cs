using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.IO.Pipes;
using System.Runtime.InteropServices;
using System.Security.AccessControl;
using System.Security.Principal;
using System.Text;
using System.Threading;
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
        private readonly string path;
        private readonly FileInfo identity;
        public StoreLease InstallerLock { get; private set; }

        [StructLayout(LayoutKind.Sequential)]
        private struct FileInfo {
            public uint Attributes;
            public System.Runtime.InteropServices.ComTypes.FILETIME Created, Accessed, Written;
            public uint Volume, SizeHigh, SizeLow, Links, IndexHigh, IndexLow;
        }
        [StructLayout(LayoutKind.Sequential)]
        private struct UnicodeString {
            public ushort Length, MaximumLength;
            public IntPtr Buffer;
        }
        [StructLayout(LayoutKind.Sequential)]
        private struct ObjectAttributes {
            public int Length;
            public IntPtr RootDirectory, ObjectName;
            public uint Attributes;
            public IntPtr SecurityDescriptor, SecurityQualityOfService;
        }
        [StructLayout(LayoutKind.Sequential)]
        private struct IoStatusBlock {
            public IntPtr Status, Information;
        }
        [DllImport("ntdll.dll")]
        private static extern int NtCreateFile(out SafeFileHandle file, int access, ref ObjectAttributes attributes,
            out IoStatusBlock result, IntPtr allocation, int fileAttributes, int share, int disposition,
            int options, IntPtr ea, int eaLength);
        [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
        private static extern SafeFileHandle CreateFile(string path, int access, int share,
            IntPtr security, int disposition, int flags, IntPtr template);
        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool GetFileInformationByHandle(SafeFileHandle file, out FileInfo info);
        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool GetFileInformationByHandleEx(SafeFileHandle file, int infoClass,
            [Out] byte[] buffer, int size);
        [DllImport("advapi32.dll")]
        private static extern int GetSecurityInfo(SafeFileHandle handle, int objectType, int flags, IntPtr owner,
            IntPtr group, IntPtr dacl, IntPtr sacl, out IntPtr security);
        [DllImport("advapi32.dll")]
        private static extern int GetSecurityDescriptorLength(IntPtr security);
        [DllImport("ntdll.dll")]
        private static extern int NtSetSecurityObject(SafeFileHandle file, uint flags, byte[] descriptor);
        [DllImport("ntdll.dll")]
        private static extern int RtlNtStatusToDosError(int status);
        [DllImport("kernel32.dll")]
        private static extern IntPtr LocalFree(IntPtr pointer);

        private const int DirectoryFlags = 0x02200000; // BACKUP_SEMANTICS | OPEN_REPARSE_POINT
        public StoreLease(string path) : this(path, true,
            CreateFile(path, 0x20081, 3, IntPtr.Zero, 3, DirectoryFlags, IntPtr.Zero)) { }

        private StoreLease(string path, bool directory, SafeFileHandle file)
        {
            this.path = path;
            handle = file;
            if (handle.IsInvalid) {
                var error = new Win32Exception();
                throw new IOException("无法锁定路径：" + path + " (" + error.Message + ")", error);
            }
            try { identity = VerifyType(directory); } catch { handle.Dispose(); throw; }
        }

        private FileInfo VerifyType(bool directory)
        {
            FileInfo info;
            if (!GetFileInformationByHandle(handle, out info)) throw new Win32Exception();
            if ((info.Attributes & 0x410) != (directory ? 0x10 : 0))
                throw new IOException("路径类型不符或存在重解析点：" + path);
            if (!directory && info.Links != 1) throw new IOException("文件含硬链接：" + path);
            return info;
        }

        public StoreLease LockForMigration(string ownerSid)
        {
            // Keep the original directory pinned. FILE_ADD_FILE with share-read
            // excludes another migrator and outstanding writers during inspection.
            int access = 0x60083; // READ_CONTROL | WRITE_DAC | READ_ATTRIBUTES | LIST_DIRECTORY | ADD_FILE
            if (new RawSecurityDescriptor(Descriptor, 0).Owner.Value != ownerSid) access |= 0x80000;
            var writer = new StoreLease(path, true,
                CreateFile(path, access, 1, IntPtr.Zero, 3, DirectoryFlags, IntPtr.Zero));
            if (identity.Volume == writer.identity.Volume && identity.IndexHigh == writer.identity.IndexHigh &&
                identity.IndexLow == writer.identity.IndexLow) return writer;
            writer.Dispose();
            throw new IOException("数据目录已被替换：" + path);
        }

        public IEnumerable<string> EntryNames()
        {
            var buffer = new byte[4096];
            int infoClass = 15; // FileFullDirectoryRestartInfo, then FileFullDirectoryInfo
            while (GetFileInformationByHandleEx(handle, infoClass, buffer, buffer.Length)) {
                infoClass = 14;
                int offset = 0;
                while (true) {
                    // FILE_FULL_DIR_INFO ends with EaSize followed by the counted UTF-16 name.
                    int next = BitConverter.ToInt32(buffer, offset);
                    int length = BitConverter.ToInt32(buffer, offset + 60);
                    string name = Encoding.Unicode.GetString(buffer, offset + 68, length);
                    if (name != "." && name != "..") yield return name;
                    if (next == 0) break;
                    offset = checked(offset + next);
                }
            }
            int error = Marshal.GetLastWin32Error();
            if (error != 18) throw new Win32Exception(error); // ERROR_NO_MORE_FILES
        }

        // Only fixed, single-component names reach NtCreateFile. The directory handle
        // anchors lookup, OBJ_DONT_REPARSE rejects redirection and OPEN_REPARSE_POINT
        // lets VerifyType inspect the opened leaf itself.
        private StoreLease OpenChild(string name, int access, int share, int disposition, byte[] security)
        {
            string childPath = Path.Combine(path, name);
            byte[] nameBytes = Encoding.Unicode.GetBytes(name);
            int header = Marshal.SizeOf(typeof(UnicodeString));
            IntPtr storage = Marshal.AllocHGlobal(header + security.Length + nameBytes.Length);
            bool held = false;
            try {
                handle.DangerousAddRef(ref held);
                IntPtr descriptor = IntPtr.Add(storage, header);
                var unicode = new UnicodeString {
                    Length = (ushort)nameBytes.Length, MaximumLength = (ushort)nameBytes.Length,
                    Buffer = IntPtr.Add(descriptor, security.Length)
                };
                Marshal.StructureToPtr(unicode, storage, false);
                Marshal.Copy(nameBytes, 0, unicode.Buffer, nameBytes.Length);
                if (security.Length != 0) Marshal.Copy(security, 0, descriptor, security.Length);
                var attributes = new ObjectAttributes {
                    Length = Marshal.SizeOf(typeof(ObjectAttributes)), RootDirectory = handle.DangerousGetHandle(),
                    ObjectName = storage, Attributes = 0x1040, // OBJ_DONT_REPARSE | OBJ_CASE_INSENSITIVE
                    SecurityDescriptor = security.Length == 0 ? IntPtr.Zero : descriptor
                };
                SafeFileHandle child;
                IoStatusBlock result;
                int status = NtCreateFile(out child, access, ref attributes, out result, IntPtr.Zero, 0,
                    share, disposition, 0x00200000, IntPtr.Zero, 0);
                if (status != 0) {
                    var error = new Win32Exception(RtlNtStatusToDosError(status));
                    throw new IOException("无法锁定文件：" + childPath + " (" + error.Message + ")", error);
                }
                return new StoreLease(childPath, false, child);
            } finally {
                if (held) handle.DangerousRelease();
                Marshal.FreeHGlobal(storage);
            }
        }

        public StoreLease OpenBackup()
        {
            return OpenChild("daily-smooth-backup.json", 0x02000000, 1, 1, new byte[0]); // MAXIMUM_ALLOWED, FILE_OPEN
        }

        public void AcquireInstallerLock(string sddl, bool allowExisting)
        {
            if (InstallerLock != null) throw new InvalidOperationException("已持有安装锁。");
            var descriptor = new RawSecurityDescriptor(sddl);
            byte[] bytes = new byte[descriptor.BinaryLength];
            descriptor.GetBinaryForm(bytes, 0);
            var locked = OpenChild("installer.lock", 0x20083, 0, allowExisting ? 3 : 2, bytes); // FILE_OPEN_IF / FILE_CREATE
            try {
                // A surviving WRITE_ATTRIBUTES handle could have changed the empty
                // directory since the first check. The exclusive child now pins it nonempty.
                VerifyType(true);
                InstallerLock = locked;
            } catch { locked.Dispose(); throw; }
        }

        public byte[] Descriptor {
            get {
                IntPtr descriptor;
                int error = GetSecurityInfo(handle, 1, 5, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, out descriptor);
                if (error != 0) throw new Win32Exception(error);
                try {
                    byte[] bytes = new byte[GetSecurityDescriptorLength(descriptor)];
                    Marshal.Copy(descriptor, bytes, 0, bytes.Length);
                    return bytes;
                } finally { LocalFree(descriptor); }
            }
        }

        public void Protect(string sddl)
        {
            var security = new RawSecurityDescriptor(sddl);
            byte[] bytes = new byte[security.BinaryLength];
            security.GetBinaryForm(bytes, 0);
            bool sameOwner = security.Owner.Equals(new RawSecurityDescriptor(Descriptor, 0).Owner);
            // Set only this pinned object's descriptor. Recursive ACE propagation
            // could touch an unvalidated entry added during the initial inventory.
            int status = NtSetSecurityObject(handle, sameOwner ? 4u : 5u, bytes);
            if (status < 0) {
                var cause = new Win32Exception(RtlNtStatusToDosError(status));
                throw new IOException("无法保护路径：" + path + " (" + cause.Message + ")", cause);
            }
        }

        public void Dispose()
        {
            if (InstallerLock != null) InstallerLock.Dispose();
            handle.Dispose();
        }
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

        // Mirrors tray::Config and SessionOptions, including the pre-1.1 WPF
        // event that preserved case and replaced dots with underscores.
        public static string[] ExitEvents(bool tray, string line, Version version)
        {
            bool renderer;
            return ExitEvents(tray, line, version, out renderer);
        }

        public static string[] ExitEvents(bool tray, string line, Version version, out bool renderer)
        {
            renderer = false;
            const string defaultPipe = "Mechrevo.Control.v1";
            const string frontend = @"Local\MechrevoControl.Frontend.Exit.";
            string pipe = defaultPipe;
            bool demo = false, diagnostic = false;
            if (string.IsNullOrWhiteSpace(line)) return null;
            int count;
            IntPtr argv = CommandLineToArgvW(line, out count);
            if (argv == IntPtr.Zero) throw new Win32Exception();
            try {
                for (int i = 1; i < count; i++) {
                    string arg = Marshal.PtrToStringUni(Marshal.ReadIntPtr(argv, i * IntPtr.Size));
                    // The one-frame renderer never claims the main window's instance or exit event.
                    if (!tray && i == 1 && arg == "--render-osd") {
                        renderer = true;
                        return new string[0];
                    }
                    if (string.Equals(arg, "--demo", StringComparison.OrdinalIgnoreCase)) demo = true;
                    if (string.Equals(arg, "--allow-elevated", StringComparison.OrdinalIgnoreCase)) diagnostic = true;
                    if (arg.StartsWith("--pipe=", StringComparison.OrdinalIgnoreCase)) pipe = arg.Substring(7);
                }
            } finally { LocalFree(argv); }
            if (!System.Text.RegularExpressions.Regex.IsMatch(pipe, @"\A(?!\.)[a-zA-Z0-9_.-]{1,200}(?<!\.)\z"))
                return new string[0];
            string key = pipe.ToLowerInvariant();
            if (tray) return demo ? new string[0] : new[] { @"Local\MechrevoControl.Tray.Exit." + key };
            if (diagnostic && version == null) return null;
            if (diagnostic && version < new Version(1, 1, 0)) diagnostic = false;
            if (diagnostic) return new[] { frontend + (demo ? "DemoDiagnostic_" : "Diagnostic_") + key };
            if (demo) return new[] { frontend + "Demo" };
            const string production = frontend + "Live_Mechrevo_Control_v1";
            string legacy = frontend + "Live_" + pipe.Replace('.', '_');
            bool standard = string.Equals(pipe, defaultPipe, StringComparison.OrdinalIgnoreCase);
            string current = standard ? production : frontend + "LivePipe_" + key;
            // A custom name such as Mechrevo_Control_v1 must not alias production.
            if (legacy == current || (!standard && string.Equals(legacy, production, StringComparison.OrdinalIgnoreCase)))
                return new[] { current };
            return new[] { current, legacy };
        }

        public static string[] ExitEvents(bool tray, string line)
        {
            return ExitEvents(tray, line, null);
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
            while (true)
            {
                using (var pipe = new NamedPipeClientStream(".", name,
                    PipeAccessRights.ReadWrite | PipeAccessRights.Synchronize, PipeOptions.Asynchronous,
                    TokenImpersonationLevel.Identification, HandleInheritability.None))
                {
                    if (disable) pipe.Connect(RemainingBudget(clock, timeout));
                    else Connect(pipe.Connect, clock, timeout);
                    string result = Exchange(pipe, disable, clock, timeout);
                    if (disable || result != null) return result;
                }
                Thread.Sleep(Math.Min(200, RemainingBudget(clock, timeout)));
            }
        }

        internal static string Exchange(Stream pipe, bool disable, Stopwatch clock, int timeout)
        {
            var id = Guid.NewGuid().ToString("N");
            var json = new JavaScriptSerializer();
            var args = new Dictionary<string, object> {
                { "v", 1 }, { "requestId", id }, { "method", disable ? "setDailySmooth" : "getSnapshot" }
            };
            if (disable) args["enabled"] = false;
            var utf8 = new UTF8Encoding(false, true);
            byte[] request = utf8.GetBytes(json.Serialize(args) + "\n");
            RemainingBudget(clock, timeout);
            Wait(pipe.WriteAsync(request, 0, request.Length), clock, timeout);
            var bytes = new List<byte>();
            var buffer = new byte[2048];
            while (bytes.Count < 65536)
            {
                RemainingBudget(clock, timeout);
                var read = pipe.ReadAsync(buffer, 0, buffer.Length);
                Wait(read, clock, timeout);
                int count = read.GetAwaiter().GetResult();
                if (count == 0) throw new EndOfStreamException();
                for (int i = 0; i < count; i++)
                {
                    if (buffer[i] != 10) { bytes.Add(buffer[i]); continue; }
                    var reply = json.Deserialize<Dictionary<string, object>>(utf8.GetString(bytes.ToArray()));
                    object version, replyId, error, result;
                    if (reply == null || !reply.TryGetValue("v", out version) || !object.Equals(version, 1)
                        || !reply.TryGetValue("requestId", out replyId) || !object.Equals(replyId, id))
                        throw new IOException("Invalid IPC response");
                    if (reply.TryGetValue("error", out error)) {
                        var fields = error as Dictionary<string, object>;
                        object code, message;
                        if (fields == null || !fields.TryGetValue("code", out code) || !(code is string)
                            || !fields.TryGetValue("message", out message) || !(message is string))
                            throw new IOException("Invalid IPC error response");
                        // Only a read-only Busy reply requests a new connection. A JSON null result serializes to "null".
                        if (!disable && (string)code == "Busy") return null;
                        throw new IOException("IPC " + code + ": " + message);
                    }
                    if (!reply.TryGetValue("result", out result)) throw new IOException("Invalid IPC response");
                    return json.Serialize(result);
                }
            }
            throw new IOException("IPC response too large");
        }

        private static int RemainingBudget(Stopwatch clock, int timeout)
        {
            long remaining = timeout - clock.ElapsedMilliseconds;
            if (remaining <= 0) throw new TimeoutException("IPC timeout");
            return (int)remaining;
        }

        internal static void Connect(Action<int> connect, Stopwatch clock, int timeout)
        {
            while (true) {
                int remaining = (int)Math.Max(0L, timeout - clock.ElapsedMilliseconds);
                if (remaining == 0) throw new TimeoutException("IPC connect timeout");
                try {
                    connect(remaining);
                    return;
                } catch (IOException ex) {
                    int code = ex.HResult & 0xffff;
                    // Missing endpoint, closing instance, or all instances busy.
                    if (code != 2 && code != 3 && code != 231 && code != 232 && code != 233) throw;
                    Thread.Sleep((int)Math.Min(150L, Math.Max(0L, timeout - clock.ElapsedMilliseconds)));
                }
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
