using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.IO;
using System.IO.Pipes;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using System.Web.Script.Serialization;
using System.Reflection;
using System.Windows;
using System.Windows.Threading;
using Forms = System.Windows.Forms;
using MechrevoControl.Frontend;

#if ISOLATED_TESTS
// Bind SessionHardware's Registry.CurrentUser to an empty profile in this
// assembly only, including background reads from hosted WPF windows.
namespace MechrevoControl.Frontend
{
    internal static class Registry
    {
        internal static class CurrentUser
        {
            internal static int Reads, Writes;

            internal static Microsoft.Win32.RegistryKey OpenSubKey(string name, bool writable)
            {
                if (writable) return CreateSubKey(name);
                Interlocked.Increment(ref Reads);
                return null;
            }

            internal static Microsoft.Win32.RegistryKey CreateSubKey(string name)
            {
                Interlocked.Increment(ref Writes);
                throw new InvalidOperationException("Registry writes are disabled in isolated tests");
            }
        }
    }
}
#endif

internal static class ClientTests
{
    private static int _passed;
    private static int _failed;

    private static void AssertTrue(bool cond, string name)
    {
        if (cond)
        {
            _passed++;
            Console.WriteLine("[PASS] " + name);
        }
        else
        {
            _failed++;
            Console.WriteLine("[FAIL] " + name);
        }
    }

    private static void AssertEqual(object expected, object actual, string name)
    {
        bool eq = (expected == null && actual == null) || (expected != null && expected.Equals(actual));
        if (eq)
        {
            _passed++;
            Console.WriteLine("[PASS] " + name);
        }
        else
        {
            _failed++;
            Console.WriteLine(string.Format("[FAIL] {0}: expected='{1}', actual='{2}'", name, expected, actual));
        }
    }

    private static int Main(string[] args)
    {
        if (args.Length == 2 && args[0] == "--hold-control")
        {
            Guid key;
            if (!Guid.TryParseExact(args[1], "N", out key)) return 2;
            using (var gate = new Mutex(false, @"Local\MechrevoControl.ControlWrite.mechrevo.control.test." + args[1]))
            using (var ready = EventWaitHandle.OpenExisting(@"Local\Ready." + key))
            using (var done = EventWaitHandle.OpenExisting(@"Local\Done." + key))
            {
                if (!gate.WaitOne(0)) return 3;
                try { ready.Set(); return done.WaitOne(8000) ? 0 : 4; }
                finally { gate.ReleaseMutex(); }
            }
        }
        bool liveVerify = args != null && args.Length > 0 && string.Equals(args[0], "--live", StringComparison.OrdinalIgnoreCase);
        if (liveVerify)
        {
            return RunLiveVerify();
        }
        RunTokenTests();
        RunHandoffTests();
        RunControlGateTests();
        RunSettingsRecoveryTests();
        RunHybridTests();
        AssertTrue(!SessionEntry.AllowStart(null, () => 2), "Full token blocked before UI");
        AssertTrue(SessionEntry.AllowStart(null, () => 3), "Limited token accepted");
        AssertTrue(SessionEntry.AllowStart(new[] { "--allow-elevated" }, () => 2), "Explicit diagnostic override");
        AssertTrue(!SessionEntry.AllowStart(new[] { "--demo" }, () => 2), "Demo observes elevation guard");
        string suffix = Guid.NewGuid().ToString("N");
        using (var closed = new ManualResetEvent(false))
        using (var listener = new SessionExit(suffix, () => closed.Set()))
        using (var signal = EventWaitHandle.OpenExisting(@"Local\MechrevoControl.Frontend.Exit." + suffix))
        {
            signal.Set();
            AssertTrue(closed.WaitOne(3000), "Session exit invokes graceful shutdown callback");
        }
        RunProtocolAndFormattingTests();
        RunSprintBTests();
        RunSprint2BTests();
        RunRevisionTrackerTests();
        RunTrayModeOrderingTests();
        RunDemoClientTests();
        RunRefreshRateAndPreferencesTests();
        RunWirelessTests();
        RunWirelessConcurrencyTests();
        RunWirelessFormattingTests();
        RunDisplayGateTest();
        RunSessionWorkTests();
        RunTrayPresentationTests();
        RunConfirmedWriteRefreshTests();
        RunMockPipeIntegrationTests();
        RunStatusStandbyTests();
        RunHostedLifecycleTest();
#if ISOLATED_TESTS
        AssertTrue(SessionHardware.ReadStartupEnabled() == false && Registry.CurrentUser.Reads > 0 &&
            Registry.CurrentUser.Writes == 0, "Session startup probes use only the isolated registry");
#endif

        Console.WriteLine(string.Format("Summary: {0} passed, {1} failed", _passed, _failed));
        return _failed == 0 ? 0 : 1;
    }

    private static void RunTokenTests()
    {
        foreach (int kind in new[] { 1, 2, 3, 0, 4 })
        foreach (int elevated in new[] { 0, 1 })
        {
            int count = 0, result = 0;
            try
            {
                result = SessionEntry.CheckElevation(delegate(int info, out int value, out int bytes)
                {
                    count++;
                    value = info == 18 ? kind : elevated;
                    bytes = 4;
                    return info == 18 || info == 20;
                });
            }
            catch (System.ComponentModel.Win32Exception) { }
            AssertTrue(result == (kind == 1 ? elevated + 1 : kind == 2 || kind == 3 ? kind : 0) &&
                count == (kind == 1 ? 2 : 1), "Token type and default-token elevation " + kind + "/" + elevated);
        }
        foreach (int failAt in new[] { 18, 20 })
        foreach (bool shortRead in new[] { true, false })
        {
            bool refused = false;
            try
            {
                SessionEntry.CheckElevation(delegate(int info, out int value, out int bytes)
                {
                    value = 1;
                    bytes = info == failAt && shortRead ? 3 : 4;
                    return info != failAt || shortRead;
                });
            }
            catch (System.ComponentModel.Win32Exception) { refused = true; }
            AssertTrue(refused, "Reject query error or short token " + failAt + "/" + shortRead);
        }
        var diagnostic = SessionOptions.Parse(new[] { "--allow-elevated", "--window-only" });
        AssertTrue(diagnostic.ReadOnly && !diagnostic.HostedByTray(() => true) &&
            diagnostic.InstanceSuffix != SessionOptions.Parse(null).InstanceSuffix, "Diagnostic never joins normal host or instance");
        var token = CancellationToken.None;
        using (var c = new NamedPipeDeviceClient("Mechrevo.Control.Test." + Guid.NewGuid().ToString("N"), true))
        {
            AssertTrue(c.SetDailySmoothAsync(true, token).Result.ErrorCode == "AccessDenied" &&
                c.SetPerformancePolicyAsync("smart", true, token).Result.ErrorCode == "AccessDenied" &&
                c.SetPerformanceModeAsync("balanced", token).Result.ErrorCode == "AccessDenied",
                "Diagnostic client denies every service write before connecting");
        }
    }

    private static void RunHandoffTests()
    {
        const string prefix = @"Local\MechrevoControl.Frontend.";
        string key = "Test_" + Guid.NewGuid().ToString("N");
        var options = SessionOptions.Parse(new[] { "--pipe=Mock.Dove4." + key });
        AssertTrue(options.LegacySuffix == "Live_Mock_Dove4_" + key &&
            SessionOptions.Parse(new[] { "--pipe=Mechrevo_Control_v1" }).LegacySuffix == null,
            "Legacy alias preserves case and never targets a different production pipe");
        using (var custom = new Mutex(false, prefix + options.LegacySuffix))
        using (var exit = new EventWaitHandle(false, EventResetMode.AutoReset, prefix + "Exit." + options.LegacySuffix))
        {
            var claim = Task.Run(() => FrontendInstance.Claim(options.InstanceSuffix, true, legacySuffix: options.LegacySuffix));
            AssertTrue(exit.WaitOne(1500) && !claim.IsCompleted, "Old custom pipe receives its original 1.0 exit signal");
            custom.Dispose();
            using (var current = claim.Result) AssertTrue(current != null, "Custom pipe transfers to normalized 1.1 key");
        }
        using (var old = new Mutex(false, prefix + key))
        using (var quit = new EventWaitHandle(false, EventResetMode.AutoReset, prefix + "Exit." + key))
        {
            Task<FrontendInstance> next = Task.Run(() => FrontendInstance.Claim(key, true));
            AssertTrue(quit.WaitOne(1500) && !next.IsCompleted, "Hosted upgrade requests legacy exit and waits");
            old.Dispose();
            using (var instance = next.Result)
            using (var marker = EventWaitHandle.OpenExisting(prefix + "V11." + key))
            {
                AssertTrue(instance != null && marker.WaitOne(0), "New owner publishes V11 capability");
                var contender = Task.Run(() => FrontendInstance.Claim(key, true));
                AssertTrue(instance.Activate.WaitOne(1500) && !contender.IsCompleted, "An activation edge alone is not success");
                instance.BeginClose();
                instance.Confirm();
                Thread.Sleep(60);
                AssertTrue(!contender.IsCompleted && !quit.WaitOne(0), "Closing owner cannot acknowledge or receive a legacy exit");
                instance.Dispose();
                using (var replacement = contender.Result)
                    AssertTrue(replacement != null, "Lost activation reclaims single instance after cleanup");
            }
        }
        using (var legacy = new Mutex(false, prefix + key))
        using (var quit = new EventWaitHandle(false, EventResetMode.AutoReset, prefix + "Exit." + key))
        {
            bool timedOut = false;
            try { using (FrontendInstance.Claim(key, true, 110)) { } }
            catch (TimeoutException ex) { timedOut = ex.Message.Contains("旧版"); }
            AssertTrue(timedOut && quit.WaitOne(0), "Legacy handoff timeout is explicit and bounded");
        }
    }

    private static void RunControlGateTests()
    {
        Guid key = Guid.NewGuid();
        string pipe = "Mechrevo.Control.Test." + key.ToString("N");
        var token = CancellationToken.None;
        using (var ready = new EventWaitHandle(false, EventResetMode.AutoReset, @"Local\Ready." + key))
        using (var done = new EventWaitHandle(false, EventResetMode.AutoReset, @"Local\Done." + key))
        using (var child = System.Diagnostics.Process.Start(new System.Diagnostics.ProcessStartInfo(
            Assembly.GetExecutingAssembly().Location, "--hold-control " + key.ToString("N"))
            { UseShellExecute = false, CreateNoWindow = true }))
        using (var c = new NamedPipeDeviceClient(pipe))
        {
            try
            {
                AssertTrue(ready.WaitOne(4000), "Separate process owns the normalized control mutex");
                var mode = c.SetPerformanceModeAsync("balanced", token).Result;
                var daily = c.SetDailySmoothAsync(true, token).Result;
                var policy = c.SetPerformancePolicyAsync("manual", true, token).Result;
                AssertTrue(mode.ErrorMessage == SessionEntry.BusyMessage && daily.ErrorMessage == mode.ErrorMessage &&
                    policy.ErrorMessage == mode.ErrorMessage && !mode.OutcomeUnknown, "All three writes fail busy without connecting");
            }
            finally { done.Set(); }
            AssertTrue(child.WaitForExit(3000) && child.ExitCode == 0, "Contention never queues a write");
        }
        using (var readback = new ManualResetEventSlim(false))
        using (var complete = new ManualResetEventSlim(false))
        {
            Task<int> write = SessionEntry.ControlWrite(pipe, async delegate
            {
                await Task.Delay(10).ConfigureAwait(false);
                readback.Set();
                return complete.Wait(3000) ? 1 : -1;
            }, 0, token);
            AssertTrue(readback.Wait(1500) && SessionEntry.ControlWrite(pipe.ToUpperInvariant(),
                () => Task.FromResult(2), 0, token).Result == 0, "Async readback still excludes the other writer");
            complete.Set();
            AssertTrue(write.Result == 1 && SessionEntry.ControlWrite(pipe, () => Task.FromResult(2), 0, token).Result == 2,
                "Write mutex released by its owner after readback");
        }
    }

    private static void RunSettingsRecoveryTests()
    {
        string dir = Path.Combine(Path.GetTempPath(), Guid.NewGuid().ToString("N"));
        string path = Path.Combine(dir, "settings.json"), backup = path + ".bak", temp = path + ".tmp";
        try
        {
            var first = new UserPreferences { CloseToTray = false, ShowCpuFrequency = false };
            AssertTrue(first.Save(path, PreferenceField.CloseToTray | PreferenceField.ShowCpuFrequency) &&
                File.Exists(path + ".lock"), "Persistent writer lock survives closing the handle");
            var second = UserPreferences.Load(path);
            first.OsdEnabled = false;
            first.AutoRefreshByPower = true;
            AssertTrue(first.Save(path, PreferenceField.OsdEnabled | PreferenceField.AutoRefreshByPower), "First writer commits only changed fields");
            second.OsdDurationMs = 1200;
            AssertTrue(second.Save(path, PreferenceField.OsdDurationMs) && second.AutoRefreshByPower && !second.OsdEnabled &&
                !second.ShowCpuFrequency && !second.CloseToTray && !File.Exists(backup), "Stale writer merges every field and synchronizes memory");
            first.ShowCpuFrequency = true;
            AssertTrue(first.Save(path, PreferenceField.ShowCpuFrequency) && first.OsdDurationMs == 1200 &&
                UserPreferences.Load(path).AutoRefreshByPower, "Concurrent field changes survive another save");
            using (new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.Read))
            {
                first.CloseToTray = true;
                AssertTrue(!first.Save(path, PreferenceField.CloseToTray) && !UserPreferences.Load(path).CloseToTray,
                    "File.Replace sharing failure retains original validated settings");
            }
            AssertTrue(Directory.GetFiles(dir, "*.tmp").Length == 0, "Remove failed temporary file only with a valid destination");
            File.Move(path, backup);
            File.WriteAllText(temp, "{}");
            AssertTrue(UserPreferences.Recover(path, backup, temp) && !File.Exists(temp) && UserPreferences.Load(path).AutoRefreshByPower,
                "Interrupted replace restores backup before removing temporary data");
            File.Move(path, temp);
            AssertTrue(UserPreferences.Recover(path, backup, temp) && UserPreferences.Load(path).AutoRefreshByPower,
                "Recover complete temporary file if backup is missing");
            File.WriteAllText(backup, "{}");
            File.WriteAllText(temp, "{}");
            File.WriteAllText(path, "broken");
            AssertTrue(!UserPreferences.Recover(path, backup, temp) && File.Exists(backup) && File.Exists(temp),
                "Invalid target retains both recovery copies");
            AssertTrue(!UserPreferences.Regular(FileAttributes.ReparsePoint, false) &&
                !UserPreferences.Regular(FileAttributes.Directory | FileAttributes.ReparsePoint, true) &&
                !UserPreferences.Regular(FileAttributes.Directory, false), "Reject redirected directory, lock and settings");
            File.Delete(path + ".lock");
            Directory.CreateDirectory(path + ".lock");
            AssertTrue(!first.Save(path, PreferenceField.CloseToTray), "Non-file lock is rejected");
            Directory.Delete(path + ".lock");
        }
        finally { if (Directory.Exists(dir)) Directory.Delete(dir, true); }
    }

    private static void RunHybridTests()
    {
        var defaults = SessionOptions.Parse(null);
        AssertEqual("1.1.0", AppInfo.Version, "Frontend version");
        AssertEqual("Live_Mechrevo_Control_v1", defaults.InstanceSuffix, "Default legacy exit suffix");
        AssertTrue(!defaults.HostedByTray(() => false), "No native process preserves standalone behavior");
        AssertTrue(defaults.HostedByTray(() => true), "Active native tray detected without window-only");
        var explicitHost = SessionOptions.Parse(new[] { "--window-only", "--pipe=Test.X_y-1", "--minimized" });
        AssertTrue(explicitHost.WindowOnly && explicitHost.Minimized && explicitHost.HostedByTray(() => false),
            "Explicit window-only works without a resident process");
        AssertTrue(!SessionOptions.Parse(new[] { "--demo", "--window-only" }).HostedByTray(
            delegate { throw new Exception("Demo must not probe live objects"); }), "Demo always standalone");
        AssertTrue(SessionOptions.Parse(new[] { "--pipe=test.x_Y-1" }).InstanceSuffix == explicitHost.InstanceSuffix &&
            SessionOptions.Parse(new[] { "--pipe=test_x_Y-1" }).InstanceSuffix != explicitHost.InstanceSuffix,
            "Window activation key folds case but preserves dots");
        foreach (string invalid in new[] { "", ".bad", "bad.", "a/b", @"\\.\pipe\x", "x y", new String('x', 201) })
            AssertTrue(SessionOptions.Parse(new[] { "--pipe=" + invalid }) == null, "Reject invalid local pipe " + invalid.Length);
        var tray = new TraySession(defaults.Pipe);
        var names = new HashSet<string>();
        foreach (string kind in new[] { "Mutex", "Exit", "Open", "ReloadSettings", "WinKeyOn", "WinKeyOff", "WinKeyAck", "WinKeyActive", "HostReady" })
        {
            AssertEqual(@"Local\MechrevoControl.Tray." + kind + ".mechrevo.control.v1", tray.Name(kind), "Rust ABI " + kind);
            names.Add(tray.Name(kind));
        }
        AssertEqual(9, names.Count, "Object namespaces are disjoint");
        var mock = new TraySession("Test.X_" + Guid.NewGuid().ToString("N"));
        AssertTrue(!mock.Running() && !mock.Signal("WinKeyOn") && mock.WinKeyActive() == null,
            "No peer means unknown rather than unlocked, no event created");
        using (var m = new Mutex(false, mock.Name("Mutex")))
        using (var ready = new EventWaitHandle(false, EventResetMode.ManualReset, mock.Name("HostReady")))
        using (var ack = new EventWaitHandle(false, EventResetMode.AutoReset, mock.Name("WinKeyAck")))
        using (var off = new EventWaitHandle(false, EventResetMode.AutoReset, mock.Name("WinKeyOff")))
        using (var toggle = new EventWaitHandle(false, EventResetMode.AutoReset, mock.Name("WinKeyOn")))
        using (var active = new EventWaitHandle(false, EventResetMode.ManualReset, mock.Name("WinKeyActive")))
        {
            AssertTrue(!mock.Running() && !mock.Signal("WinKeyOn") && mock.WinKeyActive() == null,
                "Observer mutex and stale hook state do not confer hosting");
            ready.Set();
            AssertTrue(mock.Running() && Task.Run(delegate {
                if (!m.WaitOne(500)) return false;
                m.ReleaseMutex(); return true;
            }).Result, "Tray presence check leaves the mutex unowned");
            AssertTrue(mock.Signal("WinKeyOn") && toggle.WaitOne(0) && !toggle.WaitOne(0),
                "Single request is an auto-reset edge");
            AssertEqual(false, mock.WinKeyActive(), "Inactive hook is a valid false");
            active.Set();
            AssertTrue(mock.WinKeyActive() == true && active.WaitOne(0), "Status read does not reset active state");
            active.Reset();
            AssertEqual(false, mock.WinKeyActive(), "Status follows hook release");
            foreach (bool target in new[] { true, true, false, false })
            {
                var request = mock.RequestWinKeyAsync(target, CancellationToken.None);
                AssertTrue((target ? toggle : off).WaitOne(0) && !(target ? off : toggle).WaitOne(0),
                    "Only explicit requested target is signaled " + target);
                if (target) active.Set(); else active.Reset();
                ack.Set();
                AssertTrue(request.Result && mock.WinKeyActive() == target, "Repeated Win key target is idempotent " + target);
            }
            active.Set();
            AssertTrue(!mock.RequestWinKeyAsync(false, CancellationToken.None, 70).Result,
                "Unconsumed unlock times out");
            var latest = mock.RequestWinKeyAsync(true, CancellationToken.None);
            AssertTrue(!off.WaitOne(0) && toggle.WaitOne(0), "New lock request withdraws stale unlock");
            active.Reset();
            ack.Set();
            Thread.Sleep(80);
            AssertTrue(!latest.IsCompleted, "Delayed opposite acknowledgment cannot confirm the current request");
            active.Set();
            ack.Set();
            AssertTrue(latest.Result, "Latest target acknowledged after stale opposite result");
            active.Reset();
            ack.Set();
            AssertTrue(!mock.RequestWinKeyAsync(true, CancellationToken.None, 70).Result &&
                toggle.WaitOne(0) && !toggle.WaitOne(0), "Stale acknowledgment cannot cause success or replay");
        }
        AssertTrue(!mock.Running(), "Probe does not keep a dead mutex alive");
        const string exe = @"C:\Program Files\示例\MechrevoControl.exe";
        const string native = @"C:\Program Files\示例\MechrevoTray.exe";
        AssertEqual("\"" + native + "\"", SessionHardware.StartupCommand(exe, p => p == native),
            "Autostart selects sibling tray without opening a window");
        AssertEqual("\"" + exe + "\" --minimized", SessionHardware.StartupCommand(exe, p => false),
            "Standalone autostart falls back to minimized frontend");
        AssertEqual(null, SessionHardware.StartupCommand(exe + "\" arg", p => true), "Autostart rejects embedded quotes");
        string path = Path.Combine(Path.GetTempPath(), Guid.NewGuid().ToString("N") + ".json");
        try
        {
            var prefs = new UserPreferences { ShowCpuFrequency = false };
            AssertTrue(prefs.Save(path, PreferenceField.ShowCpuFrequency), "First settings write atomically creates a file");
            File.WriteAllText(path, "{\"osdEnabled\":false,\"future\":0}");
            prefs.OsdDurationMs = 2500;
            AssertTrue(prefs.Save(path, PreferenceField.OsdDurationMs) && !UserPreferences.Load(path).OsdEnabled &&
                File.ReadAllText(path).Contains("\"future\":0"), "Unrelated save preserves newer OSD and unknown fields");
            File.WriteAllText(path, "malformed");
            AssertTrue(!prefs.Save(path, PreferenceField.OsdEnabled) && File.ReadAllText(path) == "malformed", "Invalid file protected from overwrite");
        }
        finally { File.Delete(path); File.Delete(path + ".lock"); }
    }

    private static void RunSprint2BTests()
    {
        string[] keys = { "batteryDesignMWh", "batteryFullMWh", "batteryHealthPercent", "batteryCycles", "chargeLimitMin", "chargeLimitMax", "chargeMode", "fnLockRaw" };
        var data = new Dictionary<string, object>(); foreach (string key in keys) data[key] = 0; data["touchpadEnabled"] = false; data["keyboardBacklight"] = "off";
        DeviceSnapshot zero = IpcProtocol.ParseSnapshot(data).Clone();
        AssertTrue(zero.BatteryDesignMWh == 0 && zero.BatteryFullMWh == 0 && zero.BatteryHealthPercent == 0 && zero.BatteryCycles == 0 && zero.ChargeLimitMin == 0 && zero.ChargeLimitMax == 0 && zero.ChargeMode == 0 && zero.TouchpadEnabled == false && zero.FnLockRaw == 0 && zero.KeyboardBacklight == "off", "0.5 fields preserve zero and false through clone");
        foreach (string version in new string[] { "0.4.0", "0.3.1" }) { DeviceSnapshot legacy = IpcProtocol.ParseSnapshot(new Dictionary<string, object> { { "serviceVersion", version } }); AssertTrue(legacy.BatteryDesignMWh == null && legacy.BatteryFullMWh == null && legacy.BatteryHealthPercent == null && legacy.BatteryCycles == null && legacy.ChargeLimitMin == null && legacy.ChargeLimitMax == null && legacy.ChargeMode == null && legacy.TouchpadEnabled == null && legacy.FnLockRaw == null && legacy.KeyboardBacklight == null, version + " missing 0.5 fields remain null"); }
        var capData = new Dictionary<string, object>(); foreach (string key in new string[] { "batteryDesignMWh", "batteryFullMWh", "batteryHealthPercent", "batteryCycles", "chargeLimit", "touchpadEnabled", "fnLockRaw", "keyboardBacklight" }) capData[key] = new Dictionary<string, object> { { "readable", true }, { "writable", false } };
        DeviceCapabilities caps = IpcProtocol.ParseCapabilities(capData).Clone(); AssertTrue(caps.BatteryDesignMWh.Readable && caps.BatteryFullMWh.Readable && caps.BatteryHealthPercent.Readable && caps.BatteryCycles.Readable && caps.ChargeLimit.Readable && caps.TouchpadEnabled.Readable && caps.FnLockRaw.Readable && caps.KeyboardBacklight.Readable, "0.5 capabilities parse and clone");
        AssertEqual("0 mWh", Formatting.FormatMWh(0), "Capacity zero"); AssertEqual("不可用", Formatting.FormatMWh(null), "Capacity null"); AssertEqual("0%", Formatting.FormatPercent(0), "Percent zero"); AssertEqual("不可用", Formatting.FormatPercent(null), "Percent null"); AssertEqual("0 次", Formatting.FormatCycles(0), "Cycles zero"); AssertEqual("未知", Formatting.FormatCycles(null), "Cycles null"); AssertEqual("MICP 0 / MXCP 0 / EBCM 0", Formatting.FormatChargeLimit(0, 0, 0), "Charge registers zero"); AssertEqual("已关闭", Formatting.FormatTouchpad(false), "Touchpad false"); AssertEqual("原始值 0", Formatting.FormatFnLockRaw(0), "Fn zero"); AssertEqual("半亮", Formatting.FormatKeyboardBacklight("low"), "Backlight low"); AssertEqual("未知", Formatting.FormatKeyboardBacklight(null), "Backlight unknown");
        using (var hook = new WinKeyLocker()) AssertTrue(!hook.IsHookActive, "Win key lock starts disabled and disposes");
        try { int? volume; bool? muted; SessionHardware.ReadSpeakerState(out volume, out muted); SessionHardware.ReadBrightnessPercent(); SessionHardware.ReadStartupEnabled(); AssertTrue(true, "Speaker brightness and startup read probes"); } catch { AssertTrue(false, "Speaker brightness and startup read probes"); }
        using (var demo = new DemoDeviceClient()) { AssertTrue(demo.GetState().Snapshot.BatteryDesignMWh == 69992, "0.5 demo populated"); demo.SimulateLegacy04(); AssertTrue(demo.GetState().Snapshot.BatteryDesignMWh == null && demo.GetState().Capabilities.ChargeLimit == null, "0.4 demo compatibility"); demo.SimulateLegacy(); AssertTrue(demo.GetState().Snapshot.BatteryDesignMWh == null && demo.GetState().Capabilities.Policy == null, "0.3 demo compatibility"); }
    }

    private static void RunSprintBTests()
    {
        var data = new Dictionary<string, object>();
        foreach (string key in new string[] { "cpuPercent", "batteryRateW", "fan1Raw", "fan2Raw", "ecTempRaw", "acpiTempC", "typeCVbusRaw" }) data[key] = 0;
        data["policy"] = "smart"; data["smartOnBattery"] = false; data["dailySmooth"] = false;
        DeviceSnapshot s = IpcProtocol.ParseSnapshot(data);
        AssertTrue(s.CpuPercent == 0 && s.BatteryRateW == 0 && s.Fan1Raw == 0 && s.Fan2Raw == 0 && s.EcTempRaw == 0 && s.AcpiTempC == 0 && s.TypeCVbusRaw == 0, "New zero readings survive parsing");
        AssertTrue(s.Policy == "smart" && s.SmartOnBattery == false && s.DailySmooth == false, "Policy and false values survive parsing");
        DeviceSnapshot old = IpcProtocol.ParseSnapshot(new Dictionary<string, object>());
        AssertTrue(!old.CpuPercent.HasValue && !old.BatteryRateW.HasValue && !old.Fan1Raw.HasValue && !old.Fan2Raw.HasValue && !old.EcTempRaw.HasValue && !old.AcpiTempC.HasValue && !old.TypeCVbusRaw.HasValue && old.Policy == null && !old.SmartOnBattery.HasValue && !old.DailySmooth.HasValue, "Legacy snapshot missing new fields is null");
        DeviceCapabilities oldCaps = IpcProtocol.ParseCapabilities(new Dictionary<string, object>());
        AssertTrue(oldCaps.Policy == null && oldCaps.DailySmooth == null && oldCaps.CpuPercent == null, "Legacy capabilities are null");
        var caps = new Dictionary<string, object>(); foreach (string key in new string[] { "cpuPercent", "batteryRateW", "fan1Raw", "fan2Raw", "ecTempRaw", "acpiTempC", "typeCVbusRaw", "policy", "dailySmooth" }) caps[key] = new Dictionary<string, object> { { "readable", true }, { "writable", false } };
        DeviceCapabilities parsed = IpcProtocol.ParseCapabilities(caps).Clone(); AssertTrue(parsed.Policy.Readable && parsed.DailySmooth.Readable && parsed.CpuPercent.Readable && parsed.TypeCVbusRaw.Readable, "New capabilities parse and clone");
        AssertEqual("0.0%", Formatting.FormatCpuPercent(0), "CPU zero formatted"); AssertEqual("0.0 W 空闲", Formatting.FormatBatteryRateW(0), "Battery zero formatted"); AssertEqual("+18.5 W 充电", Formatting.FormatBatteryRateW(18.5), "Battery charging formatted"); AssertEqual("-14.2 W 放电", Formatting.FormatBatteryRateW(-14.2), "Battery discharging formatted"); AssertEqual("0 (原始值)", Formatting.FormatFanRaw(0), "Fan zero formatted"); AssertEqual("不可用", Formatting.FormatAcpiTempC(null), "Missing temperature formatted");
        string request = IpcProtocol.SerializeRequestWithParams("x", "setPerformancePolicy", new Dictionary<string, object> { { "policy", "smart" }, { "smartOnBattery", false } }); AssertTrue(request.Contains("\"smartOnBattery\":false") && request.EndsWith("\n"), "Policy request serializes parameters");
        try { SessionHardware.ReadDisplayRefreshInfo(); SessionHardware.ReadMicMuted(); SessionHardware.ReadCameraConnected(); AssertTrue(true, "Session hardware reads do not throw"); } catch { AssertTrue(false, "Session hardware reads do not throw"); }
        using (var demo = new DemoDeviceClient()) { AssertTrue(demo.SetPerformancePolicyAsync("smart", false, CancellationToken.None).Result.Success, "Demo smart policy"); AssertTrue(demo.SetDailySmoothAsync(true, CancellationToken.None).Result.Success, "Demo daily smooth"); demo.SimulateLegacy(); AssertTrue(demo.GetState().Capabilities.Policy == null && !demo.SetDailySmoothAsync(true, CancellationToken.None).Result.Success, "Demo legacy gates new controls"); }
    }

    private static void RunProtocolAndFormattingTests()
    {
        string req = IpcProtocol.SerializeRequest("req-1", "setPerformanceMode", "performance");
        AssertTrue(req.EndsWith("\n") && !req.EndsWith("\r\n"), "Request uses LF termination without CRLF");
        AssertTrue(IpcProtocol.Utf8NoBom.GetByteCount(req) <= 4096, "Request stays within 4096 bytes");

        string zeroSnapJson = "{\"v\":1,\"requestId\":\"r1\",\"result\":{\"serviceVersion\":\"0.3.1\",\"instanceId\":\"id-1\",\"deviceGeneration\":2,\"revision\":5,\"timestamp\":\"2026-11-29T10:00:00Z\",\"model\":\"WUJIE Series\",\"mode\":\"balanced\",\"modeError\":null,\"ac\":false,\"batteryPercent\":0,\"charging\":false,\"packageW\":0,\"cpuMHz\":0}}";
        ParsedIpcResponse zeroResp = IpcProtocol.ParseResponse(zeroSnapJson, "r1");
        DeviceSnapshot zeroSnap = IpcProtocol.ParseSnapshot(zeroResp.Result);
        AssertEqual(false, zeroSnap.Ac, "Zero snapshot ac=false preserved");
        AssertEqual(0.0, zeroSnap.BatteryPercent, "Zero snapshot batteryPercent=0 preserved");
        AssertEqual(false, zeroSnap.Charging, "Zero snapshot charging=false preserved");
        AssertEqual(0.0, zeroSnap.PackageW, "Zero snapshot packageW=0 preserved");
        AssertEqual(0.0, zeroSnap.CpuMHz, "Zero snapshot cpuMHz=0 preserved");

        AssertEqual("0%", Formatting.FormatBatteryPercent(zeroSnap.BatteryPercent), "Format zero batteryPercent as 0%");
        AssertEqual("0.0 W", Formatting.FormatPackageW(zeroSnap.PackageW), "Format zero packageW as 0.0 W");
        AssertEqual("0 MHz", Formatting.FormatCpuMHz(zeroSnap.CpuMHz), "Format zero cpuMHz as 0 MHz");
        AssertEqual("未充电", Formatting.FormatCharging(false, false), "Format false/false charging as 未充电");
        AssertEqual("已接电，未充电", Formatting.FormatCharging(false, true), "Format false/true charging as 已接电，未充电");

        AssertEqual("不可用", Formatting.FormatBatteryPercent(null), "Format null batteryPercent as 不可用");
        AssertEqual("不可用", Formatting.FormatPackageW(null), "Format null packageW as 不可用");
        AssertEqual("不可用", Formatting.FormatCpuMHz(null), "Format null cpuMHz as 不可用");
        AssertEqual("未知", Formatting.FormatCharging(null, true), "Format null charging as 未知");
        AssertEqual("未知", Formatting.FormatMode(null), "Format null mode as 未知");

        OsdPayload tpOff = Formatting.FormatHotkeyOsd(new HotkeyEventData { Action = "touchpad", State = "off", Code = 0x30 });
        AssertEqual("触摸板", tpOff.Title, "Touchpad OSD title");
        AssertEqual("已关闭", tpOff.StatusText, "Touchpad off OSD status");
        AssertTrue(!tpOff.IsStateUnknown, "Touchpad off is known");

        OsdPayload kbLow = Formatting.FormatHotkeyOsd(new HotkeyEventData { Action = "keyboardBacklight", State = "low", Code = 0x21 });
        AssertEqual("半亮", kbLow.StatusText, "Keyboard backlight low OSD status");
        AssertEqual(1, kbLow.LevelIndex, "Keyboard backlight level index");

        OsdPayload micUnknown = Formatting.FormatHotkeyOsd(new HotkeyEventData { Action = "microphoneMute", State = null, Code = 0xA1 });
        AssertTrue(micUnknown.IsStateUnknown, "Microphone null state flagged unknown");
        AssertEqual("已收到按键，状态未知", micUnknown.StatusText, "Microphone null state text");

        OsdPayload rrUnknown = Formatting.FormatHotkeyOsd(new HotkeyEventData { Action = "refreshRate", State = null, Code = 0xA2 });
        AssertTrue(rrUnknown.IsStateUnknown, "Refresh rate null state flagged unknown");
    }

    private static void RunRevisionTrackerTests()
    {
        var tracker = new RevisionTracker();
        bool needCaps;

        DateTime sampleTime = DateTime.UtcNow;
        AssertTrue(tracker.AcceptStatus(new DeviceSnapshot { InstanceId = "inst-1", DeviceGeneration = 1, Revision = 10, TimestampUtc = sampleTime }, out needCaps), "Initial snapshot accepted");
        AssertTrue(needCaps, "Initial snapshot requests capabilities refresh");

        AssertTrue(!tracker.AcceptStatus(new DeviceSnapshot { InstanceId = "inst-1", DeviceGeneration = 1, Revision = 10 }, out needCaps), "Duplicate revision dropped");
        AssertTrue(!tracker.AcceptStatus(new DeviceSnapshot { InstanceId = "inst-1", DeviceGeneration = 1, Revision = 9 }, out needCaps), "Older revision dropped");

        AssertTrue(tracker.AcceptStatus(new DeviceSnapshot { InstanceId = "inst-1", DeviceGeneration = 1, Revision = 11, TimestampUtc = sampleTime }, out needCaps), "State-only revision accepted with the same sample timestamp");
        AssertTrue(!needCaps, "Contiguous revision does not force capabilities refresh");

        AssertTrue(tracker.AcceptStatus(new DeviceSnapshot { InstanceId = "inst-1", DeviceGeneration = 1, Revision = 14 }, out needCaps), "Gap revision accepted");
        AssertTrue(needCaps, "Gap revision requests capabilities refresh");

        AssertTrue(tracker.AcceptStatus(new DeviceSnapshot { InstanceId = "inst-1", DeviceGeneration = 2, Revision = 15 }, out needCaps), "Generation bump accepted");
        AssertTrue(needCaps, "Generation bump requests capabilities refresh");

        AssertTrue(tracker.AcceptStatus(new DeviceSnapshot { InstanceId = "inst-2", DeviceGeneration = 0, Revision = 1 }, out needCaps), "New instanceId resets revision cleanly");
        AssertTrue(needCaps, "New instanceId requests capabilities refresh");

        AssertTrue(tracker.AcceptHotkey("inst-1", 1), "Hotkey rev 1 accepted");
        AssertTrue(!tracker.AcceptHotkey("inst-1", 1), "Duplicate hotkey rev dropped");
        AssertTrue(tracker.AcceptHotkeyHeartbeat("inst-1", 2), "Hotkey heartbeat accepted");
        AssertTrue(tracker.AcceptHotkey("inst-1", 2), "Hotkey rev 2 after heartbeat with same rev 2 accepted");
        bool gap;
        AssertTrue(tracker.AcceptHotkey("inst-1", 4, out gap) && gap, "Hotkey revision gap detected");
        AssertTrue(tracker.AcceptHotkey("inst-1", 5, out gap) && !gap, "Consecutive hotkey has no gap");
        AssertTrue(tracker.AcceptHotkey("inst-2", 1), "New instanceId hotkey rev 1 accepted");
    }

    private static void RunDemoClientTests()
    {
        using (var demo = new DemoDeviceClient())
        {
            demo.Start();
            DeviceClientState s0 = demo.GetState();
            AssertTrue(s0.IsDemo, "Demo state marked IsDemo");
            AssertEqual("1.1.0-demo", s0.Snapshot.ServiceVersion, "Demo identifies the simulated backend version");
            AssertEqual("balanced", s0.Snapshot.Mode, "Demo initial mode balanced");

            ModeSwitchResult r1 = demo.SetPerformanceModeAsync("performance", CancellationToken.None).GetAwaiter().GetResult();
            AssertTrue(r1.Success && r1.ConfirmedMode == "performance", "Demo switches to performance");

            demo.SetScenarioReadbackFailure();
            ModeSwitchResult rFail = demo.SetPerformanceModeAsync("balanced", CancellationToken.None).GetAwaiter().GetResult();
            AssertTrue(!rFail.Success && rFail.ErrorCode == "ReadbackMismatch", "Demo simulates ReadbackMismatch");
            AssertEqual("performance", demo.GetState().Snapshot.Mode, "Demo preserves firmware mode after mismatch");

            demo.SimulateDisconnect();
            AssertTrue(demo.GetState().IsSnapshotStale, "Demo disconnect marks snapshot stale");
            ModeSwitchResult rOff = demo.SetPerformanceModeAsync("balanced", CancellationToken.None).GetAwaiter().GetResult();
            AssertTrue(!rOff.Success && rOff.ErrorCode == "ServiceOffline", "Demo disconnect blocks writes");

            demo.SimulateReconnect();
            AssertTrue(!demo.GetState().IsSnapshotStale, "Demo reconnect clears stale flag");

            demo.SetScenarioAllUnknown();
            AssertTrue(demo.GetState().Snapshot.PackageW == null, "Demo unknown sets packageW null");

            demo.SetScenarioZeroValues();
            AssertEqual(0.0, demo.GetState().Snapshot.PackageW, "Demo zero sets packageW 0.0");
            AssertEqual(0.0, demo.GetState().Snapshot.BatteryPercent, "Demo zero sets batteryPercent 0");

            HotkeyEventData receivedHotkey = null;
            demo.HotkeyReceived += delegate(object sender, HotkeyEventData evt) { receivedHotkey = evt; };
            demo.EmitDemoHotkey("touchpad", "off", 0x30);
            AssertTrue(receivedHotkey != null && receivedHotkey.Action == "touchpad" && receivedHotkey.State == "off", "Demo emits hotkey event");
            demo.SetStatusSubscriptionActive(false);
            long heldRevision = demo.GetState().Snapshot.Revision;
            AssertTrue(!WaitUntil(() => demo.GetState().Snapshot.Revision != heldRevision, 2100) && !demo.GetState().IsSnapshotStale,
                "Demo telemetry timer stays paused without disconnecting");
            demo.SetStatusSubscriptionActive(true);
            AssertTrue(WaitUntil(() => demo.GetState().Snapshot.Revision > heldRevision, 1000), "Demo timer resumes immediately");
            demo.Stop();
        }
    }

    private static void RunRefreshRateAndPreferencesTests()
    {
        int[] rates = { 120, 48, 90, 60, 120 };
        AssertEqual(120, SessionHardware.SelectAutoRefreshRate(true, 60, rates), "AC selects highest distinct rate");
        AssertEqual(60, SessionHardware.SelectAutoRefreshRate(false, 120, rates), "Battery selects lowest rate at least 60 Hz");
        AssertEqual(90, SessionHardware.SelectAutoRefreshRate(false, null, new int[] { 48, 120, 90 }), "Battery can use a minimum above 60 Hz");
        AssertEqual(null, SessionHardware.SelectAutoRefreshRate(true, 120, rates), "AC already at target");
        AssertEqual(null, SessionHardware.SelectAutoRefreshRate(false, 60, rates), "Battery already at target");
        AssertEqual(null, SessionHardware.SelectAutoRefreshRate(true, 48, new int[] { 60 }), "Single rate skipped");
        AssertEqual(null, SessionHardware.SelectAutoRefreshRate(true, null, new int[] { 48, 60, 60 }), "Duplicate valid rate skipped");
        AssertEqual(null, SessionHardware.SelectAutoRefreshRate(false, null, new int[] { 24, 59 }), "Sub-60 modes skipped");
        AssertEqual(null, SessionHardware.SelectAutoRefreshRate(false, null, null), "Unknown modes skipped");
        AssertEqual(null, SessionHardware.SelectAutoRefreshRate(true, null, new int[0]), "Empty modes skipped");

        AssertEqual("不可用", Formatting.FormatWhFromMWh(null), "Unknown capacity in Wh");
        AssertEqual("0.0 Wh（0 mWh）", Formatting.FormatWhFromMWh(0), "Zero capacity in Wh");
        AssertEqual("70.0 Wh（69992 mWh）", Formatting.FormatWhFromMWh(69992), "Design capacity in Wh and mWh");
        AssertEqual("73.7 Wh（73746 mWh）", Formatting.FormatWhFromMWh(73746), "Full capacity in Wh and mWh");

        string path = Path.GetTempFileName();
        try
        {
            File.WriteAllText(path, "{\"osdDurationMs\":1400}");
            AssertTrue(new UserPreferences().OsdEnabled, "New preferences enable OSD");
            AssertTrue(UserPreferences.Load(path).OsdEnabled, "Legacy preferences without OSD enable it");
            File.WriteAllText(path, "{\"osdEnabled\":false,\"osdDurationMs\":1400}");
            UserPreferences prefs = UserPreferences.Load(path);
            AssertTrue(!prefs.OsdEnabled, "Explicit false is respected when loading settings");
            AssertTrue(!prefs.AutoRefreshByPower && prefs.OsdDurationMs == 1400, "Legacy preferences keep duration and opt out of auto refresh");
            prefs.AutoRefreshByPower = true;
            prefs.OsdDurationMs = 2500;
            prefs.Save(path, PreferenceField.OsdDurationMs | PreferenceField.AutoRefreshByPower);
            var json = new JavaScriptSerializer().Deserialize<Dictionary<string, object>>(File.ReadAllText(path));
            AssertEqual(false, json["osdEnabled"], "Explicit false is persisted");
            AssertTrue(!UserPreferences.Load(path).OsdEnabled, "OSD remains disabled after save and reload");
            AssertEqual(true, json["autoRefreshByPower"], "Auto refresh saved under public JSON key");
            UserPreferences restored = UserPreferences.Load(path);
            AssertTrue(restored.AutoRefreshByPower && restored.OsdDurationMs == 2500, "Auto refresh and duration survive reload");
        }
        finally { File.Delete(path); File.Delete(path + ".lock"); }
    }

    private static void RunTrayModeOrderingTests()
    {
        DateTime time = DateTime.UtcNow;
        var state = new DeviceClientState {
            HotkeyStreamAvailable = true, LastConfirmedAtUtc = time,
            Snapshot = new DeviceSnapshot { InstanceId = "test", Revision = 10, TimestampUtc = time, Mode = "balanced" }
        };
        var evt = new HotkeyEventData { InstanceId = "test", State = "performance", TimestampUtc = time.AddSeconds(1) };
        var overlay = new TrayModeOverride();
        overlay.Remember(1, evt, state.Snapshot);
        var tray = state.Clone();
        overlay.Apply(tray);
        AssertTrue(tray.Snapshot.Mode == "performance" && state.Snapshot.Mode == "balanced",
            "A newer hotkey updates only the tray copy of the confirmed mode");
        state.Snapshot.Revision++;
        overlay.Apply(state);
        AssertEqual("balanced", state.Snapshot.Mode, "State-only confirmation supersedes a previously received hotkey");
        overlay.Remember(2, evt, state.Snapshot);
        state.LastConfirmedAtUtc = time.AddSeconds(2);
        tray = state.Clone();
        overlay.Apply(tray);
        AssertEqual("performance", tray.Snapshot.Mode, "Same revision RPC arrival preserves the newer hotkey");
        state.Snapshot.TimestampUtc = time.AddSeconds(2);
        overlay.Apply(state);
        AssertEqual("balanced", state.Snapshot.Mode, "Delayed hotkey cannot replace a mode confirmed after the event");
        overlay.ClearThrough(4);
        evt.TimestampUtc = time.AddSeconds(3);
        overlay.Remember(3, evt, state.Snapshot);
        overlay.Apply(state);
        AssertEqual("balanced", state.Snapshot.Mode, "A queued hotkey cannot revive an override retired by a write");
    }

    private static RadioToggleResult Set(this WirelessRadioController controller, WirelessKind kind, RadioPowerState target, CancellationToken token)
    {
        return controller.SetAsync(kind, target, token).GetAwaiter().GetResult();
    }

    private static WirelessRadioController FakeRadioController(Func<WirelessKind, CancellationToken, RadioEndpoint> open)
    {
        return new WirelessRadioController((kind, ct) => Task.FromResult(open(kind, ct)), () => Task.FromResult(1));
    }

    private static RadioEndpoint FakeEndpoint(Func<RadioPowerState> read, Action<RadioPowerState, CancellationToken> write, Action release)
    {
        return new RadioEndpoint(read, (target, token) => { write(target, token); return Task.FromResult(1); }, release);
    }

    private static void RunWirelessTests()
    {
        // Only injected endpoints are opened here. No test binds the native radio writer.
        var state = RadioPowerState.Off;
        int writes = 0, reads = 0, releases = 0;
        bool mismatch = false, failRead = false, denied = false, timeout = false;
        var controller = FakeRadioController((kind, ct) => FakeEndpoint(delegate
        {
            reads++;
            if (failRead) throw new InvalidOperationException("模拟读取错误");
            return state;
        }, delegate(RadioPowerState target, CancellationToken token)
        {
            writes++;
            if (denied) throw new UnauthorizedAccessException();
            if (timeout) throw new TimeoutException();
            if (!mismatch) state = target;
        }, () => releases++));

        var none = CancellationToken.None;
        RadioToggleResult result = controller.Set(WirelessKind.Wifi, RadioPowerState.On, none);
        AssertTrue(result.Ok && result.ConfirmedState == RadioPowerState.On && reads == 2 && writes == 1, "Wi-Fi on requires post-write confirmation");
        result = controller.Set(WirelessKind.Bluetooth, RadioPowerState.Off, none);
        AssertTrue(result.Ok && result.ConfirmedState == RadioPowerState.Off && reads == 4 && writes == 2, "Bluetooth off requires post-write confirmation");
        AssertTrue(controller.Set(WirelessKind.Wifi, state, none).Ok && writes == 2, "Confirmed target skips redundant write");
        state = RadioPowerState.Disabled;
        result = controller.Set(WirelessKind.Wifi, RadioPowerState.On, none);
        AssertTrue(!result.Ok && result.ConfirmedState == state && result.Error.Contains("硬件") && writes == 2, "Hardware disable rejects software write");
        state = RadioPowerState.Unknown;
        result = controller.Set(WirelessKind.Bluetooth, RadioPowerState.Off, none);
        AssertTrue(!result.Ok && result.Error.Contains("未知") && writes == 2, "Unknown radio cannot be toggled");
        state = RadioPowerState.Off;
        mismatch = true;
        result = controller.Set(WirelessKind.Wifi, RadioPowerState.On, none);
        AssertTrue(!result.Ok && result.ConfirmedState == state && result.Error.Contains("读回") && writes == 3, "Mismatch returns actual state without retry");
        denied = true;
        result = controller.Set(WirelessKind.Wifi, RadioPowerState.On, none);
        AssertTrue(!result.Ok && result.Error.Contains("拒绝") && writes == 4, "Access denial is isolated");
        denied = false;
        timeout = true;
        result = controller.Set(WirelessKind.Wifi, RadioPowerState.On, none);
        AssertTrue(!result.Ok && result.Error.Contains("超时") && writes == 5, "Timeout is reported without replay");
        timeout = false;
        failRead = true;
        result = controller.Set(WirelessKind.Wifi, RadioPowerState.On, none);
        AssertTrue(!result.Ok && result.Error.Contains("模拟读取错误") && writes == 5, "Read exception is isolated");
        AssertEqual(9, releases, "Endpoint released on all acquired paths");
        result = controller.Set(WirelessKind.Wifi, RadioPowerState.Disabled, none);
        AssertTrue(!result.Ok && releases == 9, "Invalid target rejected before opening endpoint");
        int settlingReads = 0, settlingWrites = 0;
        var settling = FakeRadioController((kind, token) => FakeEndpoint(
            () => ++settlingReads >= 3 ? RadioPowerState.On : RadioPowerState.Off,
            delegate { settlingWrites++; }, null));
        result = settling.Set(WirelessKind.Wifi, RadioPowerState.On, none);
        AssertTrue(result.Ok && settlingReads == 3 && settlingWrites == 1, "Delayed radio transition is confirmed without a second write");
        var failedRelease = FakeRadioController((kind, token) => FakeEndpoint(
            () => RadioPowerState.On, delegate { }, delegate { throw new InvalidOperationException("释放失败"); }));
        result = failedRelease.Set(WirelessKind.Wifi, RadioPowerState.On, none);
        AssertTrue(!result.Ok && result.Error.Contains("释放失败"), "Endpoint disposal error cannot report success");
        var interrupted = FakeRadioController(delegate { throw new OperationCanceledException(); });
        result = interrupted.Set(WirelessKind.Wifi, RadioPowerState.On, none);
        AssertTrue(!result.Ok && result.Error.Contains("已取消"), "System cancellation is reported when caller is active");

        int postReads = 0;
        var postFailure = FakeRadioController((kind, token) => FakeEndpoint(delegate
        {
            if (++postReads > 2) throw new Exception("模拟读回错误");
            return RadioPowerState.On;
        }, delegate { }, null));
        result = postFailure.Set(WirelessKind.Bluetooth, RadioPowerState.Off, none);
        AssertTrue(!result.Ok && result.ConfirmedState == RadioPowerState.Unknown && result.Error.Contains("读回"), "Failed readback after write has unknown outcome");
        var missing = FakeRadioController(delegate { throw new InvalidOperationException("设备已移除"); });
        AssertTrue(missing.Set(WirelessKind.Wifi, RadioPowerState.On, none).Error.Contains("设备已移除"), "Missing device handled before acquisition");

        using (var canceled = new CancellationTokenSource())
        {
            canceled.Cancel();
            bool stopped = false;
            try { controller.Set(WirelessKind.Wifi, RadioPowerState.On, canceled.Token); }
            catch (OperationCanceledException) { stopped = true; }
            AssertTrue(stopped && releases == 9, "Pre-cancelled operation does not open endpoint");
        }
        using (var cancel = new CancellationTokenSource())
        {
            int attempted = 0;
            var canceledAfterRead = FakeRadioController((kind, token) => FakeEndpoint(
                delegate { cancel.Cancel(); return RadioPowerState.Off; }, delegate { attempted++; }, null));
            bool stopped = false;
            try { stopped = !canceledAfterRead.Set(WirelessKind.Wifi, RadioPowerState.On, cancel.Token).Ok; }
            catch (OperationCanceledException) { stopped = true; }
            AssertTrue(stopped && attempted == 0, "Cancellation after initial read prevents write");
        }
    }

    private static void RunWirelessConcurrencyTests()
    {
        var consent = new TaskCompletionSource<int>();
        int caller = Thread.CurrentThread.ManagedThreadId, prompts = 0, promptThread = 0, opens = 0;
        var auth = new WirelessRadioController((k, ct) =>
        {
            opens++;
            return Task.FromResult(FakeEndpoint(() => RadioPowerState.On, delegate { }, null));
        }, delegate { promptThread = Thread.CurrentThread.ManagedThreadId; prompts++; return prompts == 1 ? consent.Task : Task.FromResult(1); });
        AssertTrue(WindowsRadios.CanOfferToggle(1, RadioPowerState.Off) && !WindowsRadios.CanOfferToggle(2, RadioPowerState.On) &&
            !WindowsRadios.CanOfferToggle(1, RadioPowerState.Disabled) && prompts == 0, "Passive eligibility needs no consent");
        Task<RadioToggleResult> first = auth.SetAsync(WirelessKind.Wifi, RadioPowerState.On, CancellationToken.None);
        AssertTrue(!first.IsCompleted && promptThread == caller && opens == 0, "First click starts consent on caller thread and returns asynchronously");
        consent.SetResult(2);
        AssertTrue(!first.Result.Ok && first.Result.Error.Contains("拒绝") && opens == 0, "User denial never opens a writer");
        AssertTrue(auth.Set(WirelessKind.Wifi, RadioPowerState.On, CancellationToken.None).Ok && prompts == 2, "Explicit click retries denied consent");
        AssertTrue(auth.Set(WirelessKind.Bluetooth, RadioPowerState.On, CancellationToken.None).Ok && prompts == 2, "Allowed consent is reused across radios");

        using (var enumerating = new ManualResetEventSlim())
        using (var enumerationCanceled = new CancellationTokenSource())
        {
            var list = new TaskCompletionSource<RadioEndpoint>();
            int opened = 0, written = 0, released = 0;
            var controller = new WirelessRadioController((kind, token) =>
            {
                Interlocked.Increment(ref opened);
                enumerating.Set();
                return list.Task;
            }, () => Task.FromResult(1));
            var click = controller.SetAsync(WirelessKind.Wifi, RadioPowerState.On, enumerationCanceled.Token);
            AssertTrue(enumerating.Wait(3000), "Write transaction begins asynchronous enumeration");
            enumerationCanceled.Cancel();
            AssertTrue(click.Wait(3000) && !click.Result.Ok &&
                !controller.Set(WirelessKind.Wifi, RadioPowerState.Off, CancellationToken.None).Ok && opened == 1,
                "Canceled enumeration retains gate until native list completes");
            list.SetResult(FakeEndpoint(() => RadioPowerState.Off, delegate { written++; }, () => Interlocked.Increment(ref released)));
            AssertTrue(WaitUntil(() => Volatile.Read(ref released) == 1, 3000) && written == 0,
                "Late enumeration disposes its endpoint without starting an abandoned write");
        }

        foreach (int status in new[] { 2, 3 })
        {
            var native = new RadioCompletion();
            int closed = 0, released = 0;
            Task<int> failure = WindowsRadios.FinishOnTerminal<int>(native.Completion.Task,
                delegate { throw new InvalidOperationException(); }, () => closed++, () => released++);
            native.Invoke(IntPtr.Zero, status);
            bool faulted = false;
            try { failure.GetAwaiter().GetResult(); } catch (InvalidOperationException) { faulted = true; }
            AssertTrue(faulted && closed == 1 && released == 1, "Terminal canceled/error operation closes once even when GetResults fails");
        }

        foreach (bool cancelCaller in new[] { false, true })
        using (var started = new ManualResetEventSlim())
        using (var reconciling = new ManualResetEventSlim())
        using (var finishRead = new ManualResetEventSlim())
        using (var abandoned = new CancellationTokenSource())
        {
            var native = new RadioCompletion();
            int writes = 0, reads = 0, closes = 0, releases = 0, endpoints = 0;
            var radio = new WirelessRadioController((kind, ct) => Task.FromResult(new RadioEndpoint(delegate
            {
                if (Interlocked.Increment(ref reads) == 1) return RadioPowerState.Off;
                reconciling.Set();
                if (!finishRead.Wait(3000)) throw new TimeoutException();
                return RadioPowerState.On;
            }, delegate
            {
                writes++;
                var result = WindowsRadios.FinishOnTerminal(native.Completion.Task, () => 1, () => closes++, () => releases++);
                started.Set();
                return result;
            }, () => Interlocked.Increment(ref endpoints))), () => Task.FromResult(1), cancelCaller ? 5000 : 350);
            var pending = radio.SetAsync(WirelessKind.Wifi, RadioPowerState.On, abandoned.Token);
            AssertTrue(started.Wait(3000), "Fake native write started");
            if (cancelCaller) abandoned.Cancel();
            native.Invoke(IntPtr.Zero, 0);
            bool unknown;
            try { var result = pending.GetAwaiter().GetResult(); unknown = !result.Ok && result.ConfirmedState == RadioPowerState.Unknown; }
            catch (OperationCanceledException) { unknown = cancelCaller; }
            AssertTrue(unknown && closes == 0 && releases == 0 && endpoints == 0, "Abandoning a Started operation leaves native ownership intact");
            AssertTrue(!radio.Set(WirelessKind.Wifi, RadioPowerState.Off, CancellationToken.None).Ok && writes == 1, "Conflicting write is rejected after caller returns");
            native.Invoke(IntPtr.Zero, 1);
            native.Invoke(IntPtr.Zero, 1);
            AssertTrue(reconciling.Wait(3000) && closes == 1 && releases == 1, "Duplicate completion closes and releases exactly once");
            AssertTrue(!radio.Set(WirelessKind.Wifi, RadioPowerState.Off, CancellationToken.None).Ok && endpoints == 0, "Terminal write holds gate through readback");
            finishRead.Set();
            AssertTrue(WaitUntil(() => radio.Set(WirelessKind.Wifi, RadioPowerState.On, CancellationToken.None).Ok, 3000) &&
                writes == 1 && endpoints == 2, "Gate reopens after reconciliation without replay");
        }
    }

    private static void RunWirelessFormattingTests()
    {
        AssertEqual("0", WindowsWlan.DecodeSsid(new byte[] { 48 }), "ASCII SSID zero is a name");
        AssertEqual("实验网络", WindowsWlan.DecodeSsid(Encoding.UTF8.GetBytes("实验网络")), "UTF-8 SSID retains characters");
        AssertEqual("FF-00", WindowsWlan.DecodeSsid(new byte[] { 255, 0 }), "Binary SSID remains distinguishable");
        AssertEqual("A\\u000A", WindowsWlan.DecodeSsid(new byte[] { 65, 10 }), "Control bytes cannot break a diagnostic line");
        AssertEqual("A\\u000A", WindowsWlan.DisplaySsid("A\n"), "WinRT SSID uses the same one-line representation");
        AssertEqual(null, WindowsWlan.DecodeSsid(new byte[0]), "Empty SSID is unavailable");
        AssertEqual(null, WindowsWlan.DecodeSsid(new byte[33]), "Invalid SSID length rejected");
        AssertEqual("不可用", Formatting.FormatRadioState(null), "No radio reading");
        AssertEqual("未知", Formatting.FormatRadioState((RadioPowerState)0), "Reported state zero is unknown");
        AssertEqual("已开启", Formatting.FormatRadioState(RadioPowerState.On), "Radio on");
        AssertEqual("已关闭", Formatting.FormatRadioState(RadioPowerState.Off), "Radio off");
        AssertEqual("硬件已禁用", Formatting.FormatRadioState(RadioPowerState.Disabled), "Radio disabled");
        var snap = new SessionHardwareSnapshot { WifiRadioState = RadioPowerState.On, WifiConnected = true, WifiSsid = "网络-0" };
        AssertEqual("已开启 · 已连接 · 网络-0", Formatting.FormatWifiSummary(snap), "Wi-Fi shows exact SSID");
        snap.WifiSsid = null;
        AssertTrue(Formatting.FormatWifiSummary(snap).Contains("SSID 不可用"), "Connected without SSID");
        snap.WifiSsidAccessDenied = true;
        AssertTrue(Formatting.FormatWifiSummary(snap).Contains("SSID 访问受限"), "SSID permission denial preserves connection");
        snap.WifiConnected = false;
        AssertEqual("已开启 · 未连接", Formatting.FormatWifiSummary(snap), "Disconnected differs from radio off");
        snap.WifiConnected = null;
        AssertEqual("已开启 · 连接未知", Formatting.FormatWifiSummary(snap), "Unknown connection differs from false");
        AssertEqual("不可用", Formatting.FormatBluetoothSummary(snap), "Null presence and state");
        snap.BluetoothPresent = false;
        AssertEqual("未检测到设备", Formatting.FormatBluetoothSummary(snap), "False presence is a valid reading");
        snap.BluetoothPresent = true;
        AssertTrue(Formatting.FormatBluetoothSummary(snap).Contains("设备存在"), "Presence-only fallback");
        snap.BluetoothRadioState = RadioPowerState.Off;
        AssertEqual("已关闭", Formatting.FormatBluetoothSummary(snap), "Bluetooth radio off");
        foreach (string action in new[] { "wifi", "bluetooth", "winKeyLock" })
        {
            var evt = new HotkeyEventData { Action = action, State = "on" };
            OsdPayload on = Formatting.FormatHotkeyOsd(evt);
            AssertTrue(!on.IsStateUnknown && on.IconKind == (action == "winKeyLock" ? "fnlock" : action) &&
                on.StatusText == (action == "winKeyLock" ? "已锁定" : "已开启"), action + " on OSD");
            evt.State = "off";
            AssertEqual(action == "winKeyLock" ? "已解锁" : "已关闭", Formatting.FormatHotkeyOsd(evt).StatusText, action + " off OSD");
            evt.State = null;
            AssertTrue(Formatting.FormatHotkeyOsd(evt).IsStateUnknown, action + " unknown OSD");
        }
        foreach (string uri in new[] { "ms-settings:network-wifi", "ms-settings:bluetooth", "ms-settings:display", "ms-settings:sound" })
            AssertTrue(SessionHardware.IsAllowedSettingsUri(uri), "Allowed settings " + uri);
        foreach (string uri in new[] { null, "", "ms-settings:", "ms-settings:sound & calc", "ms-settings:display?x=1", "file:///C:/Windows", "cmd.exe", "https://example.org" })
            AssertTrue(!SessionHardware.IsAllowedSettingsUri(uri) && !SessionHardware.OpenWindowsSettings(uri), "Rejected URI " + uri);
    }

    private static void RunDisplayGateTest()
    {
        using (var autoReading = new ManualResetEventSlim())
        using (var releaseAuto = new ManualResetEventSlim())
        using (var manualStarted = new ManualResetEventSlim())
        using (var manualReading = new ManualResetEventSlim())
        {
            int hz = 60, reads = 0;
            var display = new DisplayRefreshController(delegate
            {
                if (Interlocked.Increment(ref reads) == 1)
                {
                    autoReading.Set();
                    if (!releaseAuto.Wait(5000)) throw new TimeoutException();
                }
                else manualReading.Set();
                return new DisplayRefreshInfo { CurrentHz = hz, SupportedHz = new[] {60, 90, 120} };
            }, (target, ct) =>
            {
                hz = target;
                return new RefreshRateResult { Ok = true, ConfirmedHz = hz };
            });
            var auto = Task.Run(() => display.ApplyAutoRefreshRateIfNeeded(true, display.Requests.Reserve(), CancellationToken.None));
            AssertTrue(autoReading.Wait(3000), "Auto refresh enters display decision");
            var manual = Task.Run(delegate
            {
                manualStarted.Set();
                return display.SetRefreshRate(90, display.Requests.Reserve(), CancellationToken.None);
            });
            try
            {
                AssertTrue(manualStarted.Wait(3000) && !manualReading.Wait(200), "Manual display operation waits for the complete auto decision and write");
            }
            finally { releaseAuto.Set(); }
            AssertTrue(auto.Result.ConfirmedHz == 120 && manual.Result.ConfirmedHz == 90 && hz == 90,
                "Serialized auto and manual writes leave the later manual rate confirmed");
            long previousWindow = display.Requests.Reserve();
            long automatic = display.Requests.Reserve();
            long tray = display.Requests.Reserve();
            AssertTrue(display.SetRefreshRate(120, tray, CancellationToken.None).Ok &&
                display.ApplyAutoRefreshRateIfNeeded(false, automatic, CancellationToken.None) == null &&
                !display.SetRefreshRate(60, previousWindow, CancellationToken.None).Ok && hz == 120,
                "Reverse dispatch across window, power and tray preserves the last submitted display target");
        }
    }

    private static void RunSessionWorkTests()
    {
        var none = CancellationToken.None;
        bool mic = false;
        int reads = 0, writes = 0;
        Func<bool> read = delegate { reads++; return mic; };
        Action<bool> write = delegate(bool value) { writes++; mic = value; };
        AssertTrue(SessionHardware.ConfirmMicTarget(true, read, write, none) == true && reads == 2 && writes == 1,
            "Microphone checks, writes and verifies explicit target on the same endpoint");
        AssertTrue(SessionHardware.ConfirmMicTarget(true, read, write, none) == null && writes == 1,
            "Changed microphone precondition aborts without another write");
        AssertTrue(SessionHardware.ConfirmMicTarget(false, read, delegate { }, none) == null,
            "Microphone readback mismatch is unconfirmed");

        var lifetime = new WindowLifetime();
        var token = lifetime.Token;
        var running = new TaskCompletionSource<bool>();
        WaitHandle handle = token.WaitHandle;
        Task<bool> work = lifetime.Run(async delegate
        {
            await running.Task.ConfigureAwait(false);
            return token.WaitHandle.WaitOne(0);
        });
        lifetime.Close();
        AssertTrue(token.IsCancellationRequested && !handle.SafeWaitHandle.IsClosed, "Closing cancels window and retains in-flight WaitHandle");
        running.SetResult(true);
        AssertTrue(work.Result && handle.SafeWaitHandle.IsClosed, "Last worker releases window CTS after reading cancellation");

        lifetime.Close();
        bool skipped = false;
        try { lifetime.Run(() => Task.FromResult(false)).GetAwaiter().GetResult(); }
        catch (OperationCanceledException) { skipped = true; }
        AssertTrue(skipped, "Late dispatcher callback sees cancellation after final CTS disposal");

        foreach (var device in new[] { SessionHardware.BrightnessRequests, SessionHardware.VolumeRequests, SessionHardware.MuteRequests })
        {
            int count = 0;
            long old = device.Reserve();
            long newer = device.Reserve();
            device.Run(newer, none, () => ++count, 0);
            AssertEqual(0, device.Run(old, none, () => ++count, 0), "Older device request is skipped across windows");
            bool canceled = false;
            try { device.Run(device.Reserve(), new CancellationToken(true), () => ++count, 0); }
            catch (OperationCanceledException) { canceled = true; }
            AssertTrue(canceled && count == 1, "Closed window cannot submit pending device write");
        }

        var snap = new SessionHardwareSnapshot();
        WindowsWlan.RecordSsid(snap, null, true);
        WindowsWlan.RecordSsid(snap, null, false);
        AssertTrue(snap.WifiSsidAccessDenied && snap.WifiSsid == null, "Later adapter failure preserves earlier SSID access denial");
        WindowsWlan.RecordSsid(snap, "中文Wi-Fi", false);
        AssertTrue(!snap.WifiSsidAccessDenied && snap.WifiSsid == "中文Wi-Fi", "First valid profile clears SSID denial");
        snap.WifiConnected = true;
        snap.WifiSsid = "中文\u2028A\u2029\u202e\u2067\u200e\u200f\u061cZ";
        string escaped = @"中文\u2028A\u2029\u202E\u2067\u200E\u200F\u061CZ";
        AssertEqual(escaped, WindowsWlan.DisplaySsid(snap.WifiSsid), "Line separators and bidi controls escaped without losing Chinese text");
        AssertTrue(Formatting.FormatWifiSummary(snap).Contains(escaped) &&
            SessionHardware.BuildDiagnosticsReport(null, snap, null, false, "test").Contains("SSID: " + escaped),
            "Session UI and exported diagnostics sanitize raw SSIDs");
        AssertEqual("0%（已静音）", Formatting.FormatSpeaker(0, true), "Muted volume zero remains visible");
        AssertEqual("0%（静音状态未知）", Formatting.FormatSpeaker(0, null), "Unknown mute state remains distinct from false");
        AssertEqual("已格式化", Formatting.WriteError("Timeout", "已格式化"), "Policy error uses the formatted message once");
        AssertEqual(Formatting.FormatIpcError("Timeout", null), Formatting.WriteError("Timeout", "  "), "Blank policy error uses code fallback");
        var caps = IpcProtocol.ParseCapabilities(new Dictionary<string, object> {
            { "policy", new Dictionary<string, object> { { "writable", true } } } });
        var state = new DeviceClientState { Capabilities = caps, Phase = ConnectionPhase.Connected };
        AssertTrue(!state.PolicyBatteryTarget(true).HasValue, "Missing snapshot cannot select smart policy");
        state.Snapshot = new DeviceSnapshot { Policy = "manual" };
        AssertTrue(!state.PolicyBatteryTarget(null).HasValue && state.PolicyBatteryTarget(false) == false, "Unknown preserved battery policy requires explicit choice");
        state.Snapshot.SmartOnBattery = false;
        AssertTrue(state.PolicyBatteryTarget(null) == false, "Known false battery policy is preserved");
        state.IsSnapshotStale = true;
        AssertTrue(!state.PolicyBatteryTarget(true).HasValue, "Stale state cannot submit an explicit battery policy");
        state.IsSnapshotStale = false;
        state.Phase = ConnectionPhase.Disconnected;
        AssertTrue(state.NeedsTrayProbe(true) && !state.PolicyBatteryTarget(false).HasValue, "Disconnected menu permits a read probe only");
        state.Phase = ConnectionPhase.Reconnecting;
        AssertTrue(state.NeedsTrayProbe(true), "Reconnecting menu can recover through an opening probe");

        SessionHardwareSnapshot liveRead = SessionHardware.ReadSnapshot();
        AssertTrue(liveRead != null && liveRead.SupportedRefreshHz != null, "Passive ReadSnapshot completes on the real read-only adapter path");
    }

    private static T Field<T>(object owner, string name)
    {
        return (T)owner.GetType().GetField(name, BindingFlags.Instance | BindingFlags.NonPublic).GetValue(owner);
    }

    private static void RunTrayPresentationTests()
    {
        Exception failure = null;
        var thread = new Thread(delegate()
        {
            var dispatcher = Dispatcher.CurrentDispatcher;
            SynchronizationContext.SetSynchronizationContext(new DispatcherSynchronizationContext(dispatcher));
            dispatcher.BeginInvoke(new Action(async delegate
            {
                try { await CheckPresentationAsync(); }
                catch (Exception ex) { failure = ex; }
                finally { dispatcher.InvokeShutdown(); }
            }));
            Dispatcher.Run();
        });
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        thread.Join();
        if (failure != null) throw new Exception("Presentation regression", failure);
    }

    private static async Task CheckPresentationAsync()
    {
        var queue = new SessionRefreshQueue();
        var first = new TaskCompletionSource<bool>();
        int reads = 0;
        bool requestedDetails = false;
        Func<bool, Task> sample = delegate(bool details)
        {
            requestedDetails = details;
            return ++reads == 1 ? first.Task : Task.FromResult(true);
        };
        Task drain = queue.Request(sample, false);
        bool shared = true;
        for (int i = 0; i < 20; i++) shared &= queue.Request(sample, i == 1) == drain;
        AssertTrue(shared && reads == 1, "Burst of refreshes shares one in-flight snapshot");
        first.SetResult(true);
        await drain;
        AssertTrue(reads == 2 && requestedDetails, "Exactly one follow-up preserves explicit SSID detail request");
        first = new TaskCompletionSource<bool>();
        reads = 0;
        drain = queue.Request(sample, false);
        Task pending = queue.Request(sample, false);
        queue.Close();
        first.SetResult(true);
        await pending;
        AssertTrue(drain == pending && reads == 1, "Closing drops queued snapshot and releases all waiters");

        var opening = new MenuOpeningSequence();
        int applied = 0;
        using (var release = new ManualResetEventSlim())
        {
            opening.Open();
            Task old = opening.ReadAsync(() => { release.Wait(3000); return 1; }, x => applied = x);
            AssertTrue(!old.IsCompleted, "Opening returns while local hardware read is pending");
            opening.Close();
            opening.Open();
            await opening.ReadAsync(() => 2, x => applied = x);
            release.Set();
            await old;
            AssertEqual(2, applied, "Old opening cannot overwrite reopened menu");
            opening.Open();
            release.Reset();
            Task closed = opening.ReadAsync(() => { release.Wait(); return 3; }, x => applied = x);
            opening.Close();
            release.Set();
            await closed;
            AssertEqual(2, applied, "Closed or disposed menu discards late samples");
        }

        using (var tray = new TrayManager(false, false))
        {
            tray.ApplyMenuHardware(new DisplayRefreshInfo { CurrentHz = 60, SupportedHz = new[] { 60, 120 } }, false);
            tray.UpdateState(new DeviceClientState { Phase = ConnectionPhase.Disconnected }, false, true);
            var mic = Field<Forms.ToolStripMenuItem>(tray, "_micItem");
            AssertTrue(mic.Enabled && Field<Forms.ToolStripMenuItem>(tray, "_refreshItem").Enabled &&
                Field<Forms.ToolStripMenuItem>(tray, "_winKeyItem").Enabled && !Field<Forms.ToolStripMenuItem>(tray, "_smartItem").Enabled,
                "Busy IPC leaves supported local tray controls enabled");
            bool? target = null;
            tray.MicToggleRequested += delegate(object sender, bool value) { target = value; };
            mic.PerformClick();
            AssertEqual(true, target, "Tray mic click carries inverse of displayed false");
            AssertTrue(Field<Forms.ToolStripMenuItem>(tray, "_dailyItem").CheckState == Forms.CheckState.Indeterminate &&
                Field<Forms.ToolStripMenuItem>(tray, "_smartItem").CheckState == Forms.CheckState.Indeterminate, "Unknown tray policy and daily state are indeterminate");
        }

        using (var demo = new DemoDeviceClient())
        {
            var prefs = new UserPreferences { CloseToTray = false };
            var window = new MainWindow(demo, prefs, null) { ShowActivated = false, ShowInTaskbar = false, Opacity = 0 };
            int closed = 0;
            window.Closed += delegate { closed++; };
            window.Show();
            window.RestorePage(2);
            window.WindowState = WindowState.Minimized;
            AssertTrue(closed == 0 && window.IsLoaded && window.SelectedPage == 2, "Ordinary minimize retains the window and current tab");
            window.WindowState = WindowState.Normal;
            prefs.CloseToTray = true;
            window.WindowState = WindowState.Minimized;
            AssertTrue(closed == 1, "Hide-to-tray minimize releases the original window");
            var reopened = new MainWindow(demo, prefs, null);
            reopened.RestorePage(window.SelectedPage);
            AssertEqual(2, reopened.SelectedPage, "Reopened window restores previous tab");
            reopened.Close();
        }

        string mockName = "Mechrevo.Control.Test." + Guid.NewGuid().ToString("N");
        var host = new TraySession(mockName);
        string path = Path.Combine(Path.GetTempPath(), Guid.NewGuid().ToString("N") + ".json");
        using (var diagnostic = new NamedPipeDeviceClient(mockName, true))
        using (var activeHost = new EventWaitHandle(true, EventResetMode.ManualReset, host.Name("HostReady")))
        {
            var window = new MainWindow(diagnostic, new UserPreferences(), path, null, null, null, host, true);
            var win = Field<System.Windows.Controls.CheckBox>(window, "_winKeyToggle");
            AssertTrue(window.Title.Contains("只读") && Field<TraySession>(window, "_host") == null &&
                Field<WinKeyLocker>(window, "_winKeyLocker") == null && !win.IsEnabled,
                "Diagnostic UI ignores a ready host and cannot install a local hook");
            AssertTrue(!Field<System.Windows.Controls.CheckBox>(window, "_autoRefreshByPower").IsEnabled &&
                !Field<System.Windows.Controls.Primitives.ToggleButton>(window, "_osdToggle").IsEnabled && !File.Exists(path),
                "Diagnostic mode disables settings and automatic display writes");
            window.Close();
        }
        using (var client = new NamedPipeDeviceClient(mockName)) // never started
        using (var reload = new EventWaitHandle(false, EventResetMode.AutoReset, host.Name("ReloadSettings")))
        using (var ack = new EventWaitHandle(false, EventResetMode.AutoReset, host.Name("WinKeyAck")))
        using (var toggle = new EventWaitHandle(false, EventResetMode.AutoReset, host.Name("WinKeyOn")))
        using (var ready = new EventWaitHandle(true, EventResetMode.ManualReset, host.Name("HostReady")))
        using (var active = new EventWaitHandle(false, EventResetMode.ManualReset, host.Name("WinKeyActive")))
        {
            var prefs = new UserPreferences { CloseToTray = true };
            var window = new MainWindow(client, prefs, path, null, null, null, host)
                { ShowActivated = false, ShowInTaskbar = false, Opacity = 0 };
            try
            {
                window.Show();
                window.WindowState = WindowState.Minimized;
                AssertTrue(window.IsLoaded && prefs.CloseToTray && !Field<System.Windows.Controls.CheckBox>(window, "_closeToTray").IsEnabled,
                    "Hosted minimize retains the taskbar window and independent close preference");
                window.WindowState = WindowState.Normal;
                var win = Field<System.Windows.Controls.CheckBox>(window, "_winKeyToggle");
                AssertTrue(win.IsEnabled && win.IsChecked == false && Field<WinKeyLocker>(window, "_winKeyLocker") == null,
                    "Hosted window reads native hook status without a local hook");
                win.IsChecked = true;
                win.RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
                AssertTrue(toggle.WaitOne(0) && !win.IsEnabled && win.IsChecked == false, "Win key click waits for native readback");
                active.Set();
                ack.Set();
                await Task.Delay(350);
                AssertTrue(win.IsEnabled && win.IsChecked == true && !toggle.WaitOne(0), "Win key confirmed with no replay");
                active.Reset();
                window.SyncFromTray();
                AssertEqual(false, win.IsChecked, "Native unlock reflected in open window");
                ready.Reset();
                window.SyncFromTray();
                AssertTrue(window.Title.Contains("离线") && !win.IsEnabled && win.IsChecked == null,
                    "Hosted window displays offline instead of stale Win key status");
                ready.Set();
                window.SyncFromTray();
                var osd = Field<System.Windows.Controls.Primitives.ToggleButton>(window, "_osdToggle");
                osd.IsChecked = false;
                AssertTrue(reload.WaitOne(0) && !UserPreferences.Load(path).OsdEnabled, "OSD save signals tray after commit");
                File.WriteAllText(path, "{\"osdEnabled\":true}");
                window.SyncFromTray();
                AssertTrue(osd.IsChecked == true && !reload.WaitOne(0), "Tray OSD update never echoes back");
                var power = Field<System.Windows.Controls.CheckBox>(window, "_autoRefreshByPower");
                int localPower = 0;
                window.AutoRefreshByPowerChanged += delegate { localPower++; };
                using (new FileStream(path + ".lock", FileMode.Open, FileAccess.Write,
                    FileShare.None))
                {
                    power.IsChecked = true;
                    power.RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
                    osd.IsChecked = false;
                    AssertTrue(!prefs.AutoRefreshByPower && power.IsChecked == false && osd.IsChecked == true &&
                        prefs.OsdEnabled && !reload.WaitOne(0), "Failed saves roll back pending changes and send nothing");
                }
                power.IsChecked = true;
                power.RaiseEvent(new RoutedEventArgs(System.Windows.Controls.Primitives.ButtonBase.ClickEvent));
                AssertTrue(reload.WaitOne(0) && localPower == 0 && UserPreferences.Load(path).AutoRefreshByPower,
                    "Only the native tray receives a hosted power change");
            }
            finally
            {
                window.Close();
                File.Delete(path);
                File.Delete(path + ".lock");
            }
        }
    }

    private static void RunHostedLifecycleTest()
    {
        // Exercise the application's real single-instance dispatcher and X-close path
        // against a private pipe. Never enter the standalone power or hook paths.
        string pipe = "Mechrevo.Control.Test." + Guid.NewGuid().ToString("N");
        string path = Path.Combine(Path.GetTempPath(), Guid.NewGuid().ToString("N") + ".json");
        var host = new TraySession(pipe);
        var options = SessionOptions.Parse(new[] { "--pipe=" + pipe });
        Exception failure = null;
        using (var mutex = new Mutex(false, host.Name("Mutex")))
        using (var ready = new EventWaitHandle(true, EventResetMode.ManualReset, host.Name("HostReady")))
        using (var active = new EventWaitHandle(false, EventResetMode.ManualReset, host.Name("WinKeyActive")))
        using (var mock = new MockPipeServer(pipe))
        {
            mock.Start();
            var ui = new Thread(delegate()
            {
                try
                {
                    var dispatcher = Dispatcher.CurrentDispatcher;
                    dispatcher.BeginInvoke(DispatcherPriority.ApplicationIdle, new Action(async delegate
                    {
                        var window = (MainWindow)Application.Current.MainWindow;
                        try
                        {
                            AssertTrue(Field<TraySession>(window, "_host") != null && Field<WinKeyLocker>(window, "_winKeyLocker") == null,
                                "Program automatically enters hosted mode after HostReady");
                            window.WindowState = WindowState.Minimized;
                            var second = SessionOptions.Parse(new[] { "--window-only", "--pipe=" + pipe.ToUpperInvariant() });
                            string openToken = System.Diagnostics.Process.GetCurrentProcess().Id + "-1";
                            second.OpenToken = openToken;
                            using (var displayed = new EventWaitHandle(false, EventResetMode.AutoReset,
                                @"Local\MechrevoControl.Frontend.Opened." + openToken))
                            {
                                AssertEqual(0, await Task.Run(() => Program.Run(second, path)), "Second frontend confirms activation");
                                AssertTrue(displayed.WaitOne(0), "Tray receives the matching visible-window acknowledgment");
                            }
                            active.Set();
                            using (var changed = EventWaitHandle.OpenExisting(host.ChangedName)) changed.Set();
                            var win = Field<System.Windows.Controls.CheckBox>(window, "_winKeyToggle");
                            for (int i = 0; i < 100 && (window.WindowState == WindowState.Minimized || win.IsChecked != true); i++)
                                await Task.Delay(20);
                            AssertTrue(window.WindowState == WindowState.Normal && Application.Current.Windows.Count == 1,
                                "Activation restores exactly one hosted window");
                            AssertEqual(true, win.IsChecked, "Native status notification wakes the dispatcher");
                            ready.Reset();
                            for (int i = 0; i < 80 && !window.Title.Contains("离线"); i++) await Task.Delay(30);
                            AssertTrue(window.Title.Contains("离线") && !win.IsEnabled, "Auto-host detects crash without notification");
                            ready.Set();
                        }
                        catch (Exception ex) { failure = ex; }
                        finally { window.Close(); }
                    }));
                    AssertEqual(0, Program.Run(options, path), "X closes the WPF application despite CloseToTray");
                }
                catch (Exception ex) { failure = ex; }
            });
            ui.IsBackground = true;
            ui.SetApartmentState(ApartmentState.STA);
            ui.Start();
            if (!ui.Join(15000)) throw new Exception("Hosted dispatcher did not stop");
            if (failure != null) throw new Exception("Hosted lifecycle failed", failure);
            Mutex remaining;
            bool exists = Mutex.TryOpenExisting(@"Local\MechrevoControl.Frontend." + options.InstanceSuffix, out remaining);
            if (exists) remaining.Dispose();
            AssertTrue(!exists && host.Running() && !File.Exists(path), "Closing releases the frontend mutex and leaves the tray intact");
        }
    }

    private static void RunConfirmedWriteRefreshTests()
    {
        string name = "Mechrevo.Control.Test." + Guid.NewGuid().ToString("N");
        using (var mock = new MockPipeServer(name))
        using (var client = new NamedPipeDeviceClient(name))
        {
            mock.Start();
            var token = CancellationToken.None;
            client.RefreshNowAsync(token).Wait();
            long revision = client.GetState().Snapshot.Revision;
            mock.FailSnapshot = true;
            AssertTrue(!client.SetPerformanceModeAsync("performance", token).Result.Success && mock.LastWriteAttemptCount == 0,
                "Failed preflight blocks the mode write");
            mock.FailSnapshot = false;
            mock.SimulateTrayModeChange();
            AssertTrue(!client.SetDailySmoothAsync(true, token).Result.Success && mock.ExtensionWrites == 0,
                "A native tray change invalidates an earlier frontend intent");
            client.RefreshNowAsync(token).Wait();
            for (int i = 0; i < 2; i++)
            {
                mock.FailAfterExtension = true;
                bool ok = i == 0 ? client.SetPerformancePolicyAsync("smart", false, token).Result.Success :
                    client.SetDailySmoothAsync(true, token).Result.Success;
                DeviceClientState state = client.GetState();
                AssertTrue(ok && state.WriteConfirmedSnapshotPending && state.IsSnapshotStale && state.NeedsTrayProbe(true),
                    "Acknowledged extension write survives failed snapshot and requests a read probe");
                AssertTrue(!client.SetPerformancePolicyAsync("manual", true, token).Result.Success && mock.ExtensionWrites == i + 1,
                    "Client rechecks latest connection and policy under the write gate before sending");
                mock.FailSnapshot = false;
                client.RefreshNowAsync(token).Wait();
                state = client.GetState();
                AssertTrue(!state.WriteConfirmedSnapshotPending && !state.IsSnapshotStale && state.Phase == ConnectionPhase.Connected &&
                    state.Snapshot.Revision == revision && state.Snapshot.Policy == "smart" && state.Snapshot.SmartOnBattery == false &&
                    state.Snapshot.DailySmooth == (i == 1) && mock.ExtensionWrites == i + 1, "Same-revision read recovers connection with no write replay");
            }
        }
    }

    private static void RunStatusStandbyTests()
    {
        string pipeName = "Mechrevo.Control.v1.Standby." + Guid.NewGuid().ToString("N");
        using (var mock = new MockPipeServer(pipeName))
        using (var client = new NamedPipeDeviceClient(pipeName))
        using (var hotkey = new ManualResetEventSlim(false))
        {
            mock.Start();
            int sawStale = 0;
            client.StateChanged += delegate(object sender, DeviceClientState state)
            {
                if (state.IsSnapshotStale || state.LastError != null) Interlocked.Exchange(ref sawStale, 1);
            };
            client.HotkeyReceived += delegate(object sender, HotkeyEventData evt)
            {
                if (evt.Code == 0x42 && evt.State == "performance") hotkey.Set();
            };
            client.SetStatusSubscriptionActive(false);
            client.Start();
            AssertTrue(WaitUntil(() => client.GetState().HotkeyStreamAvailable, 6000) && mock.StatusSubscribers == 0,
                "Starting paused opens only the hotkey stream");
            client.SetStatusSubscriptionActive(true);
            AssertTrue(WaitUntil(() => mock.StatusSubscribers == 1 && mock.SnapshotRequests >= 3 && client.GetState().Snapshot.Revision >= 2, 4000),
                "Status subscription can be enabled after starting paused");
            client.SetStatusSubscriptionActive(false);
            // As in the service, the next status write detects the closed client pipe.
            mock.BroadcastSnapshot();
            AssertTrue(WaitUntil(() => mock.StatusSubscribers == 0, 4000), "Standby closes the server-side status subscription");
            DeviceClientState held = client.GetState();
            int capsBefore = mock.CapabilityRequests;
            int snapsBefore = mock.SnapshotRequests;
            mock.BroadcastSnapshot();
            mock.SendHotkey("performanceMode", "performance", 0x42);
            AssertTrue(hotkey.Wait(3000) && mock.HotkeySubscriptionsOpened == 1, "Original hotkey pipe delivers a confirmed mode in standby");
            AssertTrue(held.Snapshot != null && client.GetState().Snapshot.Revision == held.Snapshot.Revision &&
                held.Phase == ConnectionPhase.Connected && sawStale == 0, "Standby preserves confirmed revision without stale or disconnect events");
            client.SetStatusSubscriptionActive(true);
            AssertTrue(WaitUntil(() => mock.StatusSubscribers == 1 && mock.CapabilityRequests > capsBefore &&
                mock.SnapshotRequests > snapsBefore && client.GetState().Snapshot.Revision > held.Snapshot.Revision, 4000),
                "Resuming reloads capabilities and snapshot and reconnects status");
            AssertTrue(!client.GetState().IsSnapshotStale && sawStale == 0, "Resumed snapshot remains clean");
            int priorSubscriptions = mock.StatusSubscriptionsOpened;
            for (int i = 0; i < 5; i++)
            {
                client.SetStatusSubscriptionActive(false);
                client.SetStatusSubscriptionActive(true);
            }
            AssertTrue(WaitUntil(() =>
            {
                mock.BroadcastSnapshot();
                return mock.StatusSubscribers == 1 && mock.StatusSubscriptionsOpened > priorSubscriptions;
            }, 4000), "Rapid pause/resume restores one status stream without disturbing hotkeys");
            long revision = mock.BroadcastSnapshot();
            AssertTrue(WaitUntil(() => client.GetState().Snapshot.Revision >= revision, 3000) && sawStale == 0 &&
                mock.HotkeySubscriptionsOpened == 1, "Resumed stream delivers live status without a hotkey reconnect");
            client.SetStatusSubscriptionActive(false);
            client.Stop();
            int restartSnaps = mock.SnapshotRequests;
            int restartCaps = mock.CapabilityRequests;
            client.Start();
            AssertTrue(WaitUntil(() => mock.HotkeySubscriptionsOpened == 2, 4000), "Client can restart while status is paused");
            AssertTrue(WaitUntil(() => client.GetState().HotkeyStreamAvailable &&
                mock.CapabilityRequests > restartCaps && mock.SnapshotRequests > restartSnaps, 4000),
                "Restarted standby has a confirmed hotkey stream");
            snapsBefore = mock.SnapshotRequests;
            capsBefore = mock.CapabilityRequests;
            mock.RejectHotkeySubscription = true;
            mock.CloseHotkeyStream();
            AssertTrue(WaitUntil(() => !client.GetState().HotkeyStreamAvailable && mock.SnapshotRequests > snapsBefore, 4000) &&
                mock.CapabilityRequests == capsBefore && client.GetState().Phase == ConnectionPhase.Connected,
                "Losing only the hotkey pipe checks one snapshot and keeps tray connected");
            AssertTrue(WaitUntil(() => mock.RejectedHotkeys > 0, 5000) &&
                !client.GetState().IsSnapshotStale && sawStale == 0 && mock.SnapshotRequests == snapsBefore + 1,
                "CapabilityUnavailable in standby keeps confirmed state without an outage probe");
            mock.PauseService();
            AssertTrue(WaitUntil(() =>
            {
                DeviceClientState state = client.GetState();
                return state.IsSnapshotStale && state.Phase == ConnectionPhase.Reconnecting &&
                    state.LastError != null && state.LastError.Code == "ServiceOffline";
            }, 18000), "Actual service outage in standby marks the snapshot stale and disables tray writes");
            mock.ResumeService();
            AssertTrue(WaitUntil(() => client.GetState().Phase == ConnectionPhase.Connected &&
                !client.GetState().IsSnapshotStale && !client.GetState().HotkeyStreamAvailable, 12000),
                "Standby recovers even if the restored service still lacks hotkey capability");
        }
    }

    private static void RunMockPipeIntegrationTests()
    {
        string pipeName = "Mechrevo.Control.v1.Test." + Guid.NewGuid().ToString("N");
        using (var mock = new MockPipeServer(pipeName))
        {
            mock.Start();
            using (var client = new NamedPipeDeviceClient(pipeName))
            {
                HotkeyEventData latestHotkey = null;
                var hotkeyArrived = new ManualResetEventSlim(false);
                client.HotkeyReceived += delegate(object sender, HotkeyEventData evt)
                {
                    latestHotkey = evt;
                    hotkeyArrived.Set();
                };

                client.Start();
                bool connected = WaitUntil(() =>
                {
                    DeviceClientState st = client.GetState();
                    return st.Phase == ConnectionPhase.Connected && st.Snapshot != null && st.Capabilities != null && st.HotkeyStreamAvailable;
                }, 6000);
                AssertTrue(connected, "NamedPipeDeviceClient connects, fetches snapshot/capabilities, and opens both streams");

                ModeSwitchResult sw1 = client.SetPerformanceModeAsync("performance", CancellationToken.None).GetAwaiter().GetResult();
                AssertTrue(sw1.Success && sw1.ConfirmedMode == "performance",
                    "Mock pipe switches balanced -> performance" + (sw1.Success ? "" : (" [" + sw1.ErrorCode + ": " + sw1.ErrorMessage + "]")));
                AssertEqual("performance", client.GetState().Snapshot.Mode, "Client state reflects performance after readback");

                mock.SendHotkey("touchpad", "off", 0x30);
                AssertTrue(hotkeyArrived.Wait(3000) && latestHotkey != null && latestHotkey.Action == "touchpad", "Dedicated hotkey stream delivers touchpad event");

                hotkeyArrived.Reset();
                mock.SendHotkey("microphoneMute", null, 0xA1);
                AssertTrue(hotkeyArrived.Wait(3000) && latestHotkey != null && latestHotkey.Action == "microphoneMute" && latestHotkey.State == null, "Hotkey stream delivers state=null microphone event");

                // Heartbeat available=false closes stream cleanly without replaying old events
                mock.SendHotkeyHeartbeat(false);
                bool hotkeyMarkedDown = WaitUntil(() => !client.GetState().HotkeyStreamAvailable, 3000);
                AssertTrue(hotkeyMarkedDown, "Hotkey heartbeat available=false updates stream availability to false");

                bool hotkeyRecovered = WaitUntil(() => client.GetState().HotkeyStreamAvailable, 4000);
                AssertTrue(hotkeyRecovered, "Hotkey stream reconnects cleanly");

                AssertTrue(client.SetPerformancePolicyAsync("smart", true, CancellationToken.None).GetAwaiter().GetResult().Success, "Pipe policy write response");
                AssertTrue(client.SetDailySmoothAsync(true, CancellationToken.None).GetAwaiter().GetResult().Success, "Pipe daily smooth write response");
                mock.NextWriteErrorCode = "InvalidRequest"; AssertEqual("InvalidRequest", client.SetPerformancePolicyAsync("manual", false, CancellationToken.None).GetAwaiter().GetResult().ErrorCode, "Legacy policy InvalidRequest");
                mock.NextWriteErrorCode = "CapabilityUnavailable"; AssertEqual("CapabilityUnavailable", client.SetDailySmoothAsync(true, CancellationToken.None).GetAwaiter().GetResult().ErrorCode, "Legacy daily smooth CapabilityUnavailable");

                // Error paths: ReadbackMismatch, CapabilityUnavailable, Busy
                mock.NextWriteErrorCode = "ReadbackMismatch";
                ModeSwitchResult swMismatch = client.SetPerformanceModeAsync("balanced", CancellationToken.None).GetAwaiter().GetResult();
                AssertTrue(!swMismatch.Success && swMismatch.ErrorCode == "ReadbackMismatch", "Client reports ReadbackMismatch");
                AssertEqual("performance", client.GetState().Snapshot.Mode, "Mode stays performance on ReadbackMismatch");

                mock.NextWriteErrorCode = "CapabilityUnavailable";
                ModeSwitchResult swUnavail = client.SetPerformanceModeAsync("balanced", CancellationToken.None).GetAwaiter().GetResult();
                AssertTrue(!swUnavail.Success && swUnavail.ErrorCode == "CapabilityUnavailable", "Client reports CapabilityUnavailable");

                mock.NextWriteErrorCode = "Busy";
                ModeSwitchResult swBusy = client.SetPerformanceModeAsync("balanced", CancellationToken.None).GetAwaiter().GetResult();
                AssertTrue(!swBusy.Success && swBusy.ErrorCode == "Busy", "Client reports Busy");

                mock.NextWriteErrorCode = "Timeout";
                ModeSwitchResult swTimeout = client.SetPerformanceModeAsync("balanced", CancellationToken.None).GetAwaiter().GetResult();
                AssertTrue(!swTimeout.Success && swTimeout.ErrorCode == "Timeout" && swTimeout.OutcomeUnknown, "Server timeout reports unknown outcome");

                // Disconnect during in-flight write: verify OutcomeUnknown and NO automatic write retry
                int attempts = mock.LastWriteAttemptCount;
                mock.DropNextWriteConnection = true;
                ModeSwitchResult swDrop = client.SetPerformanceModeAsync("balanced", CancellationToken.None).GetAwaiter().GetResult();
                AssertTrue(!swDrop.Success && swDrop.OutcomeUnknown, "Dropped in-flight write reports OutcomeUnknown without auto-retry");
                AssertEqual(attempts + 1, mock.LastWriteAttemptCount, "Dropped write was sent exactly once (no auto-retry)");

                // Server restart / disconnect -> stale -> reconnect
                mock.DisconnectClientsAndBumpInstance();
                bool becameStale = WaitUntil(() => client.GetState().IsSnapshotStale, 4000);
                AssertTrue(becameStale, "Disconnect marks last confirmed snapshot as stale");

                bool recovered = WaitUntil(() =>
                {
                    DeviceClientState st = client.GetState();
                    return st.Phase == ConnectionPhase.Connected && !st.IsSnapshotStale && st.Snapshot != null && st.Snapshot.InstanceId == mock.InstanceId;
                }, 6000);
                AssertTrue(recovered, "Client reconnects, accepts new instanceId, and clears stale state");

                // Switch back to balanced after recovery
                ModeSwitchResult sw2 = client.SetPerformanceModeAsync("balanced", CancellationToken.None).GetAwaiter().GetResult();
                AssertTrue(sw2.Success && sw2.ConfirmedMode == "balanced", "Mock pipe switches performance -> balanced after reconnect");
                AssertEqual(0, mock.MissingPreflight, "Every write follows a snapshot on the same connection");

                client.Stop();
            }
        }
    }

    private static int RunLiveVerify()
    {
        Console.WriteLine("=== Live 0.3.1 Verification (NamedPipeDeviceClient) ===");
        using (var client = new NamedPipeDeviceClient())
        {
            client.Start();
            bool ready = WaitUntil(() =>
            {
                DeviceClientState st = client.GetState();
                return st.Phase == ConnectionPhase.Connected && st.Snapshot != null && st.Capabilities != null;
            }, 8000);

            if (!ready)
            {
                DeviceClientState failState = client.GetState();
                Console.WriteLine("FAILED to connect to live service: " + (failState.LastError != null ? failState.LastError.Code + " " + failState.LastError.Message : "timeout"));
                return 1;
            }

            WaitUntil(() => client.GetState().HotkeyStreamAvailable, 4000);

            DeviceClientState initialState = client.GetState();
            DeviceSnapshot s = initialState.Snapshot;
            Console.WriteLine(string.Format("Connected! Model={0}, Service={1}, InstanceId={2}, Gen={3}, Rev={4}",
                s.Model, s.ServiceVersion, s.InstanceId, s.DeviceGeneration, s.Revision));
            Console.WriteLine(string.Format("Snapshot: mode={0}, ac={1}, battery={2}%, charging={3}, packageW={4}, cpuMHz={5}",
                s.Mode, s.Ac, s.BatteryPercent, s.Charging, s.PackageW, s.CpuMHz));
            Console.WriteLine(string.Format("Capabilities: mode.writable={0}, hotkeys.readable={1}, hotkeyStream={2}",
                initialState.Capabilities.Mode != null && initialState.Capabilities.Mode.Writable,
                initialState.Capabilities.Hotkeys != null && initialState.Capabilities.Hotkeys.Readable,
                initialState.HotkeyStreamAvailable));

            long revBefore = s.Revision;
            bool sawIncrement = WaitUntil(() =>
            {
                DeviceSnapshot cur = client.GetState().Snapshot;
                return cur != null && cur.Revision > revBefore;
            }, 5000);
            Console.WriteLine("Status subscription incremental revision observed=" + sawIncrement + " (rev=" + client.GetState().Snapshot.Revision + ")");

            string initialMode = s.Mode;
            if (initialMode != "balanced" && initialMode != "performance")
            {
                Console.WriteLine("Cannot run switch verification: unknown initial mode.");
                return 1;
            }

            string targetMode = initialMode == "balanced" ? "performance" : "balanced";
            Console.WriteLine("Switching " + initialMode + " -> " + targetMode + " ...");
            ModeSwitchResult r1 = client.SetPerformanceModeAsync(targetMode, CancellationToken.None).GetAwaiter().GetResult();
            Console.WriteLine(string.Format("Switch1: success={0}, confirmed={1}, error={2} {3}",
                r1.Success, r1.ConfirmedMode, r1.ErrorCode, r1.ErrorMessage));

            Thread.Sleep(2000);

            Console.WriteLine("Restoring " + targetMode + " -> " + initialMode + " ...");
            ModeSwitchResult r2 = client.SetPerformanceModeAsync(initialMode, CancellationToken.None).GetAwaiter().GetResult();
            Console.WriteLine(string.Format("Switch2: success={0}, confirmed={1}, error={2} {3}",
                r2.Success, r2.ConfirmedMode, r2.ErrorCode, r2.ErrorMessage));

            DeviceSnapshot finalSnap = client.GetState().Snapshot;
            Console.WriteLine(string.Format("Final snapshot mode={0}, rev={1}, packageW={2}, cpuMHz={3}",
                finalSnap.Mode, finalSnap.Revision, finalSnap.PackageW, finalSnap.CpuMHz));

            client.Stop();
            bool ok = sawIncrement && r1.Success && r1.ConfirmedMode == targetMode && r2.Success && r2.ConfirmedMode == initialMode && finalSnap.Mode == initialMode;
            Console.WriteLine("Live frontend integration passed=" + ok);
            return ok ? 0 : 1;
        }
    }

    private static bool WaitUntil(Func<bool> predicate, int timeoutMs)
    {
        DateTime deadline = DateTime.UtcNow.AddMilliseconds(timeoutMs);
        while (DateTime.UtcNow < deadline)
        {
            if (predicate())
            {
                return true;
            }
            Thread.Sleep(50);
        }
        return predicate();
    }

    private sealed class MockPipeServer : IDisposable
    {
        private readonly string _pipeName;
        private readonly object _gate = new object();
        private readonly List<BlockingCollection<string>> _statusSubscribers = new List<BlockingCollection<string>>();
        private readonly List<BlockingCollection<string>> _hotkeySubscribers = new List<BlockingCollection<string>>();
        private readonly List<NamedPipeServerStream> _openPipes = new List<NamedPipeServerStream>();
        private readonly JavaScriptSerializer _json = new JavaScriptSerializer();

        private volatile bool _stopping;
        private volatile bool _acceptPaused;
        private NamedPipeServerStream _pendingAcceptPipe;
        private Thread _acceptThread;
        private long _statusRev = 1;
        private long _hotkeyRev = 0;
        private string _mode = "balanced";
        private string _policy = "manual";
        private bool _batteryPolicy, _dailySmooth;
        private int _writeAttempts;
        private int _hotkeySubscriptionsOpened;
        private int _statusSubscriptionsOpened;
        private int _capabilityRequests;
        private int _snapshotRequests;
        private int _rejectedHotkeys;
        public volatile bool FailSnapshot;
        public volatile bool FailAfterExtension;
        public void SimulateTrayModeChange() { _mode = "performance"; }
        public int MissingPreflight;
        public int ExtensionWrites;
        public volatile bool RejectHotkeySubscription;
        public int RejectedHotkeys { get { return Volatile.Read(ref _rejectedHotkeys); } }

        public int StatusSubscribers { get { lock (_gate) return _statusSubscribers.Count; } }
        public int StatusSubscriptionsOpened { get { return Volatile.Read(ref _statusSubscriptionsOpened); } }
        public int HotkeySubscriptionsOpened { get { return Volatile.Read(ref _hotkeySubscriptionsOpened); } }
        public int CapabilityRequests { get { return Volatile.Read(ref _capabilityRequests); } }
        public int SnapshotRequests { get { return Volatile.Read(ref _snapshotRequests); } }

        public string InstanceId { get; private set; }
        public string NextWriteErrorCode { get; set; }
        public bool DropNextWriteConnection { get; set; }
        public int LastWriteAttemptCount { get { return _writeAttempts; } }

        public MockPipeServer(string pipeName)
        {
            _pipeName = pipeName;
            InstanceId = Guid.NewGuid().ToString();
        }

        public void Start()
        {
            _acceptThread = new Thread(AcceptLoop) { IsBackground = true };
            _acceptThread.Start();
        }

        public void SendHotkey(string action, string state, int code)
        {
            long rev = Interlocked.Increment(ref _hotkeyRev);
            string line = _json.Serialize(new
            {
                v = 1,
                @event = "hotkey",
                instanceId = InstanceId,
                revision = rev,
                data = new
                {
                    id = InstanceId + ":" + rev,
                    timestamp = DateTime.UtcNow.ToString("o"),
                    action = action,
                    state = state,
                    code = code
                }
            });
            EnqueueToSubscribers(_hotkeySubscribers, line);
        }

        public void SendHotkeyHeartbeat(bool available)
        {
            long rev = Interlocked.Read(ref _hotkeyRev);
            string line = _json.Serialize(new
            {
                v = 1,
                @event = "hotkeyHeartbeat",
                instanceId = InstanceId,
                revision = rev,
                data = new { available = available }
            });
            EnqueueToSubscribers(_hotkeySubscribers, line);
        }

        public void DisconnectClientsAndBumpInstance()
        {
            _acceptPaused = true;
            InstanceId = Guid.NewGuid().ToString();
            Interlocked.Exchange(ref _statusRev, 1);
            Interlocked.Exchange(ref _hotkeyRev, 0);
            CloseAllOpenPipes();
            Thread.Sleep(350);
            _acceptPaused = false;
        }

        public void PauseService()
        {
            _acceptPaused = true;
            CloseAllOpenPipes();
        }
        public void ResumeService() { _acceptPaused = false; }
        public void CloseHotkeyStream()
        {
            lock (_gate) foreach (var queue in _hotkeySubscribers) queue.CompleteAdding();
        }

        private void CloseAllOpenPipes()
        {
            lock (_gate)
            {
                if (_pendingAcceptPipe != null)
                {
                    try { _pendingAcceptPipe.Dispose(); } catch { }
                    _pendingAcceptPipe = null;
                }
                foreach (BlockingCollection<string> q in _statusSubscribers)
                {
                    try { q.CompleteAdding(); } catch { }
                }
                foreach (BlockingCollection<string> q in _hotkeySubscribers)
                {
                    try { q.CompleteAdding(); } catch { }
                }
                _statusSubscribers.Clear();
                _hotkeySubscribers.Clear();
                foreach (NamedPipeServerStream p in _openPipes)
                {
                    try { p.Dispose(); } catch { }
                }
                _openPipes.Clear();
            }
        }

        private void EnqueueToSubscribers(List<BlockingCollection<string>> list, string line)
        {
            lock (_gate)
            {
                foreach (BlockingCollection<string> q in list)
                {
                    try { q.TryAdd(line); } catch { }
                }
            }
        }

        private void AcceptLoop()
        {
            while (!_stopping)
            {
                if (_acceptPaused)
                {
                    Thread.Sleep(40);
                    continue;
                }
                try
                {
                    // Match ControlService.cs: PipeOptions.None on server side.
                    var pipe = new NamedPipeServerStream(_pipeName, PipeDirection.InOut, 32, PipeTransmissionMode.Byte, PipeOptions.None);
                    lock (_gate)
                    {
                        if (_stopping || _acceptPaused)
                        {
                            pipe.Dispose();
                            continue;
                        }
                        _pendingAcceptPipe = pipe;
                    }
                    pipe.WaitForConnection();
                    lock (_gate)
                    {
                        _pendingAcceptPipe = null;
                        _openPipes.Add(pipe);
                    }
                    ThreadPool.QueueUserWorkItem(delegate { HandleClient(pipe); });
                }
                catch
                {
                    Thread.Sleep(40);
                }
            }
        }

        private void HandleClient(NamedPipeServerStream pipe)
        {
            try
            {
                using (pipe)
                using (var writer = new StreamWriter(pipe, IpcProtocol.Utf8NoBom, 1024, true))
                {
                    writer.AutoFlush = true;
                    writer.NewLine = "\n";

                    bool checkedSnapshot = false;
                    while (!_stopping && pipe.IsConnected)
                    {
                        var bytes = new List<byte>();
                        int b;
                        while ((b = pipe.ReadByte()) >= 0 && b != 10 && bytes.Count <= 4096)
                        {
                            bytes.Add((byte)b);
                        }
                        if (b < 0 || bytes.Count > 4096)
                        {
                            return;
                        }
                        string line = IpcProtocol.Utf8NoBom.GetString(bytes.ToArray());
                        var req = _json.Deserialize<Dictionary<string, object>>(line);
                        string id = req["requestId"] as string;
                        string method = req["method"] as string;

                        if (method.StartsWith("set", StringComparison.Ordinal) && !checkedSnapshot)
                            Interlocked.Increment(ref MissingPreflight);
                        checkedSnapshot = method == "getSnapshot" && !FailSnapshot;
                        if (method == "getCapabilities")
                        {
                            Interlocked.Increment(ref _capabilityRequests);
                            writer.WriteLine(_json.Serialize(new
                            {
                                v = 1,
                                requestId = id,
                                result = new
                                {
                                    mode = new { readable = true, writable = true, values = new string[] { "balanced", "performance" }, reason = (string)null },
                                    ac = new { readable = true, writable = false, values = new string[0], reason = (string)null },
                                    batteryPercent = new { readable = true, writable = false, values = new string[0], reason = (string)null },
                                    charging = new { readable = true, writable = false, values = new string[0], reason = (string)null },
                                    packageW = new { readable = true, writable = false, values = new string[0], reason = (string)null },
                                    cpuMHz = new { readable = true, writable = false, values = new string[0], reason = (string)null },
                                    policy = new { readable = true, writable = true },
                                    dailySmooth = new { readable = true, writable = true },
                                    hotkeys = new { readable = true, writable = false, values = new string[0], reason = (string)null }
                                }
                            }));
                        }
                        else if (method == "getSnapshot")
                        {
                            Interlocked.Increment(ref _snapshotRequests);
                            if (FailSnapshot) writer.WriteLine(_json.Serialize(new { v = 1, requestId = id, error = new { code = "Timeout", message = "snapshot unavailable" } }));
                            else writer.WriteLine(_json.Serialize(new { v = 1, requestId = id, result = BuildSnapshotObject() }));
                        }
                        else if (method == "setPerformanceMode")
                        {
                            Interlocked.Increment(ref _writeAttempts);
                            if (DropNextWriteConnection)
                            {
                                DropNextWriteConnection = false;
                                return;
                            }
                            string target = req["mode"] as string;
                            string errCode = NextWriteErrorCode;
                            if (!string.IsNullOrEmpty(errCode))
                            {
                                NextWriteErrorCode = null;
                                writer.WriteLine(_json.Serialize(new
                                {
                                    v = 1,
                                    requestId = id,
                                    error = new { code = errCode, message = "Simulated " + errCode }
                                }));
                            }
                            else
                            {
                                _mode = target;
                                Interlocked.Increment(ref _statusRev);
                                writer.WriteLine(_json.Serialize(new { v = 1, requestId = id, result = new { mode = _mode } }));
                                BroadcastSnapshot();
                            }
                        }
                        else if (method == "setPerformancePolicy" || method == "setDailySmooth")
                        {
                            Interlocked.Increment(ref ExtensionWrites);
                            if (FailAfterExtension) { FailSnapshot = true; FailAfterExtension = false; }
                            string err = NextWriteErrorCode; NextWriteErrorCode = null;
                            if (err != null) writer.WriteLine(_json.Serialize(new { v = 1, requestId = id, error = new { code = err, message = err } }));
                            else if (method == "setPerformancePolicy")
                            {
                                _policy = (string)req["policy"];
                                _batteryPolicy = (bool)req["smartOnBattery"];
                                writer.WriteLine(_json.Serialize(new { v = 1, requestId = id, result = new { policy = _policy, smartOnBattery = _batteryPolicy, mode = _mode } }));
                            }
                            else
                            {
                                _dailySmooth = (bool)req["enabled"];
                                writer.WriteLine(_json.Serialize(new { v = 1, requestId = id, result = new { dailySmooth = _dailySmooth } }));
                            }
                        }
                        else if (method == "subscribeStatus")
                        {
                            using (var queue = new BlockingCollection<string>(32))
                            {
                                lock (_gate) { _statusSubscribers.Add(queue); }
                                Interlocked.Increment(ref _statusSubscriptionsOpened);
                                try
                                {
                                    writer.WriteLine(_json.Serialize(new { v = 1, requestId = id, result = new { subscribed = true } }));
                                    BroadcastSnapshot();
                                    while (!_stopping && pipe.IsConnected && !queue.IsCompleted)
                                    {
                                        string msg;
                                        if (queue.TryTake(out msg, 300))
                                        {
                                            writer.WriteLine(msg);
                                        }
                                    }
                                }
                                finally
                                {
                                    lock (_gate) { _statusSubscribers.Remove(queue); }
                                }
                            }
                            return;
                        }
                        else if (method == "subscribeHotkey")
                        {
                            if (RejectHotkeySubscription)
                            {
                                writer.WriteLine(_json.Serialize(new { v = 1, requestId = id, error = new { code = "CapabilityUnavailable", message = "No source" } }));
                                Interlocked.Increment(ref _rejectedHotkeys);
                                return;
                            }
                            using (var queue = new BlockingCollection<string>(32))
                            {
                                lock (_gate) { _hotkeySubscribers.Add(queue); }
                                Interlocked.Increment(ref _hotkeySubscriptionsOpened);
                                try
                                {
                                    writer.WriteLine(_json.Serialize(new { v = 1, requestId = id, result = new { subscribed = true } }));
                                    while (!_stopping && pipe.IsConnected && !queue.IsCompleted)
                                    {
                                        string msg;
                                        if (queue.TryTake(out msg, 300))
                                        {
                                            writer.WriteLine(msg);
                                        }
                                    }
                                }
                                finally
                                {
                                    lock (_gate) { _hotkeySubscribers.Remove(queue); }
                                }
                            }
                            return;
                        }
                    }
                }
            }
            catch
            {
            }
        }

        private object BuildSnapshotObject()
        {
            return new
            {
                serviceVersion = "0.3.1-mock",
                instanceId = InstanceId,
                deviceGeneration = 1,
                revision = Interlocked.Read(ref _statusRev),
                timestamp = DateTime.UtcNow.ToString("o"),
                model = "WUJIE Series",
                mode = _mode,
                modeError = (string)null,
                policy = _policy,
                smartOnBattery = _batteryPolicy,
                dailySmooth = _dailySmooth,
                ac = true,
                batteryPercent = 85,
                charging = false,
                packageW = _mode == "performance" ? 29.8 : 17.0,
                cpuMHz = _mode == "performance" ? 1980 : 1300
            };
        }

        public long BroadcastSnapshot()
        {
            long rev = Interlocked.Increment(ref _statusRev);
            string line = _json.Serialize(new
            {
                v = 1,
                @event = "status",
                instanceId = InstanceId,
                revision = rev,
                data = BuildSnapshotObject()
            });
            EnqueueToSubscribers(_statusSubscribers, line);
            return rev;
        }

        public void Dispose()
        {
            _stopping = true;
            CloseAllOpenPipes();
        }
    }
}
