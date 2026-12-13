using System;
using System.Globalization;

namespace MechrevoControl.Frontend
{
    public static class Formatting
    {
        public static string FormatMode(string mode)
        {
            if (string.Equals(mode, "balanced", StringComparison.Ordinal))
            {
                return "平衡";
            }
            if (string.Equals(mode, "performance", StringComparison.Ordinal))
            {
                return "性能";
            }
            return "未知";
        }

        public static string FormatAc(bool? ac)
        {
            if (!ac.HasValue)
            {
                return "不可用";
            }
            return ac.Value ? "电源适配器" : "电池供电";
        }

        public static string FormatBatteryPercent(double? percent)
        {
            if (!percent.HasValue)
            {
                return "不可用";
            }
            return string.Format(CultureInfo.InvariantCulture, "{0:0}%", percent.Value);
        }

        public static string FormatCharging(bool? charging, bool? ac)
        {
            if (!charging.HasValue)
            {
                return "未知";
            }
            if (charging.Value)
            {
                return "充电中";
            }
            if (ac.HasValue && ac.Value)
            {
                return "已接电，未充电";
            }
            return "未充电";
        }

        public static string FormatPackageW(double? watts)
        {
            if (!watts.HasValue)
            {
                return "不可用";
            }
            return string.Format(CultureInfo.InvariantCulture, "{0:0.0} W", watts.Value);
        }

        public static string FormatCpuMHz(double? mhz)
        {
            if (!mhz.HasValue)
            {
                return "不可用";
            }
            return string.Format(CultureInfo.InvariantCulture, "{0:0} MHz", mhz.Value);
        }

        public static string FormatTimestampLocal(DateTime? utcTime)
        {
            if (!utcTime.HasValue)
            {
                return "未知";
            }
            return utcTime.Value.ToLocalTime().ToString("HH:mm:ss", CultureInfo.InvariantCulture);
        }

        public static string FormatConnectionPhase(ConnectionPhase phase, bool isDemo)
        {
            if (isDemo)
            {
                switch (phase)
                {
                    case ConnectionPhase.Connected:
                        return "演示在线";
                    case ConnectionPhase.Reconnecting:
                        return "演示重连中";
                    case ConnectionPhase.Disconnected:
                        return "演示已断开";
                    default:
                        return "演示连接中";
                }
            }
            switch (phase)
            {
                case ConnectionPhase.Connected:
                    return "服务已连接";
                case ConnectionPhase.Reconnecting:
                    return "正在重连服务";
                case ConnectionPhase.Disconnected:
                    return "服务未连接";
                default:
                    return "正在连接服务";
            }
        }

        public static string FormatIpcError(string code, string message)
        {
            string summary;
            if (string.Equals(code, "ServiceOffline", StringComparison.Ordinal))
            {
                summary = "本机控制服务未连接或未运行";
            }
            else if (string.Equals(code, "CapabilityUnavailable", StringComparison.Ordinal))
            {
                summary = "当前硬件或固件能力不可用";
            }
            else if (string.Equals(code, "ReadbackMismatch", StringComparison.Ordinal))
            {
                summary = "固件读回结果与请求档位不一致";
            }
            else if (string.Equals(code, "Busy", StringComparison.Ordinal))
            {
                if (message == SessionEntry.BusyMessage) return message;
                summary = "服务正忙或正在处理睡眠恢复";
            }
            else if (string.Equals(code, "Timeout", StringComparison.Ordinal))
            {
                summary = "请求超时，实际结果以最新固件读回为准";
            }
            else if (string.Equals(code, "AccessDenied", StringComparison.Ordinal))
            {
                summary = "权限被拒绝（需以交互用户身份连接）";
            }
            else if (string.Equals(code, "InvalidRequest", StringComparison.Ordinal))
            {
                summary = "请求参数无效";
            }
            else if (string.Equals(code, "VersionMismatch", StringComparison.Ordinal))
            {
                summary = "IPC 协议版本不匹配";
            }
            else
            {
                summary = string.IsNullOrEmpty(code) ? "操作失败" : code;
            }

            if (!string.IsNullOrEmpty(message) && !string.Equals(message, code, StringComparison.Ordinal))
            {
                return summary + " (" + message + ")";
            }
            return summary;
        }

        public static string FormatCapabilityReason(FeatureCapability cap)
        {
            if (cap == null)
            {
                return "等待能力响应";
            }
            if (!string.IsNullOrEmpty(cap.Reason))
            {
                return cap.Reason;
            }
            if (cap.Writable)
            {
                return "可读 · 可写";
            }
            if (cap.Readable)
            {
                return "只读可用";
            }
            return "不可用";
        }

        public static string FormatCpuPercent(double? value) { return value.HasValue ? value.Value.ToString("0.0", CultureInfo.InvariantCulture) + "%" : "不可用"; }
        public static string FormatBatteryRateW(double? value) { return !value.HasValue ? "不可用" : (value.Value > 0 ? "+" : "") + value.Value.ToString("0.0", CultureInfo.InvariantCulture) + " W " + (value.Value > 0 ? "充电" : value.Value < 0 ? "放电" : "空闲"); }
        public static string FormatFanRaw(int? value) { return value.HasValue ? value.Value.ToString(CultureInfo.InvariantCulture) + " (原始值)" : "不可用"; }
        public static string FormatEcTempRaw(int? value) { return FormatFanRaw(value); }
        public static string FormatTypeCVbusRaw(int? value) { return FormatFanRaw(value); }
        public static string FormatAcpiTempC(double? value) { return value.HasValue ? value.Value.ToString("0.0", CultureInfo.InvariantCulture) + " °C" : "不可用"; }
        public static string FormatPolicy(string value) { return value == "smart" ? "智能选档" : value == "manual" ? "手动固定" : "未知"; }

        public static string FormatMWh(int? value) { return value.HasValue ? value.Value.ToString(CultureInfo.InvariantCulture) + " mWh" : "不可用"; }
        public static string FormatWhFromMWh(int? mwh)
        {
            if (!mwh.HasValue) return "不可用";
            return string.Format(CultureInfo.InvariantCulture, "{0:0.0} Wh（{1} mWh）", mwh.Value / 1000m, mwh.Value);
        }
        public static string FormatPercent(double? value) { return value.HasValue ? value.Value.ToString("0.#", CultureInfo.InvariantCulture) + "%" : "不可用"; }
        public static string FormatCycles(int? value) { return value.HasValue ? value.Value.ToString(CultureInfo.InvariantCulture) + " 次" : "未知"; }
        public static string FormatChargeLimit(int? min, int? max, int? mode) { return "MICP " + Raw(min) + " / MXCP " + Raw(max) + " / EBCM " + Raw(mode); }
        private static string Raw(int? value) { return value.HasValue ? value.Value.ToString(CultureInfo.InvariantCulture) : "未知"; }
        public static string FormatTouchpad(bool? value) { return value.HasValue ? (value.Value ? "已开启" : "已关闭") : "未知"; }
        public static string FormatFnLockRaw(int? value) { return value.HasValue ? "原始值 " + Raw(value) : "未知"; }
        public static string FormatKeyboardBacklight(string value) { return value == "off" ? "已关闭" : value == "low" ? "半亮" : value == "high" ? "高亮" : "未知"; }

        public static string FormatRadioState(RadioPowerState? state)
        {
            if (!state.HasValue) return "不可用";
            switch (state.Value)
            {
                case RadioPowerState.On: return "已开启";
                case RadioPowerState.Off: return "已关闭";
                case RadioPowerState.Disabled: return "硬件已禁用";
                default: return "未知";
            }
        }

        internal static string FormatSpeaker(int? percent, bool? muted)
        {
            return FormatPercent(percent) + (muted == true ? "（已静音）" : muted == false ? "" : "（静音状态未知）");
        }

        internal static string WriteError(string code, string message)
        {
            return String.IsNullOrWhiteSpace(message) ? FormatIpcError(code, null) : message;
        }

        public static string FormatWifiSummary(SessionHardwareSnapshot session)
        {
            if (session == null) return "不可用";
            string connection = session.WifiConnected == true ? "已连接 · " + (WindowsWlan.DisplaySsid(session.WifiSsid) ?? (session.WifiSsidAccessDenied ? "SSID 访问受限" : "SSID 不可用"))
                              : session.WifiConnected == false ? "未连接" : "连接未知";
            return FormatRadioState(session.WifiRadioState) + " · " + connection;
        }

        public static string FormatBluetoothSummary(SessionHardwareSnapshot session)
        {
            if (session == null) return "不可用";
            if (session.BluetoothRadioState.HasValue) return FormatRadioState(session.BluetoothRadioState);
            return session.BluetoothPresent == false ? "未检测到设备" :
                   session.BluetoothPresent == true ? "设备存在 · 无线电状态未知" : "不可用";
        }

        public static OsdPayload FormatHotkeyOsd(HotkeyEventData evt)
        {
            string action = evt != null ? evt.Action : null;
            string state = evt != null ? evt.State : null;

            if (action == "wifi" || action == "bluetooth" || action == "winKeyLock")
            {
                bool known = state == "on" || state == "off";
                bool locked = action == "winKeyLock";
                return new OsdPayload {
                    Title = locked ? "Win 键锁" : action == "wifi" ? "Wi-Fi" : "蓝牙",
                    IconKind = locked ? "fnlock" : action,
                    StatusText = !known ? "状态未知" : locked ? (state == "on" ? "已锁定" : "已解锁")
                                                            : (state == "on" ? "已开启" : "已关闭"),
                    IsStateUnknown = !known,
                    Tone = known && state == "on" ? OsdTone.Positive : OsdTone.Neutral
                };
            }

            if (string.Equals(action, "touchpad", StringComparison.Ordinal))
            {
                if (string.Equals(state, "on", StringComparison.Ordinal))
                {
                    return new OsdPayload
                    {
                        Title = "触摸板",
                        StatusText = "已开启",
                        IconKind = "touchpad",
                        IsStateUnknown = false,
                        Tone = OsdTone.Positive
                    };
                }
                if (string.Equals(state, "off", StringComparison.Ordinal))
                {
                    return new OsdPayload
                    {
                        Title = "触摸板",
                        StatusText = "已关闭",
                        IconKind = "touchpad",
                        IsStateUnknown = false,
                        Tone = OsdTone.Warning
                    };
                }
                return new OsdPayload
                {
                    Title = "触摸板",
                    StatusText = "已收到按键，状态未知",
                    IconKind = "touchpad",
                    IsStateUnknown = true,
                    Tone = OsdTone.Neutral
                };
            }

            if (string.Equals(action, "keyboardBacklight", StringComparison.Ordinal))
            {
                if (string.Equals(state, "off", StringComparison.Ordinal))
                {
                    return new OsdPayload
                    {
                        Title = "键盘背光",
                        StatusText = "已关闭",
                        IconKind = "keyboard",
                        IsStateUnknown = false,
                        LevelIndex = 0,
                        LevelCount = 3,
                        Tone = OsdTone.Neutral
                    };
                }
                if (string.Equals(state, "low", StringComparison.Ordinal))
                {
                    return new OsdPayload
                    {
                        Title = "键盘背光",
                        StatusText = "半亮",
                        IconKind = "keyboard",
                        IsStateUnknown = false,
                        LevelIndex = 1,
                        LevelCount = 3,
                        Tone = OsdTone.Info
                    };
                }
                if (string.Equals(state, "high", StringComparison.Ordinal))
                {
                    return new OsdPayload
                    {
                        Title = "键盘背光",
                        StatusText = "高亮",
                        IconKind = "keyboard",
                        IsStateUnknown = false,
                        LevelIndex = 2,
                        LevelCount = 3,
                        Tone = OsdTone.Positive
                    };
                }
                return new OsdPayload
                {
                    Title = "键盘背光",
                    StatusText = "已收到按键，状态未知",
                    IconKind = "keyboard",
                    IsStateUnknown = true,
                    Tone = OsdTone.Neutral
                };
            }

            if (string.Equals(action, "performanceMode", StringComparison.Ordinal))
            {
                if (string.Equals(state, "balanced", StringComparison.Ordinal))
                {
                    return new OsdPayload
                    {
                        Title = "性能档位",
                        StatusText = "平衡",
                        IconKind = "mode",
                        IsStateUnknown = false,
                        Tone = OsdTone.Info
                    };
                }
                if (string.Equals(state, "performance", StringComparison.Ordinal))
                {
                    return new OsdPayload
                    {
                        Title = "性能档位",
                        StatusText = "性能",
                        IconKind = "mode",
                        IsStateUnknown = false,
                        Tone = OsdTone.Warning
                    };
                }
                return new OsdPayload
                {
                    Title = "性能档位",
                    StatusText = "已收到按键，状态未知",
                    IconKind = "mode",
                    IsStateUnknown = true,
                    Tone = OsdTone.Neutral
                };
            }

            if (string.Equals(action, "fnLock", StringComparison.Ordinal))
            {
                if (string.Equals(state, "on", StringComparison.Ordinal))
                {
                    return new OsdPayload
                    {
                        Title = "Fn 锁定",
                        StatusText = "已锁定",
                        IconKind = "fnlock",
                        IsStateUnknown = false,
                        Tone = OsdTone.Info
                    };
                }
                if (string.Equals(state, "off", StringComparison.Ordinal))
                {
                    return new OsdPayload
                    {
                        Title = "Fn 锁定",
                        StatusText = "已解锁",
                        IconKind = "fnlock",
                        IsStateUnknown = false,
                        Tone = OsdTone.Neutral
                    };
                }
                return new OsdPayload
                {
                    Title = "Fn 锁定",
                    StatusText = "已收到按键，状态未知",
                    IconKind = "fnlock",
                    IsStateUnknown = true,
                    Tone = OsdTone.Neutral
                };
            }

            if (string.Equals(action, "microphoneMute", StringComparison.Ordinal))
            {
                bool unknown = string.IsNullOrEmpty(state);
                string text;
                if (unknown)
                {
                    text = "已收到按键，状态未知";
                }
                else if (string.Equals(state, "on", StringComparison.Ordinal) || string.Equals(state, "muted", StringComparison.Ordinal))
                {
                    text = "已静音";
                }
                else if (string.Equals(state, "off", StringComparison.Ordinal) || string.Equals(state, "unmuted", StringComparison.Ordinal))
                {
                    text = "已开启";
                }
                else
                {
                    text = state;
                }
                if (!unknown && evt.SessionMeasured) text += " (会话实测)";
                return new OsdPayload
                {
                    Title = "麦克风静音键",
                    StatusText = text,
                    IconKind = "mic",
                    IsStateUnknown = unknown,
                    Tone = unknown ? OsdTone.Neutral : OsdTone.Info
                };
            }

            if (string.Equals(action, "refreshRate", StringComparison.Ordinal))
            {
                bool unknown = string.IsNullOrEmpty(state);
                return new OsdPayload
                {
                    Title = evt.SessionMeasured && !evt.Code.HasValue ? "屏幕刷新率" : "刷新率切换键",
                    StatusText = unknown ? "已收到按键，状态未知" : state,
                    IconKind = "refresh",
                    IsStateUnknown = unknown,
                    Tone = unknown ? OsdTone.Neutral : OsdTone.Info
                };
            }

            bool fallbackUnknown = string.IsNullOrEmpty(state);
            return new OsdPayload
            {
                Title = string.IsNullOrEmpty(action) ? "固件热键" : action,
                StatusText = fallbackUnknown ? "已收到按键，状态未知" : state,
                IconKind = "info",
                IsStateUnknown = fallbackUnknown,
                Tone = OsdTone.Neutral
            };
        }
    }
}
