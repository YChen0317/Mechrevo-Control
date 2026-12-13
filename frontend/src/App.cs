using System;
using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Threading;
using Microsoft.Win32;
using Forms = System.Windows.Forms;

namespace MechrevoControl.Frontend
{
    public static class Program
    {
        private const int MaxPowerSamples = 60;

        [STAThread]
        public static int Main(string[] args)
        {
            try
            {
                if (!SessionEntry.AllowStart(args, SessionEntry.ReadElevationType))
                {
                    MessageBox.Show("机械革命控制台请以普通用户权限运行，无需管理员权限。");
                    return 1;
                }
            }
            catch (Exception ex)
            {
                MessageBox.Show("无法确认当前权限：" + ex.Message);
                return 1;
            }
            // Avoid loading Intel/GPU D3D9 shader compiler DLLs (~80-120 MB private WS) for a lightweight utility UI.
            RenderOptions.ProcessRenderMode = RenderMode.SoftwareOnly;

            SessionOptions options = SessionOptions.Parse(args);
            if (options == null) return 2;
            try { return Run(options, UserPreferences.GetDefaultPath()); }
            catch (TimeoutException ex)
            {
                MessageBox.Show(ex.Message, "机械革命控制台", MessageBoxButton.OK, MessageBoxImage.Warning);
                return 4;
            }
        }

        internal static int Run(SessionOptions options, string prefsPath)
        {
            bool isDemo = options.Demo;
            string pipeName = options.Pipe;
            var native = new TraySession(pipeName);
            string instanceSuffix = options.InstanceSuffix;
            bool managed = options.HostedByTray(native.Running);
            bool hostedByTray = managed || options.ReadOnly; // Diagnostics also run window-only, without a host.
            Action confirmOpen = delegate
            {
                if (options.OpenToken != null)
                    SessionEntry.Signal(@"Local\MechrevoControl.Frontend.Opened." + options.OpenToken);
            };
            using (var instance = FrontendInstance.Claim(instanceSuffix, managed, legacySuffix: options.LegacySuffix))
            using (var changed = instance == null || isDemo || options.ReadOnly ? null :
                new EventWaitHandle(false, EventResetMode.AutoReset, native.ChangedName))
            {
                if (instance == null)
                {
                    confirmOpen();
                    return 0;
                }
                if (managed && options.Minimized && !options.WindowOnly) return 0;
                // Close the gap between the first probe and publication of TrayChanged.
                if (changed != null && native.Running()) hostedByTray = true;
                var app = new Application();
                app.ShutdownMode = ShutdownMode.OnExplicitShutdown;

                UserPreferences prefs = isDemo
                    ? new UserPreferences { OsdEnabled = true, CloseToTray = true, ShowCpuFrequency = true }
                    : UserPreferences.Load(prefsPath);

                IDeviceClient client = isDemo
                    ? (IDeviceClient)new DemoDeviceClient()
                    : (IDeviceClient)new NamedPipeDeviceClient(pipeName, options.ReadOnly);

                var tray = hostedByTray ? null : new TrayManager(isDemo, prefs.OsdEnabled);
                var winKeyLocker = hostedByTray ? null : new WinKeyLocker();
                MainWindow mainWindow = null;
                OsdWindow osdWindow = null;
                Rect savedBounds = Rect.Empty;
                int savedPage = 0;
                bool savedMaximized = false;
                Action requestTrayProbe = null;
                bool probePending = false, probing = false;

                var powerHistory = new Queue<double>();
                DateTime lastSampleUtc = DateTime.MinValue;
                HotkeyEventData lastHotkey = null;
                var trayModeOverride = new TrayModeOverride();
                long hotkeySequence = 0;
                bool trayBusy = false;
                bool isShuttingDown = false;
                var shutdownCts = new CancellationTokenSource();
                CancellationToken shutdownToken = shutdownCts.Token;
                bool trayHintShown = false;

                Action refreshTray = delegate
                {
                    if (hostedByTray) return;
                    DeviceClientState state = client.GetState();
                    trayModeOverride.Apply(state);
                    if (mainWindow != null) mainWindow.SetTrayBusy(trayBusy);
                    tray.UpdateState(state, prefs.OsdEnabled, trayBusy || (mainWindow != null && mainWindow.BackendBusy));
                };

                Action<HotkeyEventData> showOsd = delegate(HotkeyEventData evt)
                {
                    if (hostedByTray || shutdownToken.IsCancellationRequested || !prefs.OsdEnabled) return;
                    if (osdWindow == null) osdWindow = new OsdWindow();
                    osdWindow.ShowHotkey(evt, isDemo, prefs.OsdDurationMs);
                };

                // The dispatcher owns pending/work. Coalesce notifications while a display change is in flight.
                CancellationTokenSource powerWork = null;
                bool powerPending = false;
                long powerSequence = 0;
                Forms.PowerLineStatus? lastPowerLine = null;
                Action requestPowerRefresh = async delegate
                {
                    powerPending = !isShuttingDown && !isDemo && !hostedByTray && prefs.AutoRefreshByPower && lastPowerLine.HasValue;
                    if (powerPending) powerSequence = SessionHardware.ReserveRefreshRate();
                    if (powerWork != null)
                    {
                        if (!powerPending) powerWork.Cancel();
                        return;
                    }
                    while (powerPending)
                    {
                        powerPending = false;
                        long sequence = powerSequence;
                        bool isOnAc = lastPowerLine == Forms.PowerLineStatus.Online;
                        using (var work = CancellationTokenSource.CreateLinkedTokenSource(shutdownToken))
                        {
                            powerWork = work;
                            try
                            {
                                RefreshRateResult result = await Task.Run(() => SessionHardware.ApplyAutoRefreshRateIfNeeded(isOnAc, sequence, work.Token), work.Token);
                                work.Token.ThrowIfCancellationRequested();
                                if (result != null && result.Ok && result.ConfirmedHz.HasValue)
                                {
                                    showOsd(new HotkeyEventData { Action = "refreshRate", State = result.ConfirmedHz.Value + " Hz", SessionMeasured = true });
                                    if (mainWindow != null) await mainWindow.RefreshSessionAsync();
                                }
                            }
                            catch (OperationCanceledException) { }
                            finally { powerWork = null; }
                        }
                    }
                };
                Action<bool> observePower = delegate(bool force)
                {
                    if (hostedByTray || isShuttingDown || isDemo || native.Running()) return;
                    Forms.PowerLineStatus line = Forms.SystemInformation.PowerStatus.PowerLineStatus;
                    if (line == Forms.PowerLineStatus.Unknown)
                    {
                        if (force && !prefs.AutoRefreshByPower) requestPowerRefresh();
                        return;
                    }
                    if (!force && line == lastPowerLine) return;
                    lastPowerLine = line;
                    requestPowerRefresh();
                };
                PowerModeChangedEventHandler powerModeChanged = delegate(object sender, PowerModeChangedEventArgs e)
                {
                    if (e.Mode == PowerModes.StatusChange && !shutdownToken.IsCancellationRequested)
                        app.Dispatcher.BeginInvoke(DispatcherPriority.Background, new Action(() => observePower(false)));
                };

                RegisteredWaitHandle waitHandle = null, trayChanged = null;
                SessionExit exitEvent = null;
                int cleanupDone = 0;
                Action cleanup = delegate
                {
                    if (Interlocked.Exchange(ref cleanupDone, 1) != 0) return;
                    instance.BeginClose();
                    isShuttingDown = true;
                    if (!isDemo && !hostedByTray) SystemEvents.PowerModeChanged -= powerModeChanged;
                    powerPending = false;
                    shutdownCts.Cancel();
                    shutdownCts.Dispose();
                    client.Dispose();
                    if (exitEvent != null) exitEvent.Dispose();
                    if (waitHandle != null) waitHandle.Unregister(null);
                    if (trayChanged != null) trayChanged.Unregister(null);
                    if (!hostedByTray)
                    {
                        winKeyLocker.Dispose();
                        tray.Dispose();
                    }
                };
                Action shutdownAll = delegate
                {
                    if (isShuttingDown) return;
                    cleanup();
                    if (osdWindow != null)
                    {
                        osdWindow.HideImmediately();
                        osdWindow.Close();
                        osdWindow = null;
                    }
                    if (mainWindow != null)
                    {
                        mainWindow.Close();
                        mainWindow = null;
                    }
                    app.Shutdown();
                };

                exitEvent = new SessionExit(instanceSuffix, delegate
                {
                    app.Dispatcher.BeginInvoke(DispatcherPriority.Normal, shutdownAll);
                });

                Func<string, CancellationToken, Task<ModeSwitchResult>> switchMode = async delegate(string target, CancellationToken token)
                {
                    long beforeWrite = Interlocked.Read(ref hotkeySequence);
                    ModeSwitchResult result = await client.SetPerformanceModeAsync(target, token);
                    if (!isShuttingDown && result.Success)
                    {
                        trayModeOverride.ClearThrough(beforeWrite);
                        refreshTray();
                    }
                    return result;
                };

                Action showMainWindow = null;
                showMainWindow = delegate
                {
                    if (isShuttingDown)
                    {
                        return;
                    }
                    if (mainWindow == null)
                    {
                        client.SetStatusSubscriptionActive(true);
                        mainWindow = new MainWindow(client, prefs, prefsPath, powerHistory.ToArray(), lastHotkey, winKeyLocker, hostedByTray && !options.ReadOnly ? native : null, options.ReadOnly);
#if ISOLATED_TESTS
                        mainWindow.ShowActivated = false;
                        mainWindow.ShowInTaskbar = false;
                        mainWindow.Opacity = 0;
#endif
                        mainWindow.SwitchModeAsync = switchMode;
                        mainWindow.RestorePage(savedPage);
                        var desktop = new Rect(SystemParameters.VirtualScreenLeft, SystemParameters.VirtualScreenTop,
                            SystemParameters.VirtualScreenWidth, SystemParameters.VirtualScreenHeight);
                        if (!savedBounds.IsEmpty && desktop.IntersectsWith(savedBounds))
                        {
                            mainWindow.WindowStartupLocation = WindowStartupLocation.Manual;
                            mainWindow.Left = savedBounds.Left;
                            mainWindow.Top = savedBounds.Top;
                            mainWindow.Width = savedBounds.Width;
                            mainWindow.Height = savedBounds.Height;
                            if (savedMaximized) mainWindow.WindowState = WindowState.Maximized;
                        }
                        mainWindow.Closing += delegate(object sender, System.ComponentModel.CancelEventArgs e)
                        {
                            var window = (MainWindow)sender;
                            if (!e.Cancel && (hostedByTray || !prefs.CloseToTray)) instance.BeginClose();
                            savedBounds = window.RestoreBounds;
                            savedMaximized = window.LastNormalState == WindowState.Maximized;
                            savedPage = window.SelectedPage;
                        };
                        app.MainWindow = mainWindow;
                        mainWindow.SetTrayBusy(trayBusy);
                        mainWindow.BackendBusyChanged += delegate
                        {
                            if (isShuttingDown) return;
                            refreshTray();
                            if (probePending) requestTrayProbe();
                        };
                        mainWindow.SessionOsdRequested += delegate(object sender, HotkeyEventData evt) { showOsd(evt); };
                        mainWindow.AutoRefreshByPowerChanged += delegate { observePower(true); };
                        if (!hostedByTray) mainWindow.WinKeyChanged += delegate { tray.SetWinKeyLocked(winKeyLocker.IsHookActive); };
                        mainWindow.OsdEnabledChanged += delegate(object sender, bool enabled)
                        {
                            prefs.OsdEnabled = enabled;
                            if (!enabled && osdWindow != null)
                            {
                                osdWindow.HideImmediately();
                            }
                            refreshTray();
                        };
                        mainWindow.Closed += delegate(object sender, EventArgs e)
                        {
                            mainWindow = null;
                            if (isShuttingDown)
                            {
                                return;
                            }
                            if (hostedByTray || !prefs.CloseToTray)
                            {
                                shutdownAll();
                                return;
                            }
                            client.SetStatusSubscriptionActive(false);
                            if (!trayHintShown)
                            {
                                trayHintShown = true;
                                tray.ShowTrayBalloon("机械革命控制台仍在运行", "已暂停实时采样，热键提示继续工作。点击托盘图标可重新打开主窗口。");
                            }
                            app.Dispatcher.BeginInvoke(DispatcherPriority.Background, new Action(delegate
                            {
                                Theme.TrimWorkingSet();
                            }));
                        };
                    }

                    if (!mainWindow.IsVisible)
                    {
                        mainWindow.Show();
                    }
                    if (mainWindow.WindowState == WindowState.Minimized)
                    {
                        mainWindow.WindowState = WindowState.Normal;
                    }
                    mainWindow.Activate();
                    mainWindow.Focus();
                };

                client.StateChanged += delegate(object sender, DeviceClientState state)
                {
                    app.Dispatcher.BeginInvoke(DispatcherPriority.Normal, new Action(delegate
                    {
                        if (isShuttingDown) return;
                        if (mainWindow == null && state != null && state.Snapshot != null && !state.IsSnapshotStale)
                            client.SetStatusSubscriptionActive(false);
                        if (state != null && !state.IsSnapshotStale && state.Snapshot != null &&
                            state.Snapshot.PackageW.HasValue && state.Snapshot.TimestampUtc.HasValue &&
                            state.Snapshot.TimestampUtc.Value != lastSampleUtc)
                        {
                            lastSampleUtc = state.Snapshot.TimestampUtc.Value;
                            powerHistory.Enqueue(state.Snapshot.PackageW.Value);
                            while (powerHistory.Count > MaxPowerSamples)
                            {
                                powerHistory.Dequeue();
                            }
                        }

                        if (mainWindow != null)
                        {
                            mainWindow.ApplyClientState(state);
                        }
                        refreshTray();
                    }));
                };

                client.HotkeyReceived += delegate(object sender, HotkeyEventData evt)
                {
                    long eventSequence = Interlocked.Increment(ref hotkeySequence);
                    DeviceSnapshot atArrival = evt.Action == "performanceMode" ? client.GetState().Snapshot : null;
                    Action post = delegate
                    {
                        if (shutdownToken.IsCancellationRequested) return;
                        app.Dispatcher.BeginInvoke(DispatcherPriority.Normal, new Action(delegate
                        {
                            if (isShuttingDown) return;
                            if (atArrival != null &&
                                (evt.State == "balanced" || evt.State == "performance"))
                            {
                                trayModeOverride.Remember(eventSequence, evt, atArrival);
                                refreshTray();
                            }
                            if (eventSequence != Interlocked.Read(ref hotkeySequence)) return;
                            lastHotkey = evt;
                            if (mainWindow != null) mainWindow.RecordHotkeyEvent(evt);
                            showOsd(evt);
                        }));
                    };
                    if (!hostedByTray && !isDemo && evt.State == null && (evt.Action == "microphoneMute" || evt.Action == "refreshRate"))
                    {
                        Task.Run(async delegate
                        {
                            try
                            {
                                await Task.Delay(120, shutdownToken).ConfigureAwait(false);
                                shutdownToken.ThrowIfCancellationRequested();
                                if (evt.Action == "microphoneMute") { bool? muted = SessionHardware.ReadMicMuted(); if (muted.HasValue) { evt.State = muted.Value ? "muted" : "unmuted"; evt.SessionMeasured = true; } }
                                else { DisplayRefreshInfo info = SessionHardware.ReadDisplayRefreshInfo(); if (info.CurrentHz.HasValue) { evt.State = info.CurrentHz.Value.ToString() + " Hz"; evt.SessionMeasured = true; } }
                                post();
                            }
                            catch (OperationCanceledException) { }
                        });
                    }
                    else post();
                };

                if (!hostedByTray)
                {
                    // WinForms menu events first return to the WPF dispatcher. It owns the single busy flag.
                    Action<Func<Task>> runTrayAction = delegate(Func<Task> action)
                    {
                        app.Dispatcher.BeginInvoke(DispatcherPriority.Normal, new Action(async delegate
                        {
                            if (hostedByTray || trayBusy || shutdownToken.IsCancellationRequested || (mainWindow != null && mainWindow.BackendBusy)) return;
                            trayBusy = true;
                            refreshTray();
                            try { await action(); }
                            catch (OperationCanceledException) { }
                            catch (Exception ex)
                            {
                                if (!isShuttingDown) tray.ShowTrayBalloon("操作未获确认", ex.Message);
                            }
                            finally
                            {
                                trayBusy = false;
                                if (!isShuttingDown) { refreshTray(); if (probePending) requestTrayProbe(); }
                            }
                        }));
                    };

                    requestTrayProbe = async delegate
                    {
                        if (hostedByTray || isShuttingDown || probing) return;
                        if (trayBusy || (mainWindow != null && mainWindow.BackendBusy)) { probePending = true; return; }
                        probePending = false;
                        if (!client.GetState().NeedsTrayProbe(mainWindow != null)) return;
                        probing = trayBusy = true;
                        refreshTray();
                        try { await client.RefreshNowAsync(shutdownToken); }
                        catch (OperationCanceledException) { }
                        finally { probing = trayBusy = false; if (!isShuttingDown) refreshTray(); }
                    };
                    tray.MenuOpening += delegate { app.Dispatcher.BeginInvoke(requestTrayProbe); };

                    Action<Func<Task>> runLocalAction = async delegate(Func<Task> action)
                    {
                        if (hostedByTray || isShuttingDown || isDemo) return;
                        try { await action(); }
                        catch (OperationCanceledException) { }
                        catch (Exception ex) { if (!isShuttingDown) tray.ShowTrayBalloon("会话操作未获确认", ex.Message); }
                    };

                    tray.WinKeyToggleRequested += delegate
                    {
                        runLocalAction(delegate
                        {
                            bool target = !winKeyLocker.IsHookActive;
                            if (target) winKeyLocker.Enable(); else winKeyLocker.Disable();
                            bool locked = winKeyLocker.IsHookActive;
                            tray.SetWinKeyLocked(locked);
                            if (mainWindow != null) mainWindow.SyncWinKey();
                            if (locked == target) showOsd(new HotkeyEventData { Action = "winKeyLock", State = locked ? "on" : "off" });
                            else tray.ShowTrayBalloon("Win 键锁", "无法更改会话键盘钩子。");
                            return Task.FromResult(0);
                        });
                    };

                    tray.RefreshRateRequested += delegate(object sender, int hz)
                    {
                        runLocalAction(async delegate
                        {
                            long sequence = SessionHardware.ReserveRefreshRate();
                            RefreshRateResult result = await Task.Run(() => SessionHardware.SetRefreshRate(hz, sequence, shutdownToken), shutdownToken);
                            shutdownToken.ThrowIfCancellationRequested();
                            if (result.Ok) showOsd(new HotkeyEventData { Action = "refreshRate", State = result.ConfirmedHz + " Hz", SessionMeasured = true });
                            else tray.ShowTrayBalloon("刷新率设置失败", result.Error);
                            if (mainWindow != null) await mainWindow.RefreshSessionAsync();
                        });
                    };

                    tray.MicToggleRequested += delegate(object sender, bool targetMuted)
                    {
                        runLocalAction(async delegate
                        {
                            bool? muted = await Task.Run(() => SessionHardware.SetMicMuted(targetMuted, shutdownToken), shutdownToken);
                            shutdownToken.ThrowIfCancellationRequested();
                            if (muted.HasValue) showOsd(new HotkeyEventData { Action = "microphoneMute", State = muted.Value ? "muted" : "unmuted", SessionMeasured = true });
                            else tray.ShowTrayBalloon("麦克风", "静音切换未获确认。");
                            if (mainWindow != null) await mainWindow.RefreshSessionAsync();
                        });
                    };

                    tray.SmartRequested += delegate(object sender, bool enabled)
                    {
                        runTrayAction(async delegate
                        {
                            DeviceClientState state = client.GetState();
                            bool? battery = state.PolicyBatteryTarget(null);
                            if (!battery.HasValue || state.Snapshot.Policy != (enabled ? "manual" : "smart"))
                            {
                                tray.ShowTrayBalloon("智能选档", "策略或离电设置未知或已变化，请刷新后重试。");
                                return;
                            }
                            PolicySwitchResult result = await client.SetPerformancePolicyAsync(enabled ? "smart" : "manual",
                                battery.Value, shutdownToken);
                            shutdownToken.ThrowIfCancellationRequested();
                            if (!result.Success) tray.ShowTrayBalloon("智能选档", Formatting.WriteError(result.ErrorCode, result.ErrorMessage));
                            else if (client.GetState().WriteConfirmedSnapshotPending) tray.ShowTrayBalloon("智能选档", "写入已确认，快照待核对。");
                        });
                    };

                    tray.DailyRequested += delegate(object sender, bool enabled)
                    {
                        runTrayAction(async delegate
                        {
                            var state = client.GetState();
                            if (!state.CanWrite("dailySmooth") || state.Snapshot.DailySmooth != !enabled) return;
                            DailySmoothResult result = await client.SetDailySmoothAsync(enabled, shutdownToken);
                            shutdownToken.ThrowIfCancellationRequested();
                            if (!result.Success) tray.ShowTrayBalloon("日用流畅", Formatting.WriteError(result.ErrorCode, result.ErrorMessage));
                            else if (client.GetState().WriteConfirmedSnapshotPending) tray.ShowTrayBalloon("日用流畅", "写入已确认，快照待核对。");
                        });
                    };

                    tray.OpenRequested += delegate
                    {
                        app.Dispatcher.BeginInvoke(DispatcherPriority.Normal, showMainWindow);
                    };

                    tray.OsdToggleRequested += delegate(object sender, bool nextEnabled)
                    {
                        app.Dispatcher.BeginInvoke(DispatcherPriority.Normal, new Action(delegate
                        {
                            if (hostedByTray || isShuttingDown) return;
                            bool old = prefs.OsdEnabled;
                            prefs.OsdEnabled = nextEnabled;
                            if (!isDemo && !prefs.Save(prefsPath, PreferenceField.OsdEnabled))
                            {
                                prefs.OsdEnabled = old;
                                tray.ShowTrayBalloon("OSD 提示", "无法保存设置。");
                                refreshTray();
                                return;
                            }
                            if (mainWindow != null)
                            {
                                mainWindow.SyncPreferences();
                            }
                            if (!nextEnabled && osdWindow != null)
                            {
                                osdWindow.HideImmediately();
                            }
                            refreshTray();
                        }));
                    };

                    tray.SwitchModeRequested += delegate(object sender, string targetMode)
                    {
                        runTrayAction(async delegate
                        {
                            if (!client.GetState().CanWrite("mode")) return;
                            ModeSwitchResult result = await switchMode(targetMode, shutdownToken);
                            shutdownToken.ThrowIfCancellationRequested();
                            if (!result.Success) tray.ShowTrayBalloon("切档未获确认", result.ErrorMessage ?? Formatting.FormatIpcError(result.ErrorCode, null));
                        });
                    };

                    tray.ExitRequested += delegate
                    {
                        app.Dispatcher.BeginInvoke(DispatcherPriority.Normal, shutdownAll);
                    };
                }

                waitHandle = ThreadPool.RegisterWaitForSingleObject(instance.Activate,
                    delegate
                    {
                        app.Dispatcher.BeginInvoke(DispatcherPriority.Normal, new Action(delegate
                        {
                            if (isShuttingDown) return;
                            showMainWindow();
                            if (!isShuttingDown && mainWindow != null && mainWindow.IsVisible)
                                instance.Confirm();
                        }));
                    },
                    null, Timeout.Infinite, false);

                if (changed != null)
                {
                    Action syncHost = delegate
                    {
                        if (isShuttingDown) return;
                        if (!hostedByTray)
                        {
                            // The user started the native tray after opening the standalone UI.
                            if (!native.Running()) return;
                            if (mainWindow == null) { shutdownAll(); return; }
                            hostedByTray = true;
                            SystemEvents.PowerModeChanged -= powerModeChanged;
                            requestPowerRefresh();
                            winKeyLocker.Dispose();
                            tray.Dispose();
                            if (osdWindow != null)
                            {
                                osdWindow.HideImmediately();
                                osdWindow.Close();
                                osdWindow = null;
                            }
                            mainWindow.AttachTray(native);
                        }
                        if (mainWindow != null) mainWindow.SyncFromTray();
                    };
                    trayChanged = ThreadPool.RegisterWaitForSingleObject(changed,
                        delegate { app.Dispatcher.BeginInvoke(DispatcherPriority.Normal, syncHost); },
                        null, Timeout.Infinite, false);
                }

                app.Exit += delegate { cleanup(); };

                if (!isDemo && !hostedByTray)
                {
                    SystemEvents.PowerModeChanged += powerModeChanged;
                    app.Dispatcher.BeginInvoke(DispatcherPriority.Normal, new Action(() => observePower(true)));
                }
                client.Start();
                refreshTray();

                if (hostedByTray || !options.Minimized)
                {
                    showMainWindow();
                    if (mainWindow != null && mainWindow.IsVisible) confirmOpen();
                }

                try { app.Run(); }
                finally { cleanup(); }
                return 0;
            }
        }

    }
}
