using System;
using System.Collections;
using System.Collections.Generic;
using System.Globalization;
using System.Text;
using System.Web.Script.Serialization;

namespace MechrevoControl.Frontend
{
    public sealed class ParsedIpcResponse
    {
        public string RequestId { get; set; }
        public Dictionary<string, object> Result { get; set; }
        public IpcError Error { get; set; }
    }

    public sealed class ParsedIpcEvent
    {
        public string EventName { get; set; }
        public string InstanceId { get; set; }
        public long Revision { get; set; }
        public DeviceSnapshot Snapshot { get; set; }
        public HotkeyEventData Hotkey { get; set; }
        public HotkeyHeartbeatData Heartbeat { get; set; }
    }

    public static class IpcProtocol
    {
        public const string DefaultPipeName = "Mechrevo.Control.v1";
        public const int ProtocolVersion = 1;
        public const int MaxRequestBytes = 4096;
        public static readonly Encoding Utf8NoBom = new UTF8Encoding(false, true);

        public static string SerializeRequest(string requestId, string method, string mode)
        {
            var extra = new Dictionary<string, object>();
            if (mode != null) extra["mode"] = mode;
            return SerializeRequestWithParams(requestId, method, extra);
        }

        public static string SerializeRequestWithParams(string requestId, string method, Dictionary<string, object> extraParams)
        {
            if (string.IsNullOrEmpty(requestId) || requestId.Length > 128)
            {
                throw new ArgumentException("requestId must be 1..128 characters.", "requestId");
            }
            if (string.IsNullOrEmpty(method))
            {
                throw new ArgumentException("method is required.", "method");
            }

            var payload = new Dictionary<string, object>();
            payload["v"] = ProtocolVersion;
            payload["requestId"] = requestId;
            payload["method"] = method;
            if (extraParams != null)
            {
                foreach (var entry in extraParams)
                {
                    if (payload.ContainsKey(entry.Key)) throw new ArgumentException("Reserved request field");
                    payload[entry.Key] = entry.Value;
                }
            }

            string json = new JavaScriptSerializer().Serialize(payload) + "\n";
            int byteCount = Utf8NoBom.GetByteCount(json);
            if (byteCount > MaxRequestBytes)
            {
                throw new InvalidOperationException("Serialized request exceeds 4096 bytes.");
            }
            return json;
        }

        public static ParsedIpcResponse ParseResponse(string line, string expectedRequestId)
        {
            if (string.IsNullOrEmpty(line))
            {
                throw new FormatException("Empty IPC response.");
            }

            var root = DeserializeObject(line);
            int? version = ToNullableInt(GetValue(root, "v"));
            if (!version.HasValue || version.Value != ProtocolVersion)
            {
                throw new FormatException("IPC response version mismatch.");
            }

            string requestId = ToStringOrNull(GetValue(root, "requestId"));
            if (!string.Equals(requestId, expectedRequestId, StringComparison.Ordinal))
            {
                throw new FormatException("IPC response requestId mismatch.");
            }

            var parsed = new ParsedIpcResponse();
            parsed.RequestId = requestId;

            var errorDict = GetValue(root, "error") as Dictionary<string, object>;
            if (errorDict != null)
            {
                parsed.Error = new IpcError
                {
                    Code = ToStringOrNull(GetValue(errorDict, "code")) ?? "UnknownError",
                    Message = ToStringOrNull(GetValue(errorDict, "message"))
                };
                return parsed;
            }

            var resultDict = GetValue(root, "result") as Dictionary<string, object>;
            if (resultDict == null)
            {
                throw new FormatException("IPC response contains neither result nor error.");
            }
            parsed.Result = resultDict;
            return parsed;
        }

        public static ParsedIpcEvent ParseEvent(string line)
        {
            if (string.IsNullOrEmpty(line))
            {
                return null;
            }

            var root = DeserializeObject(line);
            int? version = ToNullableInt(GetValue(root, "v"));
            if (!version.HasValue || version.Value != ProtocolVersion)
            {
                throw new FormatException("IPC event version mismatch.");
            }

            string eventName = ToStringOrNull(GetValue(root, "event"));
            string instanceId = ToStringOrNull(GetValue(root, "instanceId"));
            long? revision = ToNullableLong(GetValue(root, "revision"));
            var data = GetValue(root, "data") as Dictionary<string, object>;

            if (string.IsNullOrEmpty(eventName) || data == null)
            {
                throw new FormatException("IPC event missing event name or data.");
            }

            var parsed = new ParsedIpcEvent
            {
                EventName = eventName,
                InstanceId = instanceId,
                Revision = revision.HasValue ? revision.Value : 0
            };

            if (string.Equals(eventName, "status", StringComparison.Ordinal))
            {
                var snap = ParseSnapshot(data);
                if (string.IsNullOrEmpty(snap.InstanceId))
                {
                    snap.InstanceId = instanceId;
                }
                if (snap.Revision == 0 && revision.HasValue)
                {
                    snap.Revision = revision.Value;
                }
                parsed.Snapshot = snap;
            }
            else if (string.Equals(eventName, "hotkey", StringComparison.Ordinal))
            {
                string tsRaw = ToStringOrNull(GetValue(data, "timestamp"));
                parsed.Hotkey = new HotkeyEventData
                {
                    Id = ToStringOrNull(GetValue(data, "id")),
                    TimestampRaw = tsRaw,
                    TimestampUtc = ParseIsoUtc(tsRaw),
                    Action = ToStringOrNull(GetValue(data, "action")),
                    State = ToStringOrNull(GetValue(data, "state")),
                    Code = ToNullableInt(GetValue(data, "code")),
                    InstanceId = instanceId,
                    Revision = parsed.Revision
                };
            }
            else if (string.Equals(eventName, "hotkeyHeartbeat", StringComparison.Ordinal))
            {
                bool? available = ToNullableBool(GetValue(data, "available"));
                parsed.Heartbeat = new HotkeyHeartbeatData
                {
                    InstanceId = instanceId,
                    Revision = parsed.Revision,
                    Available = available.HasValue && available.Value
                };
            }

            return parsed;
        }

        public static DeviceSnapshot ParseSnapshot(Dictionary<string, object> dict)
        {
            if (dict == null)
            {
                throw new ArgumentNullException("dict");
            }
            string tsRaw = ToStringOrNull(GetValue(dict, "timestamp"));
            return new DeviceSnapshot
            {
                ServiceVersion = ToStringOrNull(GetValue(dict, "serviceVersion")),
                InstanceId = ToStringOrNull(GetValue(dict, "instanceId")),
                DeviceGeneration = ToNullableInt(GetValue(dict, "deviceGeneration")),
                Revision = ToNullableLong(GetValue(dict, "revision")) ?? 0L,
                TimestampRaw = tsRaw,
                TimestampUtc = ParseIsoUtc(tsRaw),
                Model = ToStringOrNull(GetValue(dict, "model")),
                Mode = ToStringOrNull(GetValue(dict, "mode")),
                ModeError = ToStringOrNull(GetValue(dict, "modeError")),
                Ac = ToNullableBool(GetValue(dict, "ac")),
                BatteryPercent = ToNullableDouble(GetValue(dict, "batteryPercent")),
                Charging = ToNullableBool(GetValue(dict, "charging")),
                PackageW = ToNullableDouble(GetValue(dict, "packageW")),
                CpuMHz = ToNullableDouble(GetValue(dict, "cpuMHz")),
                CpuPercent = ToNullableDouble(GetValue(dict, "cpuPercent")),
                BatteryRateW = ToNullableDouble(GetValue(dict, "batteryRateW")),
                Fan1Raw = ToNullableInt(GetValue(dict, "fan1Raw")),
                Fan2Raw = ToNullableInt(GetValue(dict, "fan2Raw")),
                EcTempRaw = ToNullableInt(GetValue(dict, "ecTempRaw")),
                AcpiTempC = ToNullableDouble(GetValue(dict, "acpiTempC")),
                TypeCVbusRaw = ToNullableInt(GetValue(dict, "typeCVbusRaw")),
                Policy = ToStringOrNull(GetValue(dict, "policy")),
                SmartOnBattery = ToNullableBool(GetValue(dict, "smartOnBattery")),
                DailySmooth = ToNullableBool(GetValue(dict, "dailySmooth")),
                BatteryDesignMWh = ToNullableInt(GetValue(dict, "batteryDesignMWh")),
                BatteryFullMWh = ToNullableInt(GetValue(dict, "batteryFullMWh")),
                BatteryHealthPercent = ToNullableDouble(GetValue(dict, "batteryHealthPercent")),
                BatteryCycles = ToNullableInt(GetValue(dict, "batteryCycles")),
                ChargeLimitMin = ToNullableInt(GetValue(dict, "chargeLimitMin")),
                ChargeLimitMax = ToNullableInt(GetValue(dict, "chargeLimitMax")),
                ChargeMode = ToNullableInt(GetValue(dict, "chargeMode")),
                TouchpadEnabled = ToNullableBool(GetValue(dict, "touchpadEnabled")),
                FnLockRaw = ToNullableInt(GetValue(dict, "fnLockRaw")),
                KeyboardBacklight = ToStringOrNull(GetValue(dict, "keyboardBacklight"))
            };
        }

        public static DeviceCapabilities ParseCapabilities(Dictionary<string, object> dict)
        {
            var caps = new DeviceCapabilities();
            if (dict == null)
            {
                return caps;
            }
            foreach (var kv in dict)
            {
                var featDict = kv.Value as Dictionary<string, object>;
                if (featDict == null)
                {
                    continue;
                }
                var valuesList = new List<string>();
                var rawValues = GetValue(featDict, "values") as ArrayList;
                if (rawValues != null)
                {
                    foreach (object item in rawValues)
                    {
                        if (item != null)
                        {
                            valuesList.Add(Convert.ToString(item, CultureInfo.InvariantCulture));
                        }
                    }
                }
                else
                {
                    var objArray = GetValue(featDict, "values") as object[];
                    if (objArray != null)
                    {
                        foreach (object item in objArray)
                        {
                            if (item != null)
                            {
                                valuesList.Add(Convert.ToString(item, CultureInfo.InvariantCulture));
                            }
                        }
                    }
                }

                bool? readable = ToNullableBool(GetValue(featDict, "readable"));
                bool? writable = ToNullableBool(GetValue(featDict, "writable"));
                var cap = new FeatureCapability
                {
                    Readable = readable.HasValue && readable.Value,
                    Writable = writable.HasValue && writable.Value,
                    Values = valuesList.ToArray(),
                    Reason = ToStringOrNull(GetValue(featDict, "reason"))
                };
                caps.All[kv.Key] = cap;
            }

            caps.Mode = caps.Get("mode");
            caps.Ac = caps.Get("ac");
            caps.BatteryPercent = caps.Get("batteryPercent");
            caps.Charging = caps.Get("charging");
            caps.PackageW = caps.Get("packageW");
            caps.CpuMHz = caps.Get("cpuMHz");
            caps.Hotkeys = caps.Get("hotkeys");
            caps.CpuPercent = caps.Get("cpuPercent");
            caps.BatteryRateW = caps.Get("batteryRateW");
            caps.Fan1Raw = caps.Get("fan1Raw");
            caps.Fan2Raw = caps.Get("fan2Raw");
            caps.EcTempRaw = caps.Get("ecTempRaw");
            caps.AcpiTempC = caps.Get("acpiTempC");
            caps.TypeCVbusRaw = caps.Get("typeCVbusRaw");
            caps.Policy = caps.Get("policy");
            caps.DailySmooth = caps.Get("dailySmooth");
            caps.BatteryDesignMWh = caps.Get("batteryDesignMWh");
            caps.BatteryFullMWh = caps.Get("batteryFullMWh");
            caps.BatteryHealthPercent = caps.Get("batteryHealthPercent");
            caps.BatteryCycles = caps.Get("batteryCycles");
            caps.ChargeLimit = caps.Get("chargeLimit");
            caps.TouchpadEnabled = caps.Get("touchpadEnabled");
            caps.FnLockRaw = caps.Get("fnLockRaw");
            caps.KeyboardBacklight = caps.Get("keyboardBacklight");

            return caps;
        }

        private static Dictionary<string, object> DeserializeObject(string json)
        {
            var serializer = new JavaScriptSerializer();
            var dict = serializer.Deserialize<Dictionary<string, object>>(json);
            if (dict == null)
            {
                throw new FormatException("Invalid JSON object.");
            }
            return dict;
        }

        public static object GetValue(Dictionary<string, object> dict, string key)
        {
            if (dict == null)
            {
                return null;
            }
            object val;
            return dict.TryGetValue(key, out val) ? val : null;
        }

        public static string ToStringOrNull(object val)
        {
            if (val == null)
            {
                return null;
            }
            return val as string ?? Convert.ToString(val, CultureInfo.InvariantCulture);
        }

        public static bool? ToNullableBool(object val)
        {
            if (val == null)
            {
                return null;
            }
            if (val is bool)
            {
                return (bool)val;
            }
            bool parsed;
            if (bool.TryParse(Convert.ToString(val, CultureInfo.InvariantCulture), out parsed))
            {
                return parsed;
            }
            return null;
        }

        public static int? ToNullableInt(object val)
        {
            if (val == null)
            {
                return null;
            }
            if (val is int)
            {
                return (int)val;
            }
            if (val is long)
            {
                return checked((int)(long)val);
            }
            if (val is decimal)
            {
                return decimal.ToInt32((decimal)val);
            }
            if (val is double)
            {
                return Convert.ToInt32((double)val, CultureInfo.InvariantCulture);
            }
            int parsed;
            if (int.TryParse(Convert.ToString(val, CultureInfo.InvariantCulture), NumberStyles.Integer, CultureInfo.InvariantCulture, out parsed))
            {
                return parsed;
            }
            return null;
        }

        public static long? ToNullableLong(object val)
        {
            if (val == null)
            {
                return null;
            }
            if (val is long)
            {
                return (long)val;
            }
            if (val is int)
            {
                return (long)(int)val;
            }
            if (val is decimal)
            {
                return decimal.ToInt64((decimal)val);
            }
            if (val is double)
            {
                return Convert.ToInt64((double)val, CultureInfo.InvariantCulture);
            }
            long parsed;
            if (long.TryParse(Convert.ToString(val, CultureInfo.InvariantCulture), NumberStyles.Integer, CultureInfo.InvariantCulture, out parsed))
            {
                return parsed;
            }
            return null;
        }

        public static double? ToNullableDouble(object val)
        {
            if (val == null)
            {
                return null;
            }
            if (val is double)
            {
                double d = (double)val;
                return double.IsNaN(d) || double.IsInfinity(d) ? (double?)null : d;
            }
            if (val is float)
            {
                double d = (float)val;
                return double.IsNaN(d) || double.IsInfinity(d) ? (double?)null : d;
            }
            if (val is decimal)
            {
                return decimal.ToDouble((decimal)val);
            }
            if (val is int)
            {
                return (double)(int)val;
            }
            if (val is long)
            {
                return (double)(long)val;
            }
            double parsed;
            if (double.TryParse(Convert.ToString(val, CultureInfo.InvariantCulture), NumberStyles.Float, CultureInfo.InvariantCulture, out parsed))
            {
                return double.IsNaN(parsed) || double.IsInfinity(parsed) ? (double?)null : parsed;
            }
            return null;
        }

        public static DateTime? ParseIsoUtc(string raw)
        {
            if (string.IsNullOrEmpty(raw))
            {
                return null;
            }
            DateTime dt;
            if (DateTime.TryParse(raw, CultureInfo.InvariantCulture, DateTimeStyles.AdjustToUniversal | DateTimeStyles.AssumeUniversal, out dt))
            {
                return dt;
            }
            return null;
        }
    }
}
