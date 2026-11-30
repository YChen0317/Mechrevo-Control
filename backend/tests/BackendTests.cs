using System;
using System.Web.Script.Serialization;

internal static class BackendTests
{
    static int count;
    static void Check(bool condition, string name) { count++; if(!condition) throw new Exception(name); Console.WriteLine("PASS " + name); }
    static void Main() {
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
}
