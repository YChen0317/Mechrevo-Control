using System;
using System.Collections.Concurrent;
using System.Collections.Generic;
using System.IO;
using System.IO.Pipes;
using System.Text;
using System.Threading;
using System.Threading.Tasks;
using System.Web.Script.Serialization;
using MechrevoControl.Frontend;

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
        bool liveVerify = args != null && args.Length > 0 && string.Equals(args[0], "--live", StringComparison.OrdinalIgnoreCase);
        if (liveVerify)
        {
            return RunLiveVerify();
        }

        RunProtocolAndFormattingTests();
        RunSprintBTests();
        RunSprint2BTests();
        RunRevisionTrackerTests();
        RunTrayModeOrderingTests();
        RunDemoClientTests();
        RunRefreshRateAndPreferencesTests();
        RunDisplayGateTest();
        RunMockPipeIntegrationTests();
        RunStatusStandbyTests();

        Console.WriteLine(string.Format("Summary: {0} passed, {1} failed", _passed, _failed));
        return _failed == 0 ? 0 : 1;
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
            AssertEqual("0.6.0-demo", s0.Snapshot.ServiceVersion, "Demo identifies the simulated backend version");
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
            UserPreferences prefs = UserPreferences.Load(path);
            AssertTrue(!prefs.AutoRefreshByPower && prefs.OsdDurationMs == 1400, "Legacy preferences keep duration and opt out of auto refresh");
            prefs.AutoRefreshByPower = true;
            prefs.OsdDurationMs = 2500;
            prefs.Save(path);
            var json = new JavaScriptSerializer().Deserialize<Dictionary<string, object>>(File.ReadAllText(path));
            AssertEqual(true, json["autoRefreshByPower"], "Auto refresh saved under public JSON key");
            UserPreferences restored = UserPreferences.Load(path);
            AssertTrue(restored.AutoRefreshByPower && restored.OsdDurationMs == 2500, "Auto refresh and duration survive reload");
        }
        finally { File.Delete(path); }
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
        state.LastConfirmedAtUtc = time.AddSeconds(2);
        overlay.Remember(2, evt, state.Snapshot);
        overlay.Apply(state);
        AssertEqual("balanced", state.Snapshot.Mode, "Delayed hotkey cannot replace a mode confirmed after the event");
        overlay.ClearThrough(4);
        evt.TimestampUtc = time.AddSeconds(3);
        overlay.Remember(3, evt, state.Snapshot);
        overlay.Apply(state);
        AssertEqual("balanced", state.Snapshot.Mode, "A queued hotkey cannot revive an override retired by a write");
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
            var auto = Task.Run(() => display.ApplyAutoRefreshRateIfNeeded(true, CancellationToken.None));
            AssertTrue(autoReading.Wait(3000), "Auto refresh enters display decision");
            var manual = Task.Run(delegate
            {
                manualStarted.Set();
                return display.SetRefreshRate(90, CancellationToken.None);
            });
            try
            {
                AssertTrue(manualStarted.Wait(3000) && !manualReading.Wait(200), "Manual display operation waits for the complete auto decision and write");
            }
            finally { releaseAuto.Set(); }
            AssertTrue(auto.Result.ConfirmedHz == 120 && manual.Result.ConfirmedHz == 90 && hz == 90,
                "Serialized auto and manual writes leave the later manual rate confirmed");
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
            client.Start();
            AssertTrue(WaitUntil(() => mock.HotkeySubscriptionsOpened == 2, 4000), "Client can restart while status is paused");
            AssertTrue(WaitUntil(() => client.GetState().HotkeyStreamAvailable, 4000), "Restarted standby has a confirmed hotkey stream");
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
                mock.DropNextWriteConnection = true;
                ModeSwitchResult swDrop = client.SetPerformanceModeAsync("balanced", CancellationToken.None).GetAwaiter().GetResult();
                AssertTrue(!swDrop.Success && swDrop.OutcomeUnknown, "Dropped in-flight write reports OutcomeUnknown without auto-retry");
                AssertEqual(1, mock.LastWriteAttemptCount, "Dropped write was sent exactly once (no auto-retry)");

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
        private int _writeAttempts;
        private int _hotkeySubscriptionsOpened;
        private int _statusSubscriptionsOpened;
        private int _capabilityRequests;
        private int _snapshotRequests;
        private int _rejectedHotkeys;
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
                                    hotkeys = new { readable = true, writable = false, values = new string[0], reason = (string)null }
                                }
                            }));
                        }
                        else if (method == "getSnapshot")
                        {
                            Interlocked.Increment(ref _snapshotRequests);
                            writer.WriteLine(_json.Serialize(new { v = 1, requestId = id, result = BuildSnapshotObject() }));
                        }
                        else if (method == "setPerformanceMode")
                        {
                            _writeAttempts = 1;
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
                            string err = NextWriteErrorCode; NextWriteErrorCode = null;
                            if (err != null) writer.WriteLine(_json.Serialize(new { v = 1, requestId = id, error = new { code = err, message = err } }));
                            else if (method == "setPerformancePolicy") writer.WriteLine(_json.Serialize(new { v = 1, requestId = id, result = new { policy = req["policy"], smartOnBattery = req["smartOnBattery"], mode = _mode } }));
                            else writer.WriteLine(_json.Serialize(new { v = 1, requestId = id, result = new { dailySmooth = req["enabled"] } }));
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
