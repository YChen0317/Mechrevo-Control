using System;
using System.Collections.Generic;
using System.Collections.Concurrent;
using System.Diagnostics;
using System.IO;
using System.IO.Pipes;
using System.Management;
using System.Runtime.InteropServices;
using Microsoft.Management.Infrastructure;
using System.Security.AccessControl;
using System.Security.Principal;
using System.ServiceProcess;
using System.Text;
using System.Threading;
using System.Web.Script.Serialization;
using System.Windows.Forms;

internal sealed class ControlService : ServiceBase
{
    const string Pipe = "Mechrevo.Control.v1";
    static readonly Encoding Utf8 = new UTF8Encoding(false, true);
    static readonly string Instance = Guid.NewGuid().ToString();
    const string Version = "0.6.0";
    const string VerifiedBios = "WUJIE14Max_Dove4_LNL326_MC_OLED_Rev05";
    static readonly object DeviceGate = new object();
    static readonly object CimGate = new object();
    static readonly AutoResetEvent SampleWake = new AutoResetEvent(false);
    static volatile int deviceGeneration;
    static volatile bool hardwareSuspended;
    static int activeStatusSubscribers;
    static CimSession _cimSession;
    static Microsoft.Management.Infrastructure.Options.CimOperationOptions _cimOptions;
    static int _cimGeneration = -1;

    static void DisposeCim() {
        if(_cimSession != null) { try { _cimSession.Dispose(); } catch(Exception) { } _cimSession = null; }
        if(_cimOptions != null) { _cimOptions.Dispose(); _cimOptions = null; }
        _cimGeneration = -1;
    }
    static CimSession GetCimSession() {
        if(stopping) throw new OperationCanceledException("Service stopping.");
        if(_cimSession == null || _cimGeneration != deviceGeneration) {
            DisposeCim();
            int generation = deviceGeneration;
            _cimOptions = new Microsoft.Management.Infrastructure.Options.CimOperationOptions { Timeout = TimeSpan.FromSeconds(3) };
            _cimSession = CimSession.Create(null);
            _cimGeneration = generation;
        }
        return _cimSession;
    }

    internal static void InvalidateHardware(bool suspended) {
        lock(Gate) {
            hardwareSuspended = suspended;
            deviceGeneration++;
            snapshot = null;
            touchpadState = null; keyboardState = null; touchpadEventRevision++;
            hotkeysReady = false; activeHotkeyWatcher = null;
            Monitor.PulseAll(Gate);
        }
        SampleWake.Set();
    }
    static volatile bool verifiedBios;
    static volatile bool biosChecked;
    static string policy = "manual";
    static bool smartOnBattery;
    static string policyError;
    static readonly SmartPolicyEngine Smart = new SmartPolicyEngine();
    static readonly DailySmooth Daily = new DailySmooth();
    static readonly object HotkeyGate = new object();
    static readonly List<BlockingCollection<HotkeyNotice>> HotkeyClients = new List<BlockingCollection<HotkeyNotice>>();
    static volatile bool hotkeysReady;
    static long hotkeyRevision;
    static bool? touchpadState;
    static string keyboardState;
    static object activeHotkeyWatcher;
    static long touchpadEventRevision;

    sealed class HotkeyNotice {
        public long Revision;
        public int Generation;
        public object Data;
    }

    static void OnFirmwareEvent(int generation, object watcherToken, EventArrivedEventArgs evt) {
        uint code;
        using(var row = evt.NewEvent) {
            try { code = Convert.ToUInt32(row["Force"]); }
            catch(ManagementException) { return; }
            catch(InvalidCastException) { return; }
            catch(OverflowException) { return; }
        }
        string action, state;
        switch(code) {
            case 0x20: action = "keyboardBacklight"; state = "off"; break;
            case 0x21: action = "keyboardBacklight"; state = "low"; break;
            case 0x22: action = "keyboardBacklight"; state = "high"; break;
            case 0x30: action = "touchpad"; state = "off"; break;
            case 0x31: action = "touchpad"; state = "on"; break;
            case 0x41: action = "performanceMode"; state = "balanced"; break;
            case 0x42: action = "performanceMode"; state = "performance"; break;
            case 0x50: action = "fnLock"; state = "off"; break;
            case 0x51: action = "fnLock"; state = "on"; break;
            case 0xA1: action = "microphoneMute"; state = null; break;
            case 0xA2: action = "refreshRate"; state = null; break;
            default: return;
        }
        lock(Gate) {
            if(hardwareSuspended || generation != deviceGeneration || watcherToken != activeHotkeyWatcher) return;
            if(code == 0x30 || code == 0x31) { touchpadState = code == 0x31; touchpadEventRevision++; }
            if(code >= 0x20 && code <= 0x22) keyboardState = state;
            if(snapshot != null && (code == 0x30 || code == 0x31 || (code >= 0x20 && code <= 0x22))) {
                snapshot = new Dictionary<string, object>(snapshot);
                snapshot["touchpadEnabled"] = touchpadState;
                snapshot["keyboardBacklight"] = keyboardState;
                snapshot["revision"] = ++revision;
                Monitor.PulseAll(Gate);
            }
            lock(HotkeyGate) {
                long sequence = ++hotkeyRevision;
                var notice = new HotkeyNotice {
                    Revision = sequence,
                    Generation = generation,
                    Data = new {id = Instance + ":" + sequence, timestamp = DateTime.UtcNow.ToString("o"), action, state, code}
                };
                foreach(var client in HotkeyClients) if(!client.IsAddingCompleted && !client.TryAdd(notice)) client.CompleteAdding();
            }
        }
    }

    static void ListenHotkeys() {
        while(!stopping && !verifiedBios) {
            if(biosChecked) return;
            Thread.Sleep(250);
        }
        while(!stopping) {
            if(hardwareSuspended) {
                Thread.Sleep(500);
                continue;
            }
            int generation = deviceGeneration;
            var ended = new object();
            object watcherToken = new object();
            bool wasStopped = false;
            try {
                using(var watcher = new ManagementEventWatcher(@"root\wmi", "SELECT * FROM OemWMIEvent")) {
                    watcher.EventArrived += (_, evt) => OnFirmwareEvent(generation, watcherToken, evt);
                    watcher.Stopped += (_, args) => {
                        lock(ended) {
                            wasStopped = true;
                            lock(Gate) if(activeHotkeyWatcher == watcherToken) { activeHotkeyWatcher = null; hotkeysReady = false; }
                            Monitor.PulseAll(ended);
                        }
                    };
                    lock(Gate) activeHotkeyWatcher = watcherToken;
                    watcher.Start();
                    lock(ended) {
                        lock(Gate) hotkeysReady = !wasStopped && !hardwareSuspended && generation == deviceGeneration;
                        while(!stopping && !hardwareSuspended && generation == deviceGeneration && !wasStopped)
                            Monitor.Wait(ended, 500);
                        lock(Gate) { hotkeysReady = false; if(activeHotkeyWatcher == watcherToken) activeHotkeyWatcher = null; }
                    }
                }
            } catch(Exception ex) {
                hotkeysReady = false;
                System.Diagnostics.Trace.WriteLine(ex);
            }
            lock(Gate) {
                if(activeHotkeyWatcher == watcherToken) activeHotkeyWatcher = null;
                if(generation == deviceGeneration && !hotkeysReady) {
                    keyboardState = null;
                    if(snapshot != null && snapshot["keyboardBacklight"] != null) {
                        snapshot = new Dictionary<string, object>(snapshot);
                        snapshot["keyboardBacklight"] = null;
                        snapshot["revision"] = ++revision;
                        Monitor.PulseAll(Gate);
                    }
                }
            }
            if(!stopping && generation == deviceGeneration) Thread.Sleep(3000);
        }
    }

    static void StreamHotkeys(StreamWriter writer, string requestId) {
        using(var events = new BlockingCollection<HotkeyNotice>(32)) {
            lock(HotkeyGate) HotkeyClients.Add(events);
            try {
                writer.WriteLine(Json(new {v = 1, requestId, result = new {subscribed = true}}));
                while(!stopping) {
                    HotkeyNotice notice;
                    if(events.TryTake(out notice, 8000)) {
                        if(!hardwareSuspended && notice.Generation == deviceGeneration)
                            writer.WriteLine(Json(new {v = 1, @event = "hotkey", instanceId = Instance,
                                revision = notice.Revision, data = notice.Data}));
                    } else {
                        if(events.IsCompleted) return;
                        writer.WriteLine(Json(new {v = 1, @event = "hotkeyHeartbeat", instanceId = Instance,
                            revision = Interlocked.Read(ref hotkeyRevision), data = new {available = hotkeysReady}}));
                        if(!hotkeysReady) return;
                    }
                }
            } finally {
                lock(HotkeyGate) HotkeyClients.Remove(events);
            }
        }
    }

    static readonly object Gate = new object();
    static long revision;
    static Dictionary<string,object> snapshot;
    static volatile bool stopping;
    static NamedPipeServerStream pending;
    static string Json(object obj) { return new JavaScriptSerializer().Serialize(obj); }
    static object Get(Dictionary<string,object> row,string key) {
        object value; return row.TryGetValue(key,out value) ? value : null;
    }
    static ulong InvokeMode(string method, ulong input) {
        return InvokeUInt64Method("EmdAcpi_PowerPlanMode", method, input);
    }
    static ulong InvokeUInt64Method(string cls, string method, ulong input) {
        const string wmiNamespace = "root/wmi";
        lock(CimGate) try {
            var session = GetCimSession();
            var options = _cimOptions;
            foreach(var row in session.QueryInstances(wmiNamespace, "WQL",
                    "SELECT * FROM " + cls + " WHERE Active=TRUE", options)) using(row)
            using(var parameters = new CimMethodParametersCollection()) {
                parameters.Add(CimMethodParameter.Create("Data", input, Microsoft.Management.Infrastructure.CimType.UInt64, CimFlags.In));
                using(var output = session.InvokeMethod(wmiNamespace, row, method, parameters, options)) {
                    if(!Convert.ToBoolean(output.ReturnValue.Value))
                        throw new InvalidOperationException(method + " returned failure.");
                    ulong data = Convert.ToUInt64(output.OutParameters["Data"].Value);
                    if((data & 255) != 0)
                        throw new InvalidOperationException(method + " reported firmware status " + (data & 255));
                    return data;
                }
            }
            throw new InvalidOperationException("No active " + cls + " instance.");
        } catch(Exception) { DisposeCim(); throw; }
    }

    static string ReadMode() {
        ulong data = InvokeMode("GetPowerPlanMode", 0);
        ulong mode = (data >> 16) & 255;
        if(mode == 1) return "balanced";
        if(mode == 2) return "performance";
        throw new InvalidOperationException("Unexpected firmware getter data: " + data);
    }
    static void WriteMode(string target) {
        InvokeMode("SetPowerPlanMode", target == "balanced" ? 1UL : 3UL);
    }

    static bool IsInteractiveClient(NamedPipeServerStream pipe) {
        bool allowed = false;
        try {
            pipe.RunAsClient(() => {
                using(var identity = WindowsIdentity.GetCurrent(true)) {
                    if(identity != null)
                        allowed = new WindowsPrincipal(identity).IsInRole(
                            new SecurityIdentifier(WellKnownSidType.InteractiveSid, null));
                }
            });
        } catch(Exception ex) { System.Diagnostics.Trace.WriteLine(ex); }
        return allowed;
    }

    static void ChangeMode(NamedPipeServerStream pipe, string target, out string error,
            out string message, out object result) {
        error = null;
        message = null;
        result = null;
        if(target != "balanced" && target != "performance") { error = "InvalidRequest"; return; }
        if(!IsInteractiveClient(pipe)) { error = "AccessDenied"; return; }
        if(!verifiedBios) {
            error = "CapabilityUnavailable";
            message = "Firmware writes require the verified Dove4 Rev05 BIOS.";
            return;
        }
        if(!Monitor.TryEnter(DeviceGate, 1000)) { error = "Busy"; return; }
        try {
            int generation;
            lock(Gate) {
                if(snapshot == null || hardwareSuspended) { error = "Busy"; return; }
                generation = deviceGeneration;
            }
            policy = "manual"; policyError = null; Smart.Reset(); SampleWake.Set();
            if(Daily.Active) {
                try { Daily.Set(false); }
                catch(Exception ex) { error = "CapabilityUnavailable"; message = ex.Message; return; }
            }
            string initial;
            try { initial = ReadMode(); }
            catch(Exception ex) { error = "CapabilityUnavailable"; message = ex.Message; return; }
            string setterError = null;
            lock(Gate) {
                if(generation != deviceGeneration || hardwareSuspended || stopping) { error = "Busy"; return; }
                if(initial == target) { SyncSnapshot(initial, true); result = new {mode = initial}; return; }
                try { WriteMode(target); }
                catch(Exception ex) { setterError = ex.Message; }
            }

            string observed = null, readError = null;
            for(int attempt = 0; attempt < 3 && generation == deviceGeneration; attempt++) {
                try {
                    observed = ReadMode();
                    readError = null;
                    if(observed == target) break;
                } catch(Exception ex) { readError = ex.Message; }
                if(attempt < 2) Thread.Sleep(250);
            }
            lock(Gate) {
                if(generation != deviceGeneration) {
                    error = "Timeout";
                    message = "Power transition interrupted the readback. Refresh before requesting another change.";
                    return;
                }
                if(snapshot != null) {
                    snapshot = new Dictionary<string, object>(snapshot);
                    snapshot["mode"] = observed;
                    snapshot["modeError"] = observed == null ? readError : null;
                    snapshot["policy"] = policy;
                    snapshot["dailySmooth"] = Daily.Active;
                    snapshot["revision"] = ++revision;
                    Monitor.PulseAll(Gate);
                }
            }
            if(observed == target) result = new {mode = observed};
            else {
                error = observed == null ? "Timeout" : "ReadbackMismatch";
                message = "Requested " + target + ", read back " + (observed ?? "unknown") + ".";
                if(setterError != null) message += " " + setterError;
                if(readError != null) message += " " + readError;
            }
        } finally { Monitor.Exit(DeviceGate); }
    }

    static object First(string cls,string field) {
        using(var q = new ManagementObjectSearcher("SELECT "+field+" FROM "+cls))
        using(var rows=q.Get()) foreach(ManagementObject row in rows) using(row) return row[field];
        return null;
    }
    static object Try(Func<object> read) { try {return read();} catch(Exception) {return null;} }
    static object BatteryField(string cls, string field) {
        using(var q = new ManagementObjectSearcher(@"root\wmi", "SELECT " + field + " FROM " + cls + " WHERE Active=TRUE"))
        using(var rows = q.Get()) foreach(ManagementObject row in rows) using(row) {
            if(row[field] == null) return null;
            uint value = Convert.ToUInt32(row[field]);
            return value <= int.MaxValue ? (object)(int)value : null;
        }
        return null;
    }
    static byte[] ReadOemCommand(byte command) {
        const string wmiNamespace = "root/wmi";
        lock(CimGate) try {
            var session = GetCimSession();
            var options = _cimOptions;
            foreach(var row in session.QueryInstances(wmiNamespace, "WQL", "SELECT * FROM OemWMIMethod WHERE Active=TRUE", options)) using(row)
            using(var parameters = new CimMethodParametersCollection()) {
                byte[] input = new byte[64]; input[0] = 0x03; input[1] = command;
                parameters.Add(CimMethodParameter.Create("u8Input", input, Microsoft.Management.Infrastructure.CimType.UInt8Array, CimFlags.In));
                using(var output = session.InvokeMethod(wmiNamespace, row, "OemWMIfun", parameters, options)) {
                    if(output == null || output.ReturnValue == null || output.ReturnValue.Value == null || !Convert.ToBoolean(output.ReturnValue.Value)) return null;
                    var result = output.OutParameters["u8Output"];
                    return result == null ? null : result.Value as byte[];
                }
            }
            return null;
        } catch(Exception) { DisposeCim(); throw; }
    }
    static object BatteryRate() {
        using(var q = new ManagementObjectSearcher(@"root\wmi", "SELECT Charging, Discharging, ChargeRate, DischargeRate FROM BatteryStatus WHERE Active=TRUE"))
        using(var rows = q.Get()) foreach(ManagementObject row in rows) using(row) {
            if(row["Charging"] == null || row["Discharging"] == null) return null;
            bool charging = Convert.ToBoolean(row["Charging"]), discharging = Convert.ToBoolean(row["Discharging"]);
            if(charging) {
                if(row["ChargeRate"] == null || Convert.ToUInt32(row["ChargeRate"]) == uint.MaxValue) return null;
                return SensorMath.BatteryRate(true, false, Convert.ToDouble(row["ChargeRate"]), 0);
            }
            if(discharging) {
                if(row["DischargeRate"] == null || Convert.ToUInt32(row["DischargeRate"]) == uint.MaxValue) return null;
                return SensorMath.BatteryRate(false, true, 0, Convert.ToDouble(row["DischargeRate"]));
            }
            return 0.0;
        }
        return null;
    }
    [DllImport("powrprof.dll")]
    static extern int CallNtPowerInformation(int level, IntPtr input, uint inputLength, [In, Out] ProcessorPowerInfo[] output, uint outputLength);
    [DllImport("kernel32.dll")]
    static extern uint GetActiveProcessorCount(ushort group);
    static int? ReadCurrentMhz() {
        int count = Math.Max(1, Environment.ProcessorCount);
        for(int attempt = 0; attempt < 2; attempt++) {
            var rows = new ProcessorPowerInfo[count];
            for(int i = 0; i < count; i++) rows[i].Number = uint.MaxValue;
            uint size = checked((uint)(Marshal.SizeOf(typeof(ProcessorPowerInfo)) * count));
            int status = CallNtPowerInformation(11, IntPtr.Zero, 0, rows, size);
            if(status == 0) {
                int unused = Array.FindIndex(rows, p => p.Number == uint.MaxValue);
                if(unused >= 0) Array.Resize(ref rows, unused);
                return SensorMath.AverageCurrentMhz(rows);
            }
            if(unchecked((uint)status) != 0xC0000023) return null;
            int systemCount = checked((int)GetActiveProcessorCount(ushort.MaxValue));
            if(systemCount <= count) return null;
            count = systemCount;
        }
        return null;
    }
    static void Sample() {
        using(var counters = new TelemetryCounters()) Sample(counters);
    }

    static void Sample(TelemetryCounters counters) {
        object model=Try(()=>First("Win32_ComputerSystem","Model"));
        verifiedBios = string.Equals(Try(()=>First("Win32_BIOS","SMBIOSBIOSVersion")) as string, VerifiedBios, StringComparison.Ordinal);
        biosChecked = true;
        int priorGeneration = -1;
        object design = null, full = null, cycles = null, chargeMin = null, chargeMax = null, chargeMode = null, fnRaw = null;
        long lastSlow = 0;
        long? lastSmartStep = null;
        while(!stopping) {
            if(hardwareSuspended) {
                SampleWake.WaitOne(2000);
                continue;
            }
            int generation = deviceGeneration;
            if(generation != priorGeneration) {
                counters.Dispose();
                lock(DeviceGate) Smart.Reset();
                lastSmartStep = null;
                priorGeneration = generation;
                design = null;
                full = cycles = chargeMin = chargeMax = chargeMode = fnRaw = null;
                lastSlow = 0;
            }
            var power=SystemInformation.PowerStatus;
            var flag=power.BatteryChargeStatus;
            bool battery=flag!=BatteryChargeStatus.Unknown && (flag & BatteryChargeStatus.NoSystemBattery)==0;
            var percent=power.BatteryLifePercent;
            double? packageValue, cpuValue, tempValue;
            counters.Read(out packageValue, out cpuValue, out tempValue);
            object packageW = packageValue;
            object cpuMHz = Try(() => ReadCurrentMhz());
            object cpuPercent = cpuValue;
            object acpiTemp = tempValue;
            object batteryRate = Try(() => BatteryRate());
            lock(DeviceGate) {
                if(stopping) return;
                if(hardwareSuspended || generation != deviceGeneration) continue;
                if(lastSlow == 0 || System.Diagnostics.Stopwatch.GetTimestamp() - lastSlow >= 30L * System.Diagnostics.Stopwatch.Frequency) {
                    lastSlow = System.Diagnostics.Stopwatch.GetTimestamp();
                    if(design == null) design = Try(() => BatteryField("BatteryStaticData", "DesignedCapacity"));
                    full = Try(() => BatteryField("BatteryFullChargedCapacity", "FullChargedCapacity"));
                    cycles = Try(() => BatteryField("BatteryCycleCount", "CycleCount"));
                    object limit = verifiedBios ? Try(() => InvokeUInt64Method("EmdAcpi_BatteryChargeRationing", "GetBatteryChargeRationing", 0UL)) : null;
                    chargeMin = limit == null ? null : (object)SensorMath.Byte((ulong)limit);
                    chargeMax = limit == null ? null : (object)SensorMath.HighByte((ulong)limit);
                    chargeMode = verifiedBios ? Try(() => SensorMath.Byte(InvokeUInt64Method("EmdAcpi_Battery_Charge_Mode", "Get_Battery_Charge_Mode", 0UL))) : null;
                    long observedRevision; lock(Gate) observedRevision = touchpadEventRevision;
                    object touch = verifiedBios ? Try(() => SensorMath.Touchpad(ReadOemCommand(0x07))) : null;
                    fnRaw = verifiedBios ? Try(() => SensorMath.FnLock(ReadOemCommand(0x03))) : null;
                    lock(Gate) if(generation == deviceGeneration && observedRevision == touchpadEventRevision) touchpadState = touch as bool?;
                }
                string mode = null, modeError = null;
                try {mode = ReadMode();} catch(Exception ex) {modeError = ex.Message;}
                object fan1 = verifiedBios ? Try(() => SensorMath.Word(InvokeUInt64Method("EmdAcpi_FanControl", "GetFanSpeed", 1UL))) : null;
                object fan2 = verifiedBios ? Try(() => SensorMath.Word(InvokeUInt64Method("EmdAcpi_FanControl", "GetFanSpeed", 2UL))) : null;
                object ecTemp = verifiedBios ? Try(() => SensorMath.Byte(InvokeUInt64Method("EmdAcpi_ECInformation", "GetCpuTemperature", 0x62UL))) : null;
                object vbus = verifiedBios ? Try(() => SensorMath.Byte(InvokeUInt64Method("EmdAcpi_GetTypeCVBUS", "GetTypeCVbus", 0UL))) : null;
                bool? ac = power.PowerLineStatus == PowerLineStatus.Unknown ? (bool?)null : power.PowerLineStatus == PowerLineStatus.Online;
                if(policy == "smart" && verifiedBios && SensorMath.TakeSmartStep(ref lastSmartStep, Stopwatch.GetTimestamp())) {
                    string target = Smart.Sample(mode, ac, smartOnBattery, cpuPercent as double?, packageW as double?);
                    if(target != null && !ApplySmartMode(generation, target, WriteMode, ReadMode, ref mode, ref modeError)) continue;
                }
                var row=new Dictionary<string,object> {
                    {"serviceVersion",Version},{"instanceId",Instance},{"deviceGeneration",generation},{"model",model},{"mode",mode},{"modeError",policyError ?? modeError},
                    {"ac",power.PowerLineStatus==PowerLineStatus.Unknown ? null : (object)(power.PowerLineStatus==PowerLineStatus.Online)},
                    {"batteryPercent",battery && percent>=0 && percent<=1 ? (object)Math.Round(percent*100) : null},
                    {"charging",battery ? (object)((flag & BatteryChargeStatus.Charging)!=0) : null},
                    {"packageW",packageW},{"cpuMHz",cpuMHz}, {"cpuPercent",cpuPercent}, {"batteryRateW",batteryRate},
                    {"fan1Raw",fan1}, {"fan2Raw",fan2}, {"ecTempRaw",ecTemp}, {"typeCVbusRaw",vbus}, {"acpiTempC",acpiTemp},
                    {"batteryDesignMWh",design}, {"batteryFullMWh",full}, {"batteryCycles",cycles},
                    {"batteryHealthPercent",SensorMath.BatteryHealth(design as int?, full as int?)},
                    {"chargeLimitMin",chargeMin}, {"chargeLimitMax",chargeMax}, {"chargeMode",chargeMode},
                    {"fnLockRaw",fnRaw},
                    {"policy",policy}, {"smartOnBattery",smartOnBattery}, {"dailySmooth",Daily.Active},
                    {"timestamp",DateTime.UtcNow.ToString("o")}
                };
                lock(Gate) {
                    if(!hardwareSuspended && generation == deviceGeneration) {
                        row["revision"] = ++revision;
                        row["touchpadEnabled"] = touchpadState; row["keyboardBacklight"] = keyboardState;
                        snapshot = row;
                        Monitor.PulseAll(Gate);
                    }
                }
            }
            int interval;
            lock(DeviceGate) interval = SensorMath.NextSampleIntervalMs(Interlocked.CompareExchange(ref activeStatusSubscribers, 0, 0), policy);
            SampleWake.WaitOne(interval);
        }
    }
    // False discards all readings collected for an interrupted generation.
    internal static bool ApplySmartMode(int generation, string target, Action<string> write, Func<string> read,
            ref string mode, ref string modeError) {
        bool confirmed = false;
        try {
            lock(Gate) {
                if(stopping || hardwareSuspended || generation != deviceGeneration) return false;
                write(target);
            }
            if(hardwareSuspended || generation != deviceGeneration)
                throw new InvalidOperationException("Power transition interrupted the firmware write.");
            string observed = read();
            lock(Gate) {
                if(hardwareSuspended || generation != deviceGeneration)
                    throw new InvalidOperationException("Power transition interrupted the firmware readback.");
                if(observed == null) throw new InvalidOperationException("Firmware mode readback unavailable.");
                confirmed = true;
                mode = observed;
            }
            if(mode != target) throw new InvalidOperationException("Requested " + target + ", read back " + mode);
            Smart.Success();
        } catch(Exception ex) {
            if(!confirmed) mode = null;
            modeError = ex.Message;
            if(!confirmed || Smart.Failure()) {
                policy = "manual";
                policyError = (!confirmed ? "Smart policy stopped because the write outcome is unknown: " :
                    "Smart policy stopped after three firmware write failures: ") + ex.Message;
            }
        }
        return !hardwareSuspended && generation == deviceGeneration;
    }

    static void SyncSnapshot(string mode, bool updateMode) {
        lock(Gate) if(snapshot != null && !hardwareSuspended) PublishState(mode, updateMode, Daily.Active);
    }
    // Caller holds Gate and has a current snapshot.
    static void PublishState(string mode, bool updateMode, bool dailyActive) {
        snapshot = new Dictionary<string, object>(snapshot);
        if(updateMode) snapshot["mode"] = mode;
        snapshot["policy"] = policy; snapshot["smartOnBattery"] = smartOnBattery;
        snapshot["dailySmooth"] = dailyActive;
        if(updateMode || policyError != null) snapshot["modeError"] = policyError;
        snapshot["revision"] = ++revision;
        Monitor.PulseAll(Gate);
    }
    // DeviceGate serializes this transaction with other policy and mode requests.
    static object SetPolicy(string requested, bool onBattery, out string error) {
        error = null;
        int generation;
        lock(Gate) {
            if(stopping || hardwareSuspended || snapshot == null) { error = "Busy"; return null; }
            generation = deviceGeneration;
        }
        bool disabledDaily = false;
        try {
            string mode = ReadMode();
            if(hardwareSuspended || generation != deviceGeneration) { error = "Busy"; return null; }
            if(Daily.Active) { Daily.Set(false); disabledDaily = true; }
            lock(Gate) {
                if(stopping || hardwareSuspended || generation != deviceGeneration || snapshot == null) {
                    error = "Busy"; return null;
                }
                policy = requested; smartOnBattery = onBattery; policyError = null; Smart.Reset();
                PublishState(mode, true, false);
                disabledDaily = false;
                SampleWake.Set();
                return new {policy, smartOnBattery, mode};
            }
        } catch(Exception) {
            if(hardwareSuspended || generation != deviceGeneration) { error = "Busy"; return null; }
            throw;
        } finally {
            if(disabledDaily) {
                lock(Gate) if(snapshot != null && !hardwareSuspended) PublishState(null, false, false);
                SampleWake.Set();
            }
        }
    }
    static object Cap(object value,bool writable,string[] values,string reason) {
        return new {readable=value!=null,writable,values,reason};
    }
    static object SetDailySmooth(bool enabled, out string error) {
        error = null;
        int version;
        if(!Monitor.TryEnter(DeviceGate, 1000)) { error = "Busy"; return null; }
        try {
            if(!enabled || Daily.Active) return ApplyDailySmooth(enabled, null);
            version = Daily.ChangeVersion;
        } finally { Monitor.Exit(DeviceGate); }

        DailyBackup prepared = Daily.PrepareEnable();
        if(!Monitor.TryEnter(DeviceGate, 1000)) { error = "Busy"; return null; }
        try {
            if(stopping || version != Daily.ChangeVersion || DailySmooth.ActiveScheme() != prepared.scheme) {
                error = "Busy"; return null;
            }
            return ApplyDailySmooth(true, prepared);
        } finally { Monitor.Exit(DeviceGate); }
    }
    static object ApplyDailySmooth(bool enabled, DailyBackup prepared) {
        Daily.Set(enabled, prepared);
        if(enabled) { policy = "manual"; policyError = null; Smart.Reset(); }
        SyncSnapshot(null, false);
        SampleWake.Set();
        return new {dailySmooth = Daily.Active};
    }
    static void Serve(NamedPipeServerStream pipe) {
        using(pipe) try {
            using(var writer=new StreamWriter(pipe,Utf8,1024,true){AutoFlush=true,NewLine="\n"}) {
                while(pipe.IsConnected && !stopping) {
                    var bytes=new List<byte>();
                    int b;
                    while((b=pipe.ReadByte())>=0 && b!=10 && bytes.Count<=4096) bytes.Add((byte)b);
                    if(b<0 || bytes.Count>4096) return;
                    var req=new JavaScriptSerializer().Deserialize<Dictionary<string,object>>(Utf8.GetString(bytes.ToArray()));
                    string id=Get(req,"requestId") as string, method=Get(req,"method") as string;
                    Dictionary<string,object> row;
                    lock(Gate) row=snapshot;
                    string error=null,message=null;
                    object result=null;
                    if(string.IsNullOrEmpty(id)||id.Length>128) error="InvalidRequest";
                    else if(!object.Equals(Get(req,"v"),1)) error="VersionMismatch";
                    else if(method=="setPerformanceMode")
                        ChangeMode(pipe, Get(req,"mode") as string, out error, out message, out result);
                    else if(method=="setDailySmooth") {
                        object enabled = Get(req, "enabled");
                        if(!IsInteractiveClient(pipe)) error = "AccessDenied";
                        else if(!(enabled is bool)) error = "InvalidRequest";
                        else try { result = SetDailySmooth((bool)enabled, out error); }
                        catch(Exception ex) { error = "CapabilityUnavailable"; message = ex.Message; }
                    }
                    else if(method=="setPerformancePolicy") {
                        if(!IsInteractiveClient(pipe)) error = "AccessDenied";
                        else if(!Monitor.TryEnter(DeviceGate, 1000)) error = "Busy";
                        else try {
                            string requested = Get(req, "policy") as string;
                            object batteryOption = Get(req, "smartOnBattery");
                            if((requested != "manual" && requested != "smart") || (batteryOption != null && !(batteryOption is bool))) error = "InvalidRequest";
                            else if(!verifiedBios) { error = "CapabilityUnavailable"; message = "Firmware writes require the verified Dove4 Rev05 BIOS."; }
                            else result = SetPolicy(requested, batteryOption is bool && (bool)batteryOption, out error);
                        } catch(Exception ex) { error = "CapabilityUnavailable"; message = ex.Message; }
                        finally { Monitor.Exit(DeviceGate); }
                    }
                    else if(method=="subscribeHotkey") {
                        if(hotkeysReady) { StreamHotkeys(writer, id); return; }
                        error = "CapabilityUnavailable";
                        message = "OEM hotkey event source is not available.";
                    }
                    else if(row==null) error="Busy";
                    else if(method=="getSnapshot") result=row;
                    else if(method=="getCapabilities") {
                        var caps=new Dictionary<string,object>();
                        foreach(var field in new[]{"mode","ac","batteryPercent","charging","packageW","cpuMHz","cpuPercent","batteryRateW","fan1Raw","fan2Raw","ecTempRaw","acpiTempC","typeCVbusRaw"})
                            caps[field]=Cap(row[field],field=="mode" && verifiedBios && row[field]!=null,
                                field=="mode"?new[]{"balanced","performance"}:new string[0],
                                field=="mode"?(row["modeError"] as string ?? (verifiedBios ? null : "Firmware writes require Dove4 Rev05"))
                                    :row[field]==null?"Reading unavailable":null);
                        foreach(var field in new[]{"batteryDesignMWh","batteryFullMWh","batteryHealthPercent","batteryCycles"})
                            caps[field] = Cap(row[field], false, new string[0], row[field] == null ? "Reading unavailable" : null);
                        caps["chargeLimit"] = Cap(row["chargeLimitMin"] ?? row["chargeLimitMax"] ?? row["chargeMode"], false, new string[0], "Firmware charge-limit writes disabled: WMDA setter lacks zero guard");
                        caps["touchpadEnabled"] = Cap(row["touchpadEnabled"], false, new string[0], "Firmware touchpad writes disabled: persistence unverified");
                        caps["fnLockRaw"] = Cap(row["fnLockRaw"], false, new string[0], "Firmware Fn lock writes disabled: polarity unverified");
                        caps["keyboardBacklight"] = Cap(row["keyboardBacklight"], false, new[]{"off", "low", "high"}, "Read via hotkey events only (GKBT mutates EC)");
                        caps["policy"] = Cap(row["policy"], verifiedBios && row["mode"] != null, new[]{"manual", "smart"}, !verifiedBios ? "Firmware writes require Dove4 Rev05" : row["mode"] == null ? "Mode reading unavailable" : null);
                        string dailyReason;
                        bool dailyWritable = Daily.Available(deviceGeneration, out dailyReason);
                        caps["dailySmooth"] = Cap(row["dailySmooth"], dailyWritable, new string[0], dailyWritable ? null : (dailyReason ?? "Power setting unavailable"));
                        caps["hotkeys"] = new {readable = hotkeysReady, writable = false,
                            values = new string[0], reason = hotkeysReady ? null : "OEM hotkey event source unavailable"};
                        result=caps;
                    }
                    else if(method=="subscribeStatus") result=new {subscribed=true};
                    else error="InvalidRequest";
                    if(error!=null) writer.WriteLine(Json(new {v=1,requestId=id,error=new {code=error,message=message??error}}));
                    else writer.WriteLine(Json(new {v=1,requestId=id,result}));
                    if(method=="subscribeStatus" && error==null) {
                        if(Interlocked.Increment(ref activeStatusSubscribers) == 1) SampleWake.Set();
                        try {
                        long seen=0;
                        while(!stopping) {
                            lock(Gate) {
                                while(!stopping && (snapshot == null || (long)snapshot["revision"] <= seen))
                                    Monitor.Wait(Gate,3000);
                                if(stopping) return;
                                row = snapshot;
                            }
                            seen=(long)row["revision"];
                            writer.WriteLine(Json(new {v=1,@event="status",instanceId=Instance,revision=seen,data=row}));
                        }
                        return;
                        } finally { Interlocked.Decrement(ref activeStatusSubscribers); }
                    }
                }
            }
        } catch(Exception ex) {System.Diagnostics.Trace.WriteLine(ex);}
    }
    static void Listen() {
        var acl=new PipeSecurity();
        acl.AddAccessRule(new PipeAccessRule(new SecurityIdentifier(WellKnownSidType.NetworkSid,null),PipeAccessRights.FullControl,AccessControlType.Deny));
        foreach(var sid in new[]{WellKnownSidType.LocalSystemSid,WellKnownSidType.InteractiveSid}) {
            var rights=sid==WellKnownSidType.LocalSystemSid?PipeAccessRights.FullControl:(PipeAccessRights.ReadWrite|PipeAccessRights.Synchronize);
            acl.AddAccessRule(new PipeAccessRule(new SecurityIdentifier(sid,null),rights,AccessControlType.Allow));
        }
        while(!stopping) try {
            var pipe=new NamedPipeServerStream(Pipe,PipeDirection.InOut,32,PipeTransmissionMode.Byte,PipeOptions.None,4096,4096,acl);
            lock(Gate) {if(stopping){pipe.Dispose();return;}pending=pipe;}
            pipe.WaitForConnection();
            lock(Gate) pending=null;
            ThreadPool.QueueUserWorkItem(_=>Serve(pipe));
        } catch(IOException){Thread.Sleep(200);} catch(ObjectDisposedException){return;}
    }
    ControlService() {
        CanHandlePowerEvent = true;
    }

    protected override bool OnPowerEvent(PowerBroadcastStatus status) {
        switch(status) {
            case PowerBroadcastStatus.Suspend:
                InvalidateHardware(true);
                break;
            case PowerBroadcastStatus.ResumeAutomatic:
            case PowerBroadcastStatus.ResumeCritical:
            case PowerBroadcastStatus.ResumeSuspend:
                InvalidateHardware(false);
                break;
        }
        return true;
    }

    protected override void OnStart(string[] args) {
        stopping=false;
        new Thread(Sample){IsBackground=true}.Start();
        new Thread(Listen){IsBackground=true}.Start();
        new Thread(ListenHotkeys){IsBackground=true}.Start();
    }
    protected override void OnStop() {
        lock(Gate) {stopping=true;if(pending!=null) pending.Dispose();Monitor.PulseAll(Gate);}
        SampleWake.Set();
        lock(CimGate) DisposeCim();
    }
    static Dictionary<string, object> Request(string method, string mode, StringBuilder log) {
        string id = Guid.NewGuid().ToString("N");
        using(var pipe = new NamedPipeClientStream(".", Pipe, PipeAccessRights.ReadWrite | PipeAccessRights.Synchronize,
                PipeOptions.Asynchronous, TokenImpersonationLevel.Identification, HandleInheritability.None)) {
            pipe.Connect(4000);
            using(var reader = new StreamReader(pipe, Utf8, false, 4096, true))
            using(var writer = new StreamWriter(pipe, Utf8, 4096, true) {AutoFlush = true, NewLine = "\n"}) {
                writer.WriteLine(Json(new {v = 1, requestId = id, method, mode}));
                var reply = reader.ReadLineAsync();
                if(!reply.Wait(32000) || reply.Result == null)
                    throw new IOException(method + " outcome unknown. The request will not be retried.");
                log.AppendLine(method + " " + reply.Result);
                var response = new JavaScriptSerializer().Deserialize<Dictionary<string, object>>(reply.Result);
                if(!object.Equals(Get(response, "v"), 1) || !object.Equals(Get(response, "requestId"), id))
                    throw new IOException("Unexpected service response.");
                var result = Get(response, "result") as Dictionary<string, object>;
                if(result == null) throw new IOException(method + " failed. See the response above.");
                if(method == "subscribeStatus") {
                    if(!object.Equals(Get(result, "subscribed"), true)) throw new IOException("Status subscription rejected.");
                    return ReadFreshStatus(reader, log);
                }
                return result;
            }
        }
    }

    internal static Dictionary<string, object> ReadFreshStatus(StreamReader reader, StringBuilder log) {
        var deadline = Stopwatch.StartNew();
        Dictionary<string, object> first = null;
        while(deadline.ElapsedMilliseconds < 12000) {
            var read = reader.ReadLineAsync();
            if(!read.Wait((int)Math.Max(0, 12000 - deadline.ElapsedMilliseconds)) || read.Result == null) break;
            var evt = new JavaScriptSerializer().Deserialize<Dictionary<string, object>>(read.Result);
            var data = Get(evt, "data") as Dictionary<string, object>;
            if(!object.Equals(Get(evt, "v"), 1) || !object.Equals(Get(evt, "event"), "status") || data == null ||
               !(Get(data, "timestamp") is string) || !(Get(data, "instanceId") is string) || Get(data, "revision") == null ||
               !object.Equals(Get(evt, "instanceId"), Get(data, "instanceId")) || !object.Equals(Get(evt, "revision"), Get(data, "revision")))
                throw new IOException("Unexpected status event.");
            if(first == null) { first = data; continue; }
            RequireSameDevice(first, data);
            if(Convert.ToInt64(data["revision"]) > Convert.ToInt64(first["revision"]) &&
               !object.Equals(data["timestamp"], first["timestamp"])) {
                log.AppendLine("Live status " + read.Result);
                return data;
            }
        }
        throw new IOException("No fresh service sample. Check the firmware mode before continuing.");
    }
    static void RequireSameDevice(Dictionary<string, object> first, Dictionary<string, object> next) {
        if(!object.Equals(Get(first, "instanceId"), Get(next, "instanceId")) ||
           !object.Equals(Get(first, "deviceGeneration"), Get(next, "deviceGeneration")))
            throw new IOException("Service or device generation changed during switch test.");
    }
    static string ReportedMode(Dictionary<string, object> result) {
        var mode = Get(result, "mode") as string;
        if(mode != "balanced" && mode != "performance") throw new IOException("Unknown hardware mode.");
        return mode;
    }

    static void CheckSwitch(StringBuilder log) {
        Console.WriteLine("Connect AC, close the OEM control center window, and type SWITCH to test and restore the firmware mode.");
        if(Console.ReadLine() != "SWITCH") { log.AppendLine("Cancelled."); return; }
        string initial = null;
        Dictionary<string, object> baseline = null;
        bool attempted = false, confirmed = false, restored = false;
        try {
            baseline = Request("subscribeStatus", null, log);
            initial = ReportedMode(baseline);
            string target = initial == "balanced" ? "performance" : "balanced";
            log.AppendLine("Starting mode: " + initial + "; test target: " + target);
            attempted = true;
            if(ReportedMode(Request("setPerformanceMode", target, log)) != target)
                throw new IOException("Alternate mode did not match.");
            confirmed = true;
        } catch(Exception ex) { log.AppendLine(ex.GetBaseException().Message); }
        finally {
            if(attempted) {
                try {
                    Thread.Sleep(2000);
                    var live = Request("subscribeStatus", null, log);
                    RequireSameDevice(baseline, live);
                    if(ReportedMode(live) != initial) {
                        if(ReportedMode(Request("setPerformanceMode", initial, log)) != initial)
                            throw new IOException("Restore write did not confirm original mode.");
                        live = Request("subscribeStatus", null, log);
                        RequireSameDevice(baseline, live);
                    }
                    restored = ReportedMode(live) == initial;
                } catch(Exception ex) { log.AppendLine(ex.GetBaseException().Message); }
                log.AppendLine(restored ? "Original mode confirmed: " + initial
                    : "RESTORE NOT CONFIRMED. Use the OEM control center to restore " + initial + ".");
            }
        }
        log.AppendLine("Service switch test passed=" + (confirmed && restored));
    }

    static void Main(string[] args) {
        if(args.Length==1 && args[0]=="service") {
            ServiceBase.Run(new ControlService{ServiceName="MechrevoControl"});return;
        }
        var log=new StringBuilder();
        if(args.Length == 1 && args[0] == "--switch-test") CheckSwitch(log);
        else try {
            using(var svc=new ServiceController("MechrevoControl")) log.AppendLine("Service: "+svc.Status);
            using(var pipe=new NamedPipeClientStream(".",Pipe,PipeAccessRights.ReadWrite | PipeAccessRights.Synchronize,PipeOptions.Asynchronous,TokenImpersonationLevel.Identification,HandleInheritability.None)) {
                pipe.Connect(4000);
                using(var reader=new StreamReader(pipe,Utf8,false,4096,true))
                using(var writer=new StreamWriter(pipe,Utf8,4096,true){AutoFlush=true,NewLine="\n"})
                foreach(var method in new[]{"getCapabilities","getSnapshot"}) {
                    writer.WriteLine(Json(new {v=1,requestId=method,method}));
                    var reply=reader.ReadLineAsync();
                    if(!reply.Wait(6000)) throw new System.TimeoutException(method);
                    log.AppendLine(method+" "+reply.Result);
                }
            }
        } catch(Exception ex) {log.AppendLine(ex.GetBaseException().Message);}
        try {log.AppendLine("Independent CIM root/wmi (current user): "+(ReadMode()??"unknown"));}
        catch(Exception ex){log.AppendLine("Independent CIM unavailable under current user: "+ex.Message);}
        finally { lock(CimGate) DisposeCim(); }
        log.Insert(0,"MechrevoCheck " + Version + " | IPC v1"+Environment.NewLine);
        Console.WriteLine(log);
        Console.WriteLine("Enter = exit, S = save report on Desktop");
        if(string.Equals(Console.ReadLine(),"s",StringComparison.OrdinalIgnoreCase)) {
            var path=Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory),"Mechrevo-"+DateTime.Now.ToString("yyyyMMdd-HHmmss")+".txt");
            File.WriteAllText(path,log.ToString(),Utf8);Console.WriteLine(path);
        }
    }
}

[StructLayout(LayoutKind.Sequential)]
internal struct ProcessorPowerInfo {
    internal uint Number, MaxMhz, CurrentMhz, MhzLimit, MaxIdleState, CurrentIdleState;
}

internal sealed class TelemetryCounters : IDisposable {
    readonly PdhApi pdh;
    IntPtr query, package, cpu, temp;
    bool useCpuTime;
    const string Utility = @"\Processor Information(_Total)\% Processor Utility";
    const string CpuTime = @"\Processor Information(_Total)\% Processor Time";
    internal TelemetryCounters() : this(new PdhApi()) {}
    internal TelemetryCounters(PdhApi pdh) { this.pdh = pdh; }
    internal void Read(out double? watts, out double? percent, out double? temperature) {
        watts = percent = temperature = null;
        if(query == IntPtr.Zero) query = pdh.OpenQuery();
        if(query == IntPtr.Zero) return;
        bool hadPackage = package != IntPtr.Zero, hadCpu = cpu != IntPtr.Zero, hadTemp = temp != IntPtr.Zero;
        if(!hadPackage) package = pdh.AddCounter(query, @"\Energy Meter(RAPL_Package0_PKG)\Power");
        if(!hadTemp) temp = pdh.AddCounter(query, @"\Thermal Zone Information(\_TZ.TZ00)\High Precision Temperature");
        if(!hadCpu) {
            if(!useCpuTime) cpu = pdh.AddCounter(query, Utility);
            if(cpu == IntPtr.Zero) {
                cpu = pdh.AddCounter(query, CpuTime);
                useCpuTime = cpu != IntPtr.Zero;
            }
        }
        if(package == IntPtr.Zero && cpu == IntPtr.Zero && temp == IntPtr.Zero) return;
        if(!pdh.CollectQuery(query)) { Dispose(); return; }
        // A newly attached rate counter needs two collections before it can be formatted.
        double? p = hadPackage ? ReadValue(ref package) : null;
        double? c = hadCpu ? ReadValue(ref cpu) : null;
        double? t = hadTemp ? ReadValue(ref temp) : null;
        if(hadCpu && !c.HasValue) useCpuTime = !useCpuTime;
        if(p.HasValue && p.Value >= 0) watts = p.Value / 1000.0;
        if(c.HasValue) percent = Math.Round(Math.Max(0, Math.Min(100, c.Value)), 1);
        if(t.HasValue) temperature = Math.Round(t.Value / 10.0 - 273.15, 1);
    }
    double? ReadValue(ref IntPtr counter) {
        double? value = pdh.FormattedValue(counter);
        if(!value.HasValue) {
            pdh.RemoveCounter(counter);
            counter = IntPtr.Zero;
        }
        return value;
    }
    public void Dispose() {
        if(query != IntPtr.Zero) pdh.CloseQuery(query);
        query = package = cpu = temp = IntPtr.Zero; useCpuTime = false;
    }
}

internal class PdhApi {
    internal virtual IntPtr OpenQuery() {
        IntPtr handle;
        return Open(null, UIntPtr.Zero, out handle) == 0 ? handle : IntPtr.Zero;
    }
    internal virtual IntPtr AddCounter(IntPtr query, string path) {
        IntPtr handle;
        return Add(query, path, UIntPtr.Zero, out handle) == 0 ? handle : IntPtr.Zero;
    }
    internal virtual bool CollectQuery(IntPtr query) { return Collect(query) == 0; }
    internal virtual void RemoveCounter(IntPtr counter) { Remove(counter); }
    internal virtual void CloseQuery(IntPtr query) { Close(query); }
    internal virtual double? FormattedValue(IntPtr counter) {
        Value v;
        if(Format(counter, 0x00000200 | 0x00008000, IntPtr.Zero, out v) != 0 ||
            v.Status > 1 || double.IsNaN(v.Number) || double.IsInfinity(v.Number)) return null;
        return v.Number;
    }
    [StructLayout(LayoutKind.Sequential)] struct Value { internal uint Status; internal double Number; }
    [DllImport("pdh.dll", EntryPoint="PdhOpenQueryW", CharSet=CharSet.Unicode)] static extern uint Open(string source, UIntPtr data, out IntPtr query);
    [DllImport("pdh.dll", EntryPoint="PdhAddEnglishCounterW", CharSet=CharSet.Unicode)] static extern uint Add(IntPtr query, string path, UIntPtr data, out IntPtr counter);
    [DllImport("pdh.dll", EntryPoint="PdhCollectQueryData")] static extern uint Collect(IntPtr query);
    [DllImport("pdh.dll", EntryPoint="PdhRemoveCounter")] static extern uint Remove(IntPtr counter);
    [DllImport("pdh.dll", EntryPoint="PdhGetFormattedCounterValue")] static extern uint Format(IntPtr counter, uint format, IntPtr type, out Value value);
    [DllImport("pdh.dll", EntryPoint="PdhCloseQuery")] static extern uint Close(IntPtr query);
}

internal static class SensorMath
{
    internal static int? AverageCurrentMhz(ProcessorPowerInfo[] rows) {
        if(rows == null || rows.Length == 0) return null;
        double sum = 0;
        foreach(var row in rows) sum += row.CurrentMhz;
        return (int)Math.Round(sum / rows.Length);
    }
    internal static bool TakeSmartStep(ref long? lastStep, long now) {
        if(lastStep.HasValue && now - lastStep.Value < Stopwatch.Frequency * 18 / 10) return false;
        lastStep = now;
        return true;
    }
    internal static int NextSampleIntervalMs(int activeSubscribers, string policy) {
        return activeSubscribers > 0 || policy == "smart" ? 2000 : 20000;
    }
    internal static double? BatteryHealth(int? design, int? full) {
        return design.HasValue && design.Value > 0 && full.HasValue && full.Value >= 0 ? (double?)Math.Round(full.Value * 100.0 / design.Value, 1) : null;
    }
    internal static int HighByte(ulong value) { return (int)((value >> 24) & 0xff); }
    internal static bool? Touchpad(byte[] output) {
        if(output == null || output.Length < 2 || output[0] != 0 || output[1] > 1) return null;
        return output[1] == 1;
    }
    internal static int? FnLock(byte[] output) {
        return output != null && output.Length >= 2 && output[0] == 0 ? (int?)output[1] : null;
    }
    internal static int Word(ulong value) { return (int)((value >> 16) & 0xffff); }
    internal static int Byte(ulong value) { return (int)((value >> 16) & 0xff); }
    internal static double BatteryRate(bool charging, bool discharging, double charge, double discharge) {
        return charging ? charge / 1000.0 : discharging ? -discharge / 1000.0 : 0.0;
    }
}

internal sealed class SmartPolicyEngine
{
    int ramp, cool, battery, failures;
    internal void Reset() { ramp = cool = battery = failures = 0; }
    internal void Success() { Reset(); }
    internal bool Failure() { return ++failures >= 3; }
    internal string Sample(string mode, bool? ac, bool onBattery, double? cpu, double? watts) {
        if(mode == "balanced") {
            cool = battery = 0;
            ramp = ((ac == true || onBattery) && ((cpu.HasValue && cpu.Value >= 55) || (watts.HasValue && watts.Value >= 15))) ? ramp + 1 : 0;
            return ramp >= 5 ? "performance" : null;
        }
        if(mode == "performance") {
            ramp = 0;
            battery = ac == false && !onBattery ? battery + 1 : 0;
            cool = (cpu.HasValue || watts.HasValue) && (!cpu.HasValue || cpu.Value <= 25) && (!watts.HasValue || watts.Value <= 9) ? cool + 1 : 0;
            return battery >= 3 || cool >= 12 ? "balanced" : null;
        }
        ramp = cool = battery = 0; return null;
    }
}

internal sealed class AvailabilityCache {
    bool valid, available, fileExists;
    int generation;
    string scheme, reason;
    long failedAt;
    readonly Func<long> clock;
    internal AvailabilityCache() : this(Stopwatch.GetTimestamp) {}
    internal AvailabilityCache(Func<long> clock) { this.clock = clock; }
    internal bool Get(int currentGeneration, bool currentFileExists, Func<string> getScheme, Action<string> probe, out string error) {
        bool same = valid && generation == currentGeneration && fileExists == currentFileExists;
        bool retryLater = same && !available && clock() - failedAt < 15L * Stopwatch.Frequency;
        error = reason;
        if(retryLater && scheme == null) return false;
        string currentScheme = null;
        try {
            currentScheme = getScheme();
            if(same && currentScheme == scheme && (available || retryLater)) return available;
            probe(currentScheme);
            available = true; reason = null;
        } catch(Exception ex) {
            failedAt = clock(); available = false; reason = ex.Message;
        }
        generation = currentGeneration; fileExists = currentFileExists; scheme = currentScheme; valid = true;
        error = reason; return available;
    }
}

internal sealed class DailyBackup
{
    public string scheme { get; set; }
    public string setting { get; set; }
    public int ac { get; set; }
    public int dc { get; set; }
}

internal sealed class DailySmooth
{
    readonly string path = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.CommonApplicationData), @"MechrevoControl\daily-smooth-backup.json");
    internal bool Active { get { if(!File.Exists(path)) return false; if(new FileInfo(path).Length == 0) { File.Delete(path); return false; } Load(); return true; } }
    static string Run(string arguments) {
        var start = new System.Diagnostics.ProcessStartInfo(Path.Combine(Environment.SystemDirectory, "powercfg.exe"), arguments);
        start.UseShellExecute = false; start.CreateNoWindow = true; start.RedirectStandardOutput = true; start.RedirectStandardError = true;
        using(var process = System.Diagnostics.Process.Start(start)) {
            var output = process.StandardOutput.ReadToEndAsync(); var error = process.StandardError.ReadToEndAsync();
            if(!process.WaitForExit(10000)) {
                try { process.Kill(); } catch { }
                try { System.Threading.Tasks.Task.WaitAll(new System.Threading.Tasks.Task[] { output, error }, 1000); } catch { }
                throw new System.TimeoutException("powercfg timed out.");
            }
            System.Threading.Tasks.Task.WaitAll(output, error);
            if(process.ExitCode != 0) throw new InvalidOperationException("powercfg failed: " + error.Result);
            return output.Result;
        }
    }
    static DailyBackup Query(string scheme, string setting) {
        string output = Run("/qh " + scheme + " SUB_PROCESSOR " + setting);
        return ParsePowerSetting(output, scheme, setting);
    }
    internal static DailyBackup ParsePowerSetting(string output, string scheme, string setting) {
        var matches = System.Text.RegularExpressions.Regex.Match(output, @"(?m)^ {4}\S[^\r\n]*:[ \t]*(0x[0-9a-fA-F]{8})[ \t]*\r?\n {4}\S[^\r\n]*:[ \t]*(0x[0-9a-fA-F]{8})[ \t]*\r?\n?\s*$");
        if(!matches.Success) throw new InvalidOperationException("Power setting values unavailable: " + setting);
        return new DailyBackup {scheme = scheme, setting = setting,
            ac = Convert.ToInt32(matches.Groups[1].Value.Substring(2), 16), dc = Convert.ToInt32(matches.Groups[2].Value.Substring(2), 16)};
    }
    [DllImport("powrprof.dll")]
    static extern uint PowerGetActiveScheme(IntPtr root, out IntPtr guid);
    [DllImport("kernel32.dll")]
    static extern IntPtr LocalFree(IntPtr memory);
    internal static string ActiveScheme() {
        IntPtr guid;
        if(PowerGetActiveScheme(IntPtr.Zero, out guid) != 0 || guid == IntPtr.Zero)
            throw new InvalidOperationException("Active power scheme unavailable.");
        try { return ((Guid)Marshal.PtrToStructure(guid, typeof(Guid))).ToString(); }
        finally { LocalFree(guid); }
    }
    static DailyBackup Probe(string scheme) {
        foreach(string setting in new[]{"LATENCYHINTEPP", "PERFLATENCYHINT", "PERFEPP"}) {
            try { return Query(scheme, setting); } catch(Exception) { }
        }
        throw new InvalidOperationException("No supported processor power setting found.");
    }
    readonly object _availGate = new object();
    volatile AvailabilityCache availability = new AvailabilityCache();
    internal bool Available(int generation, out string reason) {
        lock(_availGate) {
            bool exists = File.Exists(path);
            return availability.Get(generation, exists, ActiveScheme, scheme => {
                if(exists && new FileInfo(path).Length != 0) Load(); else Probe(scheme);
            }, out reason);
        }
    }
    internal static DailyBackup ParseBackup(string json) {
        var serializer = new JavaScriptSerializer();
        var values = serializer.DeserializeObject(json) as Dictionary<string, object>;
        Guid scheme;
        if(values == null || !values.ContainsKey("scheme") || !values.ContainsKey("setting") || !values.ContainsKey("ac") || !values.ContainsKey("dc") ||
           !(values["scheme"] is string) || !Guid.TryParse((string)values["scheme"], out scheme) || !(values["setting"] is string) ||
           ((string)values["setting"] != "LATENCYHINTEPP" && (string)values["setting"] != "PERFLATENCYHINT" && (string)values["setting"] != "PERFEPP") ||
           !(values["ac"] is int) || !(values["dc"] is int) || (int)values["ac"] < 0 || (int)values["dc"] < 0)
            throw new InvalidDataException("Invalid Daily Smooth backup.");
        return serializer.Deserialize<DailyBackup>(json);
    }
    internal DailyBackup Load() { return ParseBackup(File.ReadAllText(path, Encoding.UTF8)); }
    static void Write(DailyBackup backup, int ac, int dc) {
        Run("/setacvalueindex " + backup.scheme + " SUB_PROCESSOR " + backup.setting + " " + ac);
        Run("/setdcvalueindex " + backup.scheme + " SUB_PROCESSOR " + backup.setting + " " + dc);
        if(string.Equals(ActiveScheme(), backup.scheme, StringComparison.OrdinalIgnoreCase)) Run("/setactive " + backup.scheme);
        DailyBackup check = Query(backup.scheme, backup.setting);
        if(check.ac != ac || check.dc != dc) throw new InvalidOperationException("Power setting readback mismatch.");
    }
    internal int ChangeVersion { get; private set; }
    internal DailyBackup PrepareEnable() { return Probe(ActiveScheme()); }
    internal void Set(bool enabled, DailyBackup prepared = null) {
        try { SetCore(enabled, prepared); }
        finally { ChangeVersion++; availability = new AvailabilityCache(); }
    }
    void SetCore(bool enabled, DailyBackup backup) {
        if(!enabled) {
            if(!Active) return;
            DailyBackup original = Load(); Write(original, original.ac, original.dc); File.Delete(path); return;
        }
        if(Active) return;
        if(backup == null) throw new InvalidOperationException("Power setting changed during preparation.");
        Directory.CreateDirectory(Path.GetDirectoryName(path));
        string temp = path + ".tmp";
        byte[] data = new UTF8Encoding(false).GetBytes(new JavaScriptSerializer().Serialize(backup));
        using(var file = new FileStream(temp, FileMode.Create, FileAccess.Write, FileShare.None)) { file.Write(data, 0, data.Length); file.Flush(true); }
        ParseBackup(File.ReadAllText(temp, Encoding.UTF8));
        if(File.Exists(path)) File.Replace(temp, path, null); else File.Move(temp, path);
        try { int target = backup.setting == "PERFLATENCYHINT" ? 1 : 0; Write(backup, target, target); }
        catch(Exception ex) {
            try { Write(backup, backup.ac, backup.dc); File.Delete(path); }
            catch(Exception restore) { throw new InvalidOperationException("Apply failed: " + ex.Message + "; restore failed: " + restore.Message); }
            throw;
        }
    }
}

