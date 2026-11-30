using System;
using System.Diagnostics;
using System.IO;
using System.Text;
using System.Web.Script.Serialization;

internal static class BackendTests
{
    static int count;
    static void Check(bool condition, string name) { count++; if(!condition) throw new Exception(name); Console.WriteLine("PASS " + name); }
    static void Main() {
        Check(System.Runtime.InteropServices.Marshal.SizeOf(typeof(ProcessorPowerInfo)) == 24, "processor power information layout");
        Check(SensorMath.AverageCurrentMhz(null) == null && SensorMath.AverageCurrentMhz(new ProcessorPowerInfo[0]) == null, "clock rejects missing rows");
        Check(SensorMath.AverageCurrentMhz(new ProcessorPowerInfo[2]) == 0, "clock preserves all-zero valid records");
        Check(SensorMath.AverageCurrentMhz(new ProcessorPowerInfo[] { new ProcessorPowerInfo { CurrentMhz = 1000 }, new ProcessorPowerInfo { CurrentMhz = 0 }, new ProcessorPowerInfo { CurrentMhz = 2001 } }) == 1000, "clock includes zero MHz cores in the average");
        Check(SensorMath.AverageCurrentMhz(new ProcessorPowerInfo[] { new ProcessorPowerInfo { CurrentMhz = 1001 }, new ProcessorPowerInfo { CurrentMhz = 2002 } }) == 1502, "clock midpoint rounds to even");
        Check(SensorMath.NextSampleIntervalMs(0, "manual") == 20000, "idle manual sampling interval");
        Check(SensorMath.NextSampleIntervalMs(1, "manual") == 2000 && SensorMath.NextSampleIntervalMs(3, "manual") == 2000, "subscribed sampling interval");
        Check(SensorMath.NextSampleIntervalMs(0, "smart") == 2000 && SensorMath.NextSampleIntervalMs(1, "smart") == 2000, "smart sampling interval");
        long now = 0;
        var cache = new AvailabilityCache(() => now); int probes = 0; string reason;
        string scheme = "A";
        Func<string> current = () => scheme;
        Action<string> success = delegate { probes++; };
        Action<string> fail = delegate { probes++; throw new InvalidOperationException("unavailable"); };
        Check(!cache.Get(1, false, current, fail, out reason) && reason == "unavailable" && probes == 1, "availability caches failure reason");
        now = 15L * Stopwatch.Frequency - 1;
        Check(!cache.Get(1, false, current, success, out reason) && reason == "unavailable" && probes == 1, "availability reuses failure before TTL");
        now++;
        Check(cache.Get(1, false, current, success, out reason) && reason == null && probes == 2, "transient availability failure recovers after 15 seconds");
        Check(cache.Get(2, false, current, success, out reason) && probes == 3, "availability refreshes on generation");
        Check(cache.Get(2, false, current, fail, out reason) && probes == 3, "availability reuses success");
        Check(!cache.Get(2, true, current, fail, out reason) && probes == 4, "availability refreshes on backup change");
        scheme = "B";
        Check(cache.Get(2, true, current, success, out reason) && probes == 5, "scheme change bypasses cached failure");
        Check(!cache.Get(3, false, () => { throw new InvalidOperationException("no scheme"); }, success, out reason) &&
            !cache.Get(3, false, current, success, out reason) && reason == "no scheme", "failed scheme lookup has its own retry deadline");
        now += 15L * Stopwatch.Frequency;
        Check(cache.Get(3, false, current, success, out reason) && probes == 6, "failed scheme lookup recovers");
        CheckTimedStreak("balanced", 5, "performance", 80, 20);
        CheckTimedStreak("performance", 12, "balanced", 0, 0);
        CheckLiveStatus();
        CheckSmartPowerTransition();
        CheckCounters();
        var e = new SmartPolicyEngine();
        for(int i = 0; i < 4; i++) Check(e.Sample("balanced", true, false, 55, 0) == null, "ramp waits " + i);
        Check(e.Sample("balanced", true, false, 55, 0) == "performance", "ramp threshold");
        e.Success();
        for(int i = 0; i < 11; i++) Check(e.Sample("performance", true, false, 25, 9) == null, "cool waits " + i);
        Check(e.Sample("performance", true, false, 25, 9) == "balanced", "cool threshold");
        e.Reset();
        for(int i = 0; i < 20; i++) Check(e.Sample("performance", true, false, null, null) == null, "missing telemetry cannot cool " + i);
        for(int i = 0; i < 11; i++) e.Sample("performance", true, false, 0, 0);
        e.Sample("performance", true, false, null, null);
        Check(e.Sample("performance", true, false, 0, 0) == null, "missing telemetry resets cool streak");
        e.Reset();
        for(int i = 0; i < 2; i++) Check(e.Sample("performance", false, false, null, null) == null, "battery without telemetry waits");
        Check(e.Sample("performance", false, false, null, null) == "balanced", "battery without telemetry cools safely");
        e.Reset();
        for(int i = 0; i < 2; i++) Check(e.Sample("performance", false, false, 100, 30) == null, "battery waits " + i);
        Check(e.Sample("performance", false, false, 100, 30) == "balanced", "battery threshold");
        e.Reset(); for(int i = 0; i < 4; i++) e.Sample("balanced", true, false, 100, 30);
        e.Reset(); Check(e.Sample("balanced", true, false, 100, 30) == null, "manual reset");
        Check(!e.Failure() && !e.Failure() && e.Failure(), "failure breaker");
        Check(SensorMath.Word(0x123456780000UL) == 0x5678 && SensorMath.Byte(0x123456780000UL) == 0x78, "WMI decoding");
        Check(SensorMath.BatteryRate(true, false, 1234, 0) == 1.234 && SensorMath.BatteryRate(false, true, 0, 2500) == -2.5 && SensorMath.BatteryRate(false, false, 0, 0) == 0, "battery sign and idle");
        Check(SensorMath.BatteryHealth(0, 100) == null && SensorMath.BatteryHealth(null, 100) == null, "health rejects missing or zero design");
        Check(SensorMath.BatteryHealth(3000, 2500) == 83.3 && SensorMath.BatteryHealth(100, 0) == 0, "health rounding and zero full");
        Check(SensorMath.Byte(0x5a320000UL) == 0x32 && SensorMath.HighByte(0x5a320000UL) == 0x5a && SensorMath.Byte(0x770000UL) == 0x77, "MICP MXCP and EBCM bytes");
        Check(SensorMath.Touchpad(new byte[]{0, 0}) == false && SensorMath.Touchpad(new byte[]{0, 1}) == true, "GTPS boolean states");
        Check(SensorMath.Touchpad(new byte[]{0, 2}) == null && SensorMath.Touchpad(new byte[]{1, 1}) == null && SensorMath.Touchpad(new byte[]{0}) == null && SensorMath.Touchpad(null) == null, "GTPS invalid responses");
        Check(SensorMath.FnLock(new byte[]{0, 0}) == 0 && SensorMath.FnLock(new byte[]{0, 255}) == 255, "GFLS raw values");
        Check(SensorMath.FnLock(new byte[]{1, 1}) == null && SensorMath.FnLock(new byte[]{0}) == null && SensorMath.FnLock(null) == null, "GFLS invalid responses");
        var json = new JavaScriptSerializer();
        var backup = new DailyBackup {scheme = "abc", setting = "PERFEPP", ac = 0, dc = 42};
        var copy = json.Deserialize<DailyBackup>(json.Serialize(backup));
        Check(copy.scheme == backup.scheme && copy.setting == backup.setting && copy.ac == 0 && copy.dc == 42, "backup JSON roundtrip");
        string settingOutput = "      Min: 0x00000000\r\n      Max: 0x00000064\r\n      Step: 0x00000001\r\n    AC: 0x00000019\r\n    DC: 0x00000050\r\n";
        DailyBackup parsed = DailySmooth.ParsePowerSetting(settingOutput, "scheme", "PERFEPP");
        Check(parsed.ac == 25 && parsed.dc == 80, "power setting parses both indices");
        bool missingIndex = false; try { DailySmooth.ParsePowerSetting(settingOutput.Replace("    AC: 0x00000019\r\n", ""), "scheme", "PERFEPP"); } catch(InvalidOperationException) { missingIndex = true; }
        Check(missingIndex, "power setting rejects missing AC index");
        var valid = new DailyBackup { scheme = Guid.NewGuid().ToString(), setting = "PERFEPP", ac = 0, dc = 25 };
        Check(DailySmooth.ParseBackup(json.Serialize(valid)).dc == 25, "validated backup accepts zero");
        bool invalid = false; try { DailySmooth.ParseBackup("{\"scheme\":\"bad\",\"setting\":\"PERFEPP\",\"ac\":0}"); } catch(Exception) { invalid = true; }
        Check(invalid, "invalid backup rejected");
        Console.WriteLine("Passed " + count + " / " + count);
    }

    static void CheckTimedStreak(string mode, int required, string target, double cpu, double watts) {
        long? last = null;
        long interval = Stopwatch.Frequency * 18 / 10;
        var engine = new SmartPolicyEngine();
        for(int i = 0; i < required; i++) {
            long now = i * interval;
            Check(SensorMath.TakeSmartStep(ref last, now) &&
                engine.Sample(mode, true, false, cpu, watts) == (i + 1 == required ? target : null),
                mode + " timed step " + (i + 1));
            Check(!SensorMath.TakeSmartStep(ref last, now) && !SensorMath.TakeSmartStep(ref last, now + interval - 1),
                mode + " early wake does not count or move deadline " + (i + 1));
        }
    }

    static void CheckSmartPowerTransition() {
        string mode = "balanced", error = null;
        int writes = 0, reads = 0;
        Action<string> write = target => writes++;
        Func<string> read = () => { reads++; return "performance"; };
        Check(!ControlService.ApplySmartMode(-1, "performance", write, read, ref mode, ref error) && writes == 0,
            "old generation cannot issue a smart firmware write");
        Check(ControlService.ApplySmartMode(0, "performance", write, read, ref mode, ref error) &&
            mode == "performance" && writes == 1 && reads == 1, "smart mode requires a same-generation readback");
        Func<string> interrupted = () => {
            ControlService.InvalidateHardware(true);
            ControlService.InvalidateHardware(false);
            return "balanced";
        };
        Check(!ControlService.ApplySmartMode(0, "balanced", write, interrupted, ref mode, ref error) &&
            writes == 2 && mode == null && error.Contains("interrupted"), "resume during readback discards the entire smart sample");
        Action<string> suspend = target => { writes++; ControlService.InvalidateHardware(true); };
        Check(!ControlService.ApplySmartMode(2, "balanced", suspend, read, ref mode, ref error) &&
            writes == 3 && reads == 1, "suspend after a smart write skips readback and does not retry");
        Check(!ControlService.ApplySmartMode(3, "performance", write, read, ref mode, ref error) && writes == 3,
            "suspended generation cannot issue a smart firmware write");
        ControlService.InvalidateHardware(false);
    }

    sealed class FakePdh : PdhApi {
        internal int Opens, Collects, Closes, PackageAdds, TempAdds, UtilityAdds, TimeAdds, UtilityRemovals;
        internal bool MissingUtility;
        internal override IntPtr OpenQuery() { Opens++; return new IntPtr(10); }
        internal override IntPtr AddCounter(IntPtr query, string path) {
            if(path.EndsWith("Utility")) { UtilityAdds++; return MissingUtility ? IntPtr.Zero : new IntPtr(1); }
            if(path.EndsWith("Time")) { TimeAdds++; return new IntPtr(2); }
            if(path.EndsWith("Power")) return ++PackageAdds == 1 ? IntPtr.Zero : new IntPtr(3);
            if(path.EndsWith("Temperature")) { TempAdds++; return new IntPtr(4); }
            throw new Exception(path);
        }
        internal override bool CollectQuery(IntPtr query) { Collects++; return true; }
        internal override double? FormattedValue(IntPtr counter) {
            switch(counter.ToInt32()) {
                case 1: return null; // Attached, but PDH returned an invalid formatted value.
                case 2: return 0;
                case 3: return 17000;
                case 4: return 3000;
                default: throw new Exception("Unknown counter");
            }
        }
        internal override void RemoveCounter(IntPtr counter) {
            if(counter.ToInt32() != 1) throw new Exception("Removed a healthy counter");
            UtilityRemovals++;
        }
        internal override void CloseQuery(IntPtr query) { Closes++; }
    }

    static void CheckCounters() {
        foreach(bool missing in new[] {true, false}) {
            var pdh = new FakePdh { MissingUtility = missing };
            using(var counters = new TelemetryCounters(pdh)) {
                double? watts = null, cpu = null, temp = null;
                for(int i = 0; i < 4; i++) counters.Read(out watts, out cpu, out temp);
                Check(watts == 17 && temp == 26.9 && pdh.PackageAdds == 2 && pdh.TempAdds == 1,
                    "independent counter attachment recovers with utility missing=" + missing);
                Check(cpu == 0 && pdh.UtilityAdds == 1 && pdh.TimeAdds == 1 && pdh.UtilityRemovals == (missing ? 0 : 1),
                    "processor time fallback preserves zero after utility " + (missing ? "add failure" : "format failure"));
                Check(pdh.Opens == 1 && pdh.Collects == 4, "four ticks share one query with utility missing=" + missing);
            }
            Check(pdh.Closes == 1, "counter query closes once with utility missing=" + missing);
        }
    }

    static string Status(int revision, string timestamp, string mode, int generation) {
        var data = new {instanceId = "service", revision, timestamp, mode, deviceGeneration = generation};
        return new JavaScriptSerializer().Serialize(new {v = 1, @event = "status", instanceId = "service", revision, data}) + "\n";
    }
    static void CheckLiveStatus() {
        string first = Status(6, "2026-01-01T00:00:00Z", "balanced", 0);
        string duplicateSample = Status(7, "2026-01-01T00:00:00Z", "balanced", 0);
        string live = Status(8, "2026-01-01T00:00:02Z", "performance", 0);
        using(var reader = new StreamReader(new MemoryStream(Encoding.UTF8.GetBytes(first + duplicateSample + live))))
            Check((string)ControlService.ReadFreshStatus(reader, new StringBuilder())["mode"] == "performance", "switch restore target ignores cached and state-only events");
        foreach(string events in new[] {first, first + Status(9, "2026-01-01T00:00:04Z", "balanced", 1)}) {
            bool failed = false;
            using(var reader = new StreamReader(new MemoryStream(Encoding.UTF8.GetBytes(events)))) {
                try { ControlService.ReadFreshStatus(reader, new StringBuilder()); } catch(IOException) { failed = true; }
            }
            Check(failed, "live mode check aborts on EOF or power transition");
        }
    }
}
