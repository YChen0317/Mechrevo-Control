using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Pipes;
using System.Security.Principal;
using System.Threading;
using System.Threading.Tasks;

namespace MechrevoControl.Frontend
{
    public sealed class NamedPipeDeviceClient : IDeviceClient
    {
        private const int ConnectTimeoutMs = 4000;
        private const int RpcTimeoutMs = 6000;
        private const int WriteTimeoutMs = 32000;
        private const int HotkeyHeartbeatTimeoutMs = 18000;

        private readonly string _pipeName;
        private readonly RevisionTracker _tracker = new RevisionTracker();
        private readonly bool _readOnly;
        private readonly CancellationTokenSource _disposeCts = new CancellationTokenSource();
        private readonly object _stateGate = new object();
        private readonly object _loopGate = new object();

        private DeviceClientState _state;
        private CancellationTokenSource _cts;
        private volatile bool _statusActive = true;
        private SemaphoreSlim _statusWake;
        private CancellationTokenSource _statusSession;
        private Task _statusTask;
        private Task _hotkeyTask;
        private int _refreshRequested;
        private volatile bool _disposed;

        public event EventHandler<DeviceClientState> StateChanged;
        public event EventHandler<HotkeyEventData> HotkeyReceived;

        public NamedPipeDeviceClient()
            : this(IpcProtocol.DefaultPipeName)
        {
        }

        public NamedPipeDeviceClient(string pipeName, bool readOnly = false)
        {
            _readOnly = readOnly;
            _pipeName = string.IsNullOrEmpty(pipeName) ? IpcProtocol.DefaultPipeName : pipeName;
            _state = new DeviceClientState
            {
                IsDemo = false,
                SourceLabel = "实机服务 (" + _pipeName + ")",
                Phase = ConnectionPhase.Connecting,
                IsSnapshotStale = false,
                HotkeyStreamAvailable = false,
                HotkeyStreamReason = "等待连接"
            };
        }

        public DeviceClientState GetState()
        {
            lock (_stateGate)
            {
                return _state.Clone();
            }
        }

        public void Start()
        {
            lock (_loopGate)
            {
                if (_disposed || _cts != null)
                {
                    return;
                }
                _cts = new CancellationTokenSource();
                CancellationToken token = _cts.Token;
                var wake = new SemaphoreSlim(0, 1);
                _statusWake = wake;
                _statusTask = Task.Run(() => RunStatusSessionsAsync(wake, token));
                _hotkeyTask = Task.Run(() => HotkeyLoopAsync(token), token);
            }
        }

        public void SetStatusSubscriptionActive(bool active)
        {
            lock (_loopGate)
            {
                if (_disposed || _statusActive == active) return;
                _statusActive = active;
                if (!active && _statusSession != null) _statusSession.Cancel();
                if (active && _statusWake != null && _statusWake.CurrentCount == 0) _statusWake.Release();
            }
        }

        private async Task RunStatusSessionsAsync(SemaphoreSlim wake, CancellationToken stopping)
        {
            try
            {
                while (!stopping.IsCancellationRequested)
                {
                    CancellationTokenSource session = null;
                    lock (_loopGate)
                    {
                        if (_statusWake != wake) return;
                        if (_statusActive)
                        {
                            session = CancellationTokenSource.CreateLinkedTokenSource(stopping);
                            _statusSession = session;
                        }
                    }
                    if (session == null)
                    {
                        await wake.WaitAsync(stopping).ConfigureAwait(false);
                        continue;
                    }
                    try
                    {
                        await StatusLoopAsync(session.Token).ConfigureAwait(false);
                    }
                    finally
                    {
                        lock (_loopGate)
                        {
                            if (_statusSession == session) _statusSession = null;
                        }
                        session.Dispose();
                    }
                }
            }
            catch (OperationCanceledException) { }
            finally { wake.Dispose(); }
        }

        public void Stop()
        {
            CancellationTokenSource cts;
            Task statusTask;
            Task hotkeyTask;
            lock (_loopGate)
            {
                if (_cts == null)
                {
                    return;
                }
                cts = _cts;
                statusTask = _statusTask;
                hotkeyTask = _hotkeyTask;
                _cts = null;
                _statusWake = null;
                _statusSession = null;
                _statusTask = null;
                _hotkeyTask = null;
            }

            try
            {
                cts.Cancel();
            }
            catch
            {
            }

            try
            {
                Task.WaitAll(new Task[] { statusTask, hotkeyTask }, 1500);
            }
            catch
            {
            }
            Task.WhenAll(statusTask, hotkeyTask).ContinueWith(delegate { cts.Dispose(); }, TaskScheduler.Default);
        }

        public void Dispose()
        {
            if (_disposed)
            {
                return;
            }
            _disposed = true;
            try
            {
                _disposeCts.Cancel();
            }
            catch
            {
            }
            Stop();
            try
            {
                _disposeCts.Dispose();
            }
            catch
            {
            }
        }

        public async Task RefreshNowAsync(CancellationToken cancellationToken)
        {
            using (var linked = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken, _disposeCts.Token))
            {
                try
                {
                    await RefreshCapabilitiesAndSnapshotAsync(linked.Token).ConfigureAwait(false);
                }
                catch (OperationCanceledException)
                {
                    throw;
                }
                catch (Exception ex)
                {
                    linked.Token.ThrowIfCancellationRequested();
                    IpcError ipcErr = ToIpcError(ex);
                    MarkStale(Formatting.FormatIpcError(ipcErr.Code, ipcErr.Message), ipcErr, ConnectionPhase.Reconnecting);
                }
            }
        }

        public async Task<ModeSwitchResult> SetPerformanceModeAsync(string targetMode, CancellationToken cancellationToken)
        {
            if (_disposed)
            {
                return new ModeSwitchResult
                {
                    Success = false,
                    ErrorCode = "ServiceOffline",
                    ErrorMessage = "客户端已关闭。"
                };
            }
            if (!string.Equals(targetMode, "balanced", StringComparison.Ordinal) &&
                !string.Equals(targetMode, "performance", StringComparison.Ordinal))
            {
                return new ModeSwitchResult
                {
                    Success = false,
                    ErrorCode = "InvalidRequest",
                    ErrorMessage = "仅支持 balanced 或 performance 档位。"
                };
            }

            DeviceSnapshot before = GetState().Snapshot;
            using (var linked = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken, _disposeCts.Token))
            {
                CancellationToken ct = linked.Token;
                if (_readOnly) return new ModeSwitchResult { ErrorCode = "AccessDenied", ErrorMessage = "诊断模式只读。" };
                return await SessionEntry.ControlWrite(_pipeName, async delegate
                {
                    ParsedIpcResponse response = null;
                    IpcError caughtErr = null;
                    bool caughtTimeout = false;
                    bool caughtOffline = false;
                    try
                    {
                        // Single attempt only: never auto-retry a write whose outcome is unknown.
                        response = await SendRequestWithParamsAsync("setPerformanceMode", new Dictionary<string, object> { { "mode", targetMode } }, WriteTimeoutMs, ct, before).ConfigureAwait(false);
                    }
                    catch (TimeoutException ex)
                    {
                        caughtTimeout = true;
                        caughtErr = new IpcError { Code = "Timeout", Message = ex.Message };
                    }
                    catch (OperationCanceledException)
                    {
                        throw;
                    }
                    catch (Exception ex)
                    {
                        caughtErr = ToIpcError(ex);
                        caughtOffline = string.Equals(caughtErr.Code, "ServiceOffline", StringComparison.Ordinal);
                    }

                    if (caughtTimeout)
                    {
                        await TryQuietRefreshAfterErrorAsync(caughtErr, ct).ConfigureAwait(false);
                        return new ModeSwitchResult
                        {
                            Success = false,
                            ErrorCode = "Timeout",
                            ErrorMessage = Formatting.FormatIpcError("Timeout", caughtErr.Message),
                            OutcomeUnknown = true
                        };
                    }
                    if (caughtErr != null)
                    {
                        if (caughtOffline)
                        {
                            MarkStale("切档期间服务连接中断，保留最后确认快照", caughtErr, ConnectionPhase.Reconnecting);
                        }
                        else
                        {
                            await TryQuietRefreshAfterErrorAsync(caughtErr, ct).ConfigureAwait(false);
                        }
                        return new ModeSwitchResult
                        {
                            Success = false,
                            ErrorCode = caughtErr.Code,
                            ErrorMessage = Formatting.FormatIpcError(caughtErr.Code, caughtErr.Message),
                            OutcomeUnknown = caughtOffline
                        };
                    }

                    if (response.Error != null)
                    {
                        await TryQuietRefreshAfterErrorAsync(response.Error, ct).ConfigureAwait(false);
                        return new ModeSwitchResult
                        {
                            Success = false,
                            ErrorCode = response.Error.Code,
                            ErrorMessage = Formatting.FormatIpcError(response.Error.Code, response.Error.Message),
                            OutcomeUnknown = string.Equals(response.Error.Code, "Timeout", StringComparison.Ordinal)
                        };
                    }

                    string confirmedMode = IpcProtocol.ToStringOrNull(IpcProtocol.GetValue(response.Result, "mode"));
                    bool refreshOk = false;
                    try
                    {
                        await RefreshCapabilitiesAndSnapshotAsync(ct).ConfigureAwait(false);
                        refreshOk = true;
                    }
                    catch
                    {
                    }

                    string effectiveMode = confirmedMode;
                    if (refreshOk)
                    {
                        DeviceSnapshot currentSnap = GetState().Snapshot;
                        if (currentSnap != null && !string.IsNullOrEmpty(currentSnap.Mode))
                        {
                            effectiveMode = currentSnap.Mode;
                        }
                    }

                    if (string.Equals(effectiveMode, targetMode, StringComparison.Ordinal))
                    {
                        return new ModeSwitchResult
                        {
                            Success = true,
                            ConfirmedMode = effectiveMode
                        };
                    }

                    return new ModeSwitchResult
                    {
                        Success = false,
                        ConfirmedMode = effectiveMode,
                        ErrorCode = "ReadbackMismatch",
                        ErrorMessage = string.Format("请求切换到 {0}，固件读回为 {1}。",
                            Formatting.FormatMode(targetMode),
                            Formatting.FormatMode(effectiveMode))
                    };
                }, new ModeSwitchResult { ErrorCode = "Busy", ErrorMessage = SessionEntry.BusyMessage }, ct).ConfigureAwait(false);
            }
        }

        private async Task<ParsedIpcResponse> WriteExtensionAsync(string method, System.Collections.Generic.Dictionary<string, object> args, CancellationToken cancellationToken, Func<bool> canSubmit = null)
        {
            DeviceSnapshot before = GetState().Snapshot;
            using (var linked = CancellationTokenSource.CreateLinkedTokenSource(cancellationToken, _disposeCts.Token))
            {
                CancellationToken ct = linked.Token;
                if (_readOnly) return new ParsedIpcResponse { Error = new IpcError { Code = "AccessDenied", Message = "诊断模式只读。" } };
                return await SessionEntry.ControlWrite(_pipeName, async delegate
                {
                    if (canSubmit != null && !canSubmit())
                        return new ParsedIpcResponse { Error = new IpcError { Code = "CapabilityUnavailable", Message = "策略状态或写入能力已变化，请刷新后重试。" } };
                    ParsedIpcResponse response = null; IpcError caught = null;
                    try { response = await SendRequestWithParamsAsync(method, args, WriteTimeoutMs, ct, before).ConfigureAwait(false); }
                    catch (OperationCanceledException) { throw; }
                    catch (Exception ex) { caught = ToIpcError(ex); if (ex is TimeoutException) caught.Code = "Timeout"; }
                    if (caught != null) { await TryQuietRefreshAfterErrorAsync(caught, ct).ConfigureAwait(false); return new ParsedIpcResponse { Error = caught }; }
                    if (response.Error != null)
                    {
                        await TryQuietRefreshAfterErrorAsync(response.Error, ct).ConfigureAwait(false);
                        return response;
                    }
                    try { await RefreshCapabilitiesAndSnapshotAsync(ct).ConfigureAwait(false); }
                    catch (Exception ex)
                    {
                        bool confirmed = method == "setDailySmooth"
                            ? IpcProtocol.ToNullableBool(IpcProtocol.GetValue(response.Result, "dailySmooth")) == (bool)args["enabled"]
                            : IpcProtocol.ToStringOrNull(IpcProtocol.GetValue(response.Result, "policy")) == (string)args["policy"] &&
                              IpcProtocol.ToNullableBool(IpcProtocol.GetValue(response.Result, "smartOnBattery")) == (bool)args["smartOnBattery"];
                        UpdateState(s =>
                        {
                            s.WriteConfirmedSnapshotPending = confirmed;
                            s.IsSnapshotStale = s.Snapshot != null;
                            s.Phase = ConnectionPhase.Reconnecting;
                            s.StaleReason = confirmed ? "写入已确认，快照待核对。" : "快照待核对。";
                            s.LastError = ToIpcError(ex);
                        });
                    }
                    return response;
                }, new ParsedIpcResponse { Error = new IpcError { Code = "Busy", Message = SessionEntry.BusyMessage } }, ct).ConfigureAwait(false);
            }
        }
        public async Task<PolicySwitchResult> SetPerformancePolicyAsync(string policy, bool smartOnBattery, CancellationToken ct)
        {
            if (policy != "manual" && policy != "smart") return new PolicySwitchResult { ErrorCode = "InvalidRequest", ErrorMessage = "策略无效" };
            var args = new System.Collections.Generic.Dictionary<string, object>(); args["policy"] = policy; args["smartOnBattery"] = smartOnBattery;
            DeviceSnapshot before = GetState().Snapshot;
            ParsedIpcResponse response = await WriteExtensionAsync("setPerformancePolicy", args, ct, delegate
            {
                DeviceClientState latest = GetState();
                return before != null && latest.PolicyBatteryTarget(smartOnBattery).HasValue &&
                    latest.Snapshot.InstanceId == before.InstanceId && latest.Snapshot.DeviceGeneration == before.DeviceGeneration &&
                    latest.Snapshot.Policy == before.Policy && latest.Snapshot.SmartOnBattery == before.SmartOnBattery;
            }).ConfigureAwait(false);
            if (response.Error != null) return new PolicySwitchResult { ErrorCode = response.Error.Code, ErrorMessage = Formatting.FormatIpcError(response.Error.Code, response.Error.Message), OutcomeUnknown = response.Error.Code == "Timeout" || response.Error.Code == "ServiceOffline" };
            string actual = IpcProtocol.ToStringOrNull(IpcProtocol.GetValue(response.Result, "policy"));
            bool? battery = IpcProtocol.ToNullableBool(IpcProtocol.GetValue(response.Result, "smartOnBattery"));
            return new PolicySwitchResult { Success = actual == policy && battery == smartOnBattery, Policy = actual, SmartOnBattery = battery, Mode = IpcProtocol.ToStringOrNull(IpcProtocol.GetValue(response.Result, "mode")), ErrorCode = actual == policy && battery == smartOnBattery ? null : "ReadbackMismatch" };
        }
        public async Task<DailySmoothResult> SetDailySmoothAsync(bool enabled, CancellationToken ct)
        {
            var args = new System.Collections.Generic.Dictionary<string, object>(); args["enabled"] = enabled;
            ParsedIpcResponse response = await WriteExtensionAsync("setDailySmooth", args, ct).ConfigureAwait(false);
            if (response.Error != null) return new DailySmoothResult { ErrorCode = response.Error.Code, ErrorMessage = Formatting.FormatIpcError(response.Error.Code, response.Error.Message), OutcomeUnknown = response.Error.Code == "Timeout" || response.Error.Code == "ServiceOffline" };
            bool? actual = IpcProtocol.ToNullableBool(IpcProtocol.GetValue(response.Result, "dailySmooth"));
            return new DailySmoothResult { Success = actual == enabled, DailySmooth = actual, ErrorCode = actual == enabled ? null : "ReadbackMismatch" };
        }

        private async Task TryQuietRefreshAfterErrorAsync(IpcError err, CancellationToken cancellationToken)
        {
            UpdateState(s =>
            {
                s.LastError = err;
            });
            try
            {
                await RefreshCapabilitiesAndSnapshotAsync(cancellationToken).ConfigureAwait(false);
            }
            catch (Exception refreshEx)
            {
                IpcError refreshErr = ToIpcError(refreshEx);
                if (string.Equals(refreshErr.Code, "ServiceOffline", StringComparison.Ordinal))
                {
                    MarkStale("服务已断开，正在显示最后一次确认的快照", refreshErr, ConnectionPhase.Reconnecting);
                }
            }
        }

        private async Task StatusLoopAsync(CancellationToken ct)
        {
            int[] backoffMs = new int[] { 1000, 2000, 3000, 5000 };
            int attempt = 0;

            while (!ct.IsCancellationRequested)
            {
                NamedPipeClientStream pipe = null;
                CancellationTokenRegistration reg = default(CancellationTokenRegistration);
                try
                {
                    UpdateState(s =>
                    {
                        if (s.Snapshot == null && s.Phase != ConnectionPhase.Connected)
                        {
                            s.Phase = ConnectionPhase.Connecting;
                        }
                        else if (s.IsSnapshotStale)
                        {
                            s.Phase = ConnectionPhase.Reconnecting;
                        }
                    });

                    await RefreshCapabilitiesAndSnapshotAsync(ct).ConfigureAwait(false);

                    pipe = CreatePipeClient();
                    reg = ct.Register(delegate { DisposeQuietly(pipe); });
                    await pipe.ConnectAsync(ConnectTimeoutMs, ct).ConfigureAwait(false);

                    using (var reader = new StreamReader(pipe, IpcProtocol.Utf8NoBom, false, 4096, true))
                    using (var writer = new StreamWriter(pipe, IpcProtocol.Utf8NoBom, 4096, true))
                    {
                        writer.AutoFlush = true;
                        writer.NewLine = "\n";

                        string requestId = Guid.NewGuid().ToString("N");
                        string reqLine = IpcProtocol.SerializeRequest(requestId, "subscribeStatus", null);
                        await writer.WriteAsync(reqLine).ConfigureAwait(false);
                        await writer.FlushAsync().ConfigureAwait(false);

                        string ackLine = await ReadLineWithTimeoutAsync(reader, RpcTimeoutMs, ct).ConfigureAwait(false);
                        ParsedIpcResponse ack = IpcProtocol.ParseResponse(ackLine, requestId);
                        if (ack.Error != null)
                        {
                            throw new PipeIpcException(ack.Error.Code, ack.Error.Message);
                        }

                        attempt = 0;
                        UpdateState(s =>
                        {
                            s.Phase = ConnectionPhase.Connected;
                            s.LastError = null;
                        });

                        // Catch up once right after subscribing so we never miss transitions between getSnapshot and subscribeStatus.
                        await RefreshCapabilitiesAndSnapshotAsync(ct).ConfigureAwait(false);

                        while (!ct.IsCancellationRequested && pipe.IsConnected)
                        {
                            string line = await reader.ReadLineAsync().ConfigureAwait(false);
                            ct.ThrowIfCancellationRequested();
                            if (line == null)
                            {
                                break;
                            }
                            if (line.Length == 0)
                            {
                                continue;
                            }

                            ParsedIpcEvent evt = IpcProtocol.ParseEvent(line);
                            if (evt != null && string.Equals(evt.EventName, "status", StringComparison.Ordinal) && evt.Snapshot != null)
                            {
                                bool needsCaps;
                                if (TryApplySnapshot(evt.Snapshot, null, out needsCaps) && needsCaps)
                                {
                                    ScheduleBackgroundCapabilitiesRefresh(ct);
                                }
                            }
                        }
                    }

                    if (!ct.IsCancellationRequested)
                    {
                        MarkStale("状态订阅连接已中断，保留最后确认快照并准备重连",
                            new IpcError { Code = "ServiceOffline", Message = "Status stream closed" },
                            ConnectionPhase.Reconnecting);
                    }
                }
                catch (OperationCanceledException)
                {
                    break;
                }
                catch (Exception ex)
                {
                    if (ct.IsCancellationRequested) break;
                    IpcError err = ToIpcError(ex);
                    MarkStale("无法连接本机服务：" + Formatting.FormatIpcError(err.Code, err.Message),
                        err,
                        attempt >= 2 ? ConnectionPhase.Disconnected : ConnectionPhase.Reconnecting);
                }
                finally
                {
                    reg.Dispose();
                    DisposeQuietly(pipe);
                }

                if (ct.IsCancellationRequested)
                {
                    break;
                }

                int delay = backoffMs[Math.Min(attempt, backoffMs.Length - 1)];
                attempt++;
                try
                {
                    await Task.Delay(delay, ct).ConfigureAwait(false);
                }
                catch (OperationCanceledException)
                {
                    break;
                }
            }
        }

        private async Task HotkeyLoopAsync(CancellationToken ct)
        {
            int[] backoffMs = new int[] { 1500, 3000, 5000 };
            int attempt = 0;

            while (!ct.IsCancellationRequested)
            {
                bool checkService = false;
                bool sourceUnavailable = false;
                NamedPipeClientStream pipe = null;
                CancellationTokenRegistration reg = default(CancellationTokenRegistration);
                try
                {
                    pipe = CreatePipeClient();
                    reg = ct.Register(delegate { DisposeQuietly(pipe); });
                    await pipe.ConnectAsync(ConnectTimeoutMs, ct).ConfigureAwait(false);

                    using (var reader = new StreamReader(pipe, IpcProtocol.Utf8NoBom, false, 4096, true))
                    using (var writer = new StreamWriter(pipe, IpcProtocol.Utf8NoBom, 4096, true))
                    {
                        writer.AutoFlush = true;
                        writer.NewLine = "\n";

                        string requestId = Guid.NewGuid().ToString("N");
                        string reqLine = IpcProtocol.SerializeRequest(requestId, "subscribeHotkey", null);
                        await writer.WriteAsync(reqLine).ConfigureAwait(false);
                        await writer.FlushAsync().ConfigureAwait(false);

                        string ackLine = await ReadLineWithTimeoutAsync(reader, RpcTimeoutMs, ct).ConfigureAwait(false);
                        ParsedIpcResponse ack = IpcProtocol.ParseResponse(ackLine, requestId);
                        if (ack.Error != null)
                        {
                            throw new PipeIpcException(ack.Error.Code, ack.Error.Message);
                        }

                        await RefreshCapabilitiesAndSnapshotAsync(ct).ConfigureAwait(false);
                        attempt = 0;
                        UpdateState(s =>
                        {
                            s.HotkeyStreamAvailable = true;
                            s.HotkeyStreamReason = null;
                        });

                        while (!ct.IsCancellationRequested && pipe.IsConnected)
                        {
                            string line = await ReadLineWithTimeoutAsync(reader, HotkeyHeartbeatTimeoutMs, ct).ConfigureAwait(false);
                            if (line == null)
                            {
                                break;
                            }
                            if (line.Length == 0)
                            {
                                continue;
                            }

                            ParsedIpcEvent evt = IpcProtocol.ParseEvent(line);
                            if (evt == null)
                            {
                                continue;
                            }

                            if (string.Equals(evt.EventName, "hotkey", StringComparison.Ordinal) && evt.Hotkey != null)
                            {
                                bool gapDetected;
                                if (_tracker.AcceptHotkey(evt.InstanceId, evt.Revision, out gapDetected))
                                {
                                    UpdateState(s =>
                                    {
                                        s.HotkeyStreamAvailable = true;
                                        s.HotkeyStreamReason = null;
                                    });
                                    if (gapDetected) await RefreshCapabilitiesAndSnapshotAsync(ct).ConfigureAwait(false);
                                    RaiseHotkeyReceived(evt.Hotkey);
                                }
                            }
                            else if (string.Equals(evt.EventName, "hotkeyHeartbeat", StringComparison.Ordinal) && evt.Heartbeat != null)
                            {
                                _tracker.AcceptHotkeyHeartbeat(evt.InstanceId, evt.Revision);
                                bool available = evt.Heartbeat.Available;
                                UpdateState(s =>
                                {
                                    s.HotkeyStreamAvailable = available;
                                    s.HotkeyStreamReason = available ? null : "服务报告固件热键源暂不可用";
                                });
                                if (!available)
                                {
                                    sourceUnavailable = true;
                                    break;
                                }
                            }
                        }
                    }

                    if (!ct.IsCancellationRequested && !sourceUnavailable)
                        throw new IOException("Hotkey pipe closed.");
                }
                catch (OperationCanceledException)
                {
                    break;
                }
                catch (Exception ex)
                {
                    if (ct.IsCancellationRequested) break;
                    IpcError err = ToIpcError(ex);
                    checkService = err.Code == "ServiceOffline" ||
                        (err.Code == "CapabilityUnavailable" && GetState().IsSnapshotStale);
                    UpdateState(s =>
                    {
                        s.HotkeyStreamAvailable = false;
                        s.HotkeyStreamReason = Formatting.FormatIpcError(err.Code, err.Message);
                    });
                }
                finally
                {
                    reg.Dispose();
                    DisposeQuietly(pipe);
                }

                if (checkService && !_statusActive && !ct.IsCancellationRequested)
                    await CheckStandbyConnectionAsync(ct).ConfigureAwait(false);

                if (ct.IsCancellationRequested)
                {
                    break;
                }

                int delay = backoffMs[Math.Min(attempt, backoffMs.Length - 1)];
                attempt++;
                try
                {
                    await Task.Delay(delay, ct).ConfigureAwait(false);
                }
                catch (OperationCanceledException)
                {
                    break;
                }
            }
        }

        private async Task CheckStandbyConnectionAsync(CancellationToken ct)
        {
            try
            {
                DeviceSnapshot snap = await FetchSnapshotAsync(ct).ConfigureAwait(false);
                if (ct.IsCancellationRequested || _statusActive) return;
                bool needsCaps;
                if (TryApplySnapshot(snap, null, out needsCaps, true) && needsCaps)
                    ScheduleBackgroundCapabilitiesRefresh(ct);
            }
            catch (Exception ex)
            {
                IpcError err = ToIpcError(ex);
                if (!ct.IsCancellationRequested && !_statusActive && err.Code == "ServiceOffline")
                    MarkStale("服务已断开，正在显示最后一次确认的快照", err, ConnectionPhase.Reconnecting);
            }
        }

        private void ScheduleBackgroundCapabilitiesRefresh(CancellationToken ct)
        {
            if (Interlocked.CompareExchange(ref _refreshRequested, 1, 0) != 0)
            {
                return;
            }
            Task.Run(async () =>
            {
                try
                {
                    DeviceCapabilities caps = await FetchCapabilitiesAsync(ct).ConfigureAwait(false);
                    UpdateState(s => { s.Capabilities = caps; });
                }
                catch
                {
                }
                finally
                {
                    Interlocked.Exchange(ref _refreshRequested, 0);
                }
            });
        }

        private async Task RefreshCapabilitiesAndSnapshotAsync(CancellationToken ct)
        {
            DeviceCapabilities caps = await FetchCapabilitiesAsync(ct).ConfigureAwait(false);
            DeviceSnapshot snap = await FetchSnapshotAsync(ct).ConfigureAwait(false);
            ct.ThrowIfCancellationRequested();

            bool unused;
            TryApplySnapshot(snap, caps, out unused);
        }

        private async Task<DeviceCapabilities> FetchCapabilitiesAsync(CancellationToken ct)
        {
            ParsedIpcResponse response = await SendRequestWithParamsAsync("getCapabilities", null, RpcTimeoutMs, ct).ConfigureAwait(false);
            if (response.Error != null)
            {
                throw new PipeIpcException(response.Error.Code, response.Error.Message);
            }
            return IpcProtocol.ParseCapabilities(response.Result);
        }

        private async Task<DeviceSnapshot> FetchSnapshotAsync(CancellationToken ct)
        {
            ParsedIpcResponse response = await SendRequestWithParamsAsync("getSnapshot", null, RpcTimeoutMs, ct).ConfigureAwait(false);
            if (response.Error != null)
            {
                throw new PipeIpcException(response.Error.Code, response.Error.Message);
            }
            return IpcProtocol.ParseSnapshot(response.Result);
        }

        private static bool SameControls(DeviceSnapshot expected, DeviceSnapshot current)
        {
            return expected != null && current != null && !String.IsNullOrEmpty(expected.InstanceId) &&
                current.InstanceId == expected.InstanceId && current.DeviceGeneration == expected.DeviceGeneration &&
                current.Revision >= expected.Revision && current.Mode == expected.Mode &&
                current.Policy == expected.Policy && current.SmartOnBattery == expected.SmartOnBattery &&
                current.DailySmooth == expected.DailySmooth;
        }

        private static async Task<ParsedIpcResponse> ExchangeAsync(StreamReader reader, StreamWriter writer,
            string method, Dictionary<string, object> args, int timeout, CancellationToken ct)
        {
            string id = Guid.NewGuid().ToString("N");
            string req = IpcProtocol.SerializeRequestWithParams(id, method, args);
            ct.ThrowIfCancellationRequested();
            await writer.WriteAsync(req).ConfigureAwait(false);
            await writer.FlushAsync().ConfigureAwait(false);
            string line = await ReadLineWithTimeoutAsync(reader, timeout, ct).ConfigureAwait(false);
            if (line == null) throw new IOException("Pipe closed before response arrived.");
            return IpcProtocol.ParseResponse(line, id);
        }

        private async Task<ParsedIpcResponse> SendRequestWithParamsAsync(string method,
            Dictionary<string, object> args, int readTimeoutMs, CancellationToken ct, DeviceSnapshot before = null)
        {
            NamedPipeClientStream pipe = null;
            CancellationTokenRegistration reg = default(CancellationTokenRegistration);
            try
            {
                pipe = CreatePipeClient();
                reg = ct.Register(delegate { DisposeQuietly(pipe); });
                await pipe.ConnectAsync(ConnectTimeoutMs, ct).ConfigureAwait(false);

                using (var reader = new StreamReader(pipe, IpcProtocol.Utf8NoBom, false, 4096, true))
                using (var writer = new StreamWriter(pipe, IpcProtocol.Utf8NoBom, 4096, true))
                {
                    writer.AutoFlush = true;
                    writer.NewLine = "\n";

                    if (method != "getSnapshot" && method != "getCapabilities")
                    {
                        // Check the original user intent on this connection immediately before its one write.
                        string key = method == "setPerformanceMode" ? "mode" : method == "setPerformancePolicy" ? "policy" :
                            method == "setDailySmooth" ? "dailySmooth" : null;
                        var rejected = new ParsedIpcResponse { Error = new IpcError { Code = "CapabilityUnavailable",
                            Message = "控制状态或写入能力已变化，请刷新后重试。" } };
                        if (key == null || before == null || !GetState().CanWrite(key)) return rejected;
                        var check = await ExchangeAsync(reader, writer, "getSnapshot", null, RpcTimeoutMs, ct).ConfigureAwait(false);
                        if (check.Error != null) return rejected;
                        DeviceSnapshot fresh = IpcProtocol.ParseSnapshot(check.Result);
                        DeviceClientState latest = GetState();
                        if (!latest.CanWrite(key) || !SameControls(before, latest.Snapshot) ||
                            !SameControls(latest.Snapshot, fresh) || !fresh.TimestampUtc.HasValue ||
                            (key == "mode" && fresh.Mode != "balanced" && fresh.Mode != "performance") ||
                            (key == "dailySmooth" && !fresh.DailySmooth.HasValue)) return rejected;
                    }
                    return await ExchangeAsync(reader, writer, method, args, readTimeoutMs, ct).ConfigureAwait(false);
                }
            }
            finally
            {
                reg.Dispose();
                DisposeQuietly(pipe);
            }
        }

        private NamedPipeClientStream CreatePipeClient()
        {
#if ISOLATED_TESTS
            if (!System.Text.RegularExpressions.Regex.IsMatch(_pipeName,
                @"\AMechrevo\.Control\.(?:v1\.)?(?:Standby|Test)\.[0-9a-f]{32}\z"))
                throw new InvalidOperationException("The test client requires a private mock pipe.");
#endif
            return new NamedPipeClientStream(
                ".",
                _pipeName,
                PipeAccessRights.ReadWrite | PipeAccessRights.Synchronize,
                PipeOptions.Asynchronous,
                TokenImpersonationLevel.Identification,
                HandleInheritability.None);
        }

        private static async Task<string> ReadLineWithTimeoutAsync(StreamReader reader, int timeoutMs, CancellationToken ct)
        {
            Task<string> readTask = reader.ReadLineAsync();
            Task delayTask = Task.Delay(timeoutMs, ct);
            Task completed = await Task.WhenAny(readTask, delayTask).ConfigureAwait(false);
            if (completed == delayTask)
            {
                ct.ThrowIfCancellationRequested();
                throw new TimeoutException("Timed out waiting for IPC message.");
            }
            return await readTask.ConfigureAwait(false);
        }

        private bool TryApplySnapshot(DeviceSnapshot snap, DeviceCapabilities caps, out bool needsCapabilitiesRefresh, bool confirmedByRpc = false)
        {
            needsCapabilitiesRefresh = false;
            bool accepted = false;
            DeviceClientState copy = null;

            lock (_stateGate)
            {
                accepted = _tracker.AcceptStatus(snap, out needsCapabilitiesRefresh);
                if (caps != null)
                {
                    _state.Capabilities = caps;
                }
                if (accepted)
                {
                    _state.Snapshot = snap;
                    _state.Phase = ConnectionPhase.Connected;
                    _state.IsSnapshotStale = false;
                    _state.WriteConfirmedSnapshotPending = false;
                    _state.StaleReason = null;
                    _state.LastError = null;
                    _state.LastConfirmedAtUtc = DateTime.UtcNow;
                    copy = _state.Clone();
                }
                else if (caps != null || confirmedByRpc)
                {
                    DeviceSnapshot current = _state.Snapshot;
                    if (current != null && current.InstanceId == snap.InstanceId && current.Revision == snap.Revision &&
                        current.DeviceGeneration == snap.DeviceGeneration)
                    {
                        _state.Phase = ConnectionPhase.Connected;
                        if (!current.TimestampUtc.HasValue || snap.TimestampUtc >= current.TimestampUtc)
                            _state.Snapshot = snap;
                        _state.IsSnapshotStale = false;
                        _state.WriteConfirmedSnapshotPending = false;
                        _state.StaleReason = null;
                        _state.LastError = null;
                        _state.LastConfirmedAtUtc = DateTime.UtcNow;
                    }
                    copy = _state.Clone();
                }
            }

            if (copy != null)
            {
                EventHandler<DeviceClientState> handler = StateChanged;
                if (handler != null)
                {
                    handler(this, copy);
                }
            }
            return accepted;
        }

        private void MarkStale(string reason, IpcError error, ConnectionPhase phase)
        {
            UpdateState(s =>
            {
                s.Phase = phase;
                s.IsSnapshotStale = s.Snapshot != null;
                s.StaleReason = s.Snapshot != null ? reason : null;
                s.LastError = error;
            });
        }

        private void UpdateState(Action<DeviceClientState> mutator)
        {
            DeviceClientState copy;
            lock (_stateGate)
            {
                mutator(_state);
                copy = _state.Clone();
            }
            EventHandler<DeviceClientState> handler = StateChanged;
            if (handler != null)
            {
                handler(this, copy);
            }
        }

        private void RaiseHotkeyReceived(HotkeyEventData evt)
        {
            EventHandler<HotkeyEventData> handler = HotkeyReceived;
            if (handler != null)
            {
                handler(this, evt);
            }
        }

        private static IpcError ToIpcError(Exception ex)
        {
            var ipcEx = ex as PipeIpcException;
            if (ipcEx != null)
            {
                return new IpcError { Code = ipcEx.Code, Message = ipcEx.Message };
            }
            if (ex is UnauthorizedAccessException)
            {
                return new IpcError { Code = "AccessDenied", Message = ex.Message };
            }
            if (ex is TimeoutException || ex is IOException)
            {
                return new IpcError { Code = "ServiceOffline", Message = ex.Message };
            }
            return new IpcError { Code = "ServiceOffline", Message = ex.GetBaseException().Message };
        }

        private static void DisposeQuietly(IDisposable disposable)
        {
            if (disposable == null)
            {
                return;
            }
            try
            {
                disposable.Dispose();
            }
            catch
            {
            }
        }

        private sealed class PipeIpcException : Exception
        {
            public string Code { get; private set; }

            public PipeIpcException(string code, string message)
                : base(string.IsNullOrEmpty(message) ? code : message)
            {
                Code = string.IsNullOrEmpty(code) ? "ServiceOffline" : code;
            }
        }
    }
}
