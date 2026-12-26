// One-file delivery of the same verified unified ZIP. Setup.ps1 still owns
// installation, UAC, per-user startup, migration and rollback.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.IO.Compression;
using System.Reflection;
using System.Security.AccessControl;
using System.Security.Cryptography;
using System.Security.Principal;

[assembly: AssemblyTitle("机械革命控制台安装程序")]
[assembly: AssemblyProduct("Mechrevo-Control")]
[assembly: AssemblyVersion("2.1.0.0")]
[assembly: AssemblyFileVersion("2.1.0")]

internal static class SetupBundle
{
    private const string ZipHash = "__ZIP_SHA256__";
    private static readonly Dictionary<string, string> Switches = new Dictionary<string, string>
    {
        { "--unattended", "-Unattended" },
        { "--no-shortcuts", "-NoShortcuts" },
        { "--no-desktop-shortcut", "-NoDesktopShortcut" },
        { "--no-startup", "-NoStartup" },
        { "--no-launch", "-NoLaunch" }
    };

    private static string Digest(Stream stream)
    {
        using (SHA256 sha = SHA256.Create())
            return BitConverter.ToString(sha.ComputeHash(stream)).Replace("-", "");
    }

    private static DirectoryInfo CreateStage()
    {
        // Use a per-user location, never an inherited TEMP for an elevated run.
        // Over-the-shoulder UAC also needs the local Administrators group.
        using (WindowsIdentity user = WindowsIdentity.GetCurrent())
        {
            SecurityIdentifier admins = new SecurityIdentifier(WellKnownSidType.BuiltinAdministratorsSid, null);
            bool elevated = new WindowsPrincipal(user).IsInRole(admins);
            string parent = Environment.GetFolderPath(elevated ?
                Environment.SpecialFolder.CommonApplicationData : Environment.SpecialFolder.LocalApplicationData);
            if (String.IsNullOrEmpty(parent)) throw new IOException("无法定位安装程序的临时目录。");
            DirectoryInfo dir = new DirectoryInfo(Path.Combine(parent, "MechrevoSetup-" + Guid.NewGuid().ToString("N")));
            for (DirectoryInfo ancestor = dir.Parent; ancestor != null; ancestor = ancestor.Parent)
                if ((ancestor.Attributes & FileAttributes.ReparsePoint) != 0)
                    throw new IOException("请使用本地非链接目录。");

            DirectorySecurity acl = new DirectorySecurity();
            acl.SetAccessRuleProtection(true, false);
            acl.SetOwner(elevated ? admins : user.User);
            foreach (SecurityIdentifier sid in new[] { admins, new SecurityIdentifier(WellKnownSidType.LocalSystemSid, null), elevated ? null : user.User })
                if (sid != null) acl.AddAccessRule(new FileSystemAccessRule(sid, FileSystemRights.FullControl,
                    InheritanceFlags.ContainerInherit | InheritanceFlags.ObjectInherit, PropagationFlags.None, AccessControlType.Allow));
            if (dir.Exists) throw new IOException("临时目录已经存在。");
            dir.Create(acl);
            return dir;
        }
    }

    private static string Extract(Stream payload, string root)
    {
        // Only the exact two-level unified layout is accepted. No archive
        // paths are ever used to create additional directories or links.
        HashSet<string> expected = new HashSet<string>(StringComparer.Ordinal) {
            "Setup.cmd", "Setup.ps1", "PayloadManifest.psd1", "InstallerCore.ps1", "InstallerNative.dll",
            "Uninstall.cmd", "Uninstall.ps1", "MechrevoControl.exe", "MechrevoTray.exe", "Start-Demo.cmd",
            "README-运行说明.txt", "backend-tools/MechrevoCheck.exe", "backend-tools/Probe.cmd",
            "backend-tools/ServiceSwitchTest.cmd", "backend-tools/OemPowerTest.cmd",
            "backend-tools/OemPowerTest.ps1", "backend-tools/SwitchTest.cmd", "backend-tools/SwitchTest.ps1"
        };
        Directory.CreateDirectory(Path.Combine(root, "backend-tools"));
        string scriptHash = null;
        using (ZipArchive zip = new ZipArchive(payload, ZipArchiveMode.Read, true))
        {
            foreach (ZipArchiveEntry entry in zip.Entries)
            {
                string name = entry.FullName.Replace('\\', '/');
                if (!expected.Remove(name) || entry.Length == 0)
                    throw new InvalidDataException("安装包内的文件不符合预期。");
                string path = Path.Combine(root, name);
                using (Stream source = entry.Open())
                using (FileStream file = new FileStream(path, FileMode.CreateNew, FileAccess.ReadWrite, FileShare.None))
                {
                    source.CopyTo(file);
                    if (file.Length != entry.Length) throw new InvalidDataException("安装文件不完整。");
                    if (name == "Setup.ps1")
                    {
                        file.Position = 0;
                        scriptHash = Digest(file);
                    }
                }
            }
        }
        if (expected.Count != 0) throw new InvalidDataException("安装包缺少必要文件。");
        return scriptHash;
    }

    private static int Run(Stream payload, bool verify, List<string> options)
    {
        if (payload == null || Digest(payload) != ZipHash)
            throw new InvalidDataException("安装包校验失败，请重新下载。");
        payload.Position = 0;
        DirectoryInfo stage = CreateStage();
        try
        {
            string pin = Extract(payload, stage.FullName);
            string script = Path.Combine(stage.FullName, "Setup.ps1");
            // Keep the bootstrap read-locked through PowerShell's entire run.
            // It independently pins its DLL, core, manifest and staged payload.
            using (Stream locked = File.OpenRead(script))
            {
                if (Digest(locked) != pin) throw new InvalidDataException("安装脚本校验失败。");
                if (verify)
                {
                    Console.WriteLine(ZipHash);
                    return 0;
                }
                string shell = Path.Combine(Environment.SystemDirectory, @"WindowsPowerShell\v1.0\powershell.exe");
                ProcessStartInfo start = new ProcessStartInfo(shell);
                start.UseShellExecute = false;
                start.WorkingDirectory = Environment.SystemDirectory;
                start.Arguments = "-NoProfile -ExecutionPolicy Bypass -File \"" + script + "\" " + String.Join(" ", options);
                using (Process child = Process.Start(start))
                {
                    child.WaitForExit();
                    return child.ExitCode;
                }
            }
        }
        finally
        {
            stage.Delete(true);
        }
    }

    private static int Main(string[] args)
    {
        bool verify = args.Length == 1 && args[0] == "--verify";
        List<string> options = new List<string>();
        if (!verify)
        {
            foreach (string arg in args)
            {
                string option;
                if (!Switches.TryGetValue(arg, out option) || options.Contains(option))
                {
                    Console.Error.WriteLine("可用参数：--verify 或 --unattended --no-shortcuts --no-desktop-shortcut --no-startup --no-launch");
                    return 2;
                }
                options.Add(option);
            }
        }
        try
        {
            using (Stream payload = Assembly.GetExecutingAssembly().GetManifestResourceStream("MechrevoControl.zip"))
                return Run(payload, verify, options);
        }
        catch (Exception e)
        {
            Console.Error.WriteLine(e.Message);
            return 1;
        }
    }
}
