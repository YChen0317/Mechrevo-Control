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
            // Avoid loading Intel/GPU D3D9 shader compiler DLLs (~80-120 MB private WS) for a lightweight utility UI.
            RenderOptions.ProcessRenderMode = RenderMode.SoftwareOnly;

            bool isDemo = false;
            bool startMinimized = false;
            string pipeName = IpcProtocol.DefaultPipeName;

            if (args != null)
            {
                for (int i = 0; i < args.Length; i++)
                {
                    string arg = args[i];
                    if (string.Equals(arg, "--demo", StringComparison.OrdinalIgnoreCase))
                    {
                        isDemo = true;
                    }
                    else if (string.Equals(arg, "--minimized", StringComparison.OrdinalIgnoreCase))
                    {
                        startMinimized = true;
                    }
                    else if (arg != null && arg.StartsWith("--pipe=", StringComparison.OrdinalIgnoreCase))
                    {
                        pipeName = arg.Substring("--pipe=".Length);
                    }
                }
            }

            string instanceSuffix = isDemo ? "Demo" : ("Live_" + pipeName.Replace('.', '_'));
            string mutexName = @"Local\MechrevoControl.Frontend." + instanceSuffix;
            string activateEventName = @"Local\MechrevoControl.Frontend.Activate." + instanceSuffix;

            bool createdNew;
            using (var mutex = new Mutex(true, mutexName, out createdNew))
            {
                if (!createdNew)
                {
                    try
                    {
                        using (EventWaitHandle ev = EventWaitHandle.OpenExisting(activateEventName))
                        {
                            ev.Set();
                        }
                    }
                    catch
                    {
                    }
                    return 0;
                }

                EventWaitHandle activateEvent = null;
                try
                {
                    activateEvent = new EventWaitHandle(false, EventResetMode.AutoReset, activateEventName);
                }
                catch
                {
                }

                var app = new Application();
                app.ShutdownMode = ShutdownMode.OnExplicitShutdown;

                string prefsPath = UserPreferences.GetDefaultPath();
                UserPreferences prefs = isDemo
                    ? new UserPreferences { OsdEnabled = true, CloseToTray = true, ShowCpuFrequency = true }
                    : UserPreferences.Load(prefsPath);

                IDeviceClient client = isDemo
                    ? (IDeviceClient)new DemoDeviceClient()
                    : (IDeviceClient)new NamedPipeDeviceClient(pipeName);

                var tray = new TrayManager(isDemo, prefs.OsdEnabled);
                var winKeyLocker = new WinKeyLocker();
                MainWindow mainWindow = null;
                OsdWindow osdWindow = null;

                var powerHistory = new Queue<double>();
                DateTime lastSampleUtc = DateTime.MinValue;
                HotkeyEventData lastHotkey = null;
                var trayModeOverride = new TrayModeOverride();
                long hotkeySequence = 0;
                bool isSwitchingFromTray = false;
                bool isShuttingDown = false;
                var shutdownCts = new CancellationTokenSource();
                CancellationToken shutdownToken = shutdownCts.Token;
                bool trayHintShown = false;

                Action refreshTray = delegate
                {
                    DeviceClientState state = client.GetState();
                    trayModeOverride.Apply(state);
                    tray.UpdateState(state, prefs.OsdEnabled, isSwitchingFromTray);
                };

                Action<HotkeyEventData> showOsd = delegate(HotkeyEventData evt)
                {
                    if (!prefs.OsdEnabled) return;
                    if (osdWindow == null) osdWindow = new OsdWindow();
                    osdWindow.ShowHotkey(evt, isDemo, prefs.OsdDurationMs);
                };

                // The dispatcher owns pending/work. Coalesce notifications while a display change is in flight.
                CancellationTokenSource powerWork = null;
                bool powerPending = false;
                Forms.PowerLineStatus? lastPowerLine = null;
                Action requestPowerRefresh = async delegate
                {
                    powerPending = !isShuttingDown && !isDemo && prefs.AutoRefreshByPower && lastPowerLine.HasValue;
                    if (powerWork != null)
                    {
                        if (!powerPending) powerWork.Cancel();
                        return;
                    }
                    while (powerPending)
                    {
                        powerPending = false;
                        bool isOnAc = lastPowerLine == Forms.PowerLineStatus.Online;
                        using (var work = CancellationTokenSource.CreateLinkedTokenSource(shutdownToken))
                        {
                            powerWork = work;
                            try
                            {
                                RefreshRateResult result = await Task.Run(() => SessionHardware.ApplyAutoRefreshRateIfNeeded(isOnAc, work.Token), work.Token);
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
                    if (isShuttingDown || isDemo) return;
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

                RegisteredWaitHandle waitHandle = null;
                int cleanupDone = 0;
                Action cleanup = delegate
                {
                    if (Interlocked.Exchange(ref cleanupDone, 1) != 0) return;
                    isShuttingDown = true;
                    if (!isDemo) SystemEvents.PowerModeChanged -= powerModeChanged;
                    powerPending = false;
                    shutdownCts.Cancel();
                    shutdownCts.Dispose();
                    client.Dispose();
                    if (waitHandle != null) waitHandle.Unregister(null);
                    if (activateEvent != null) activateEvent.Dispose();
                    winKeyLocker.Dispose();
                    tray.Dispose();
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

                Action showMainWindow = delegate
                {
                    if (isShuttingDown)
                    {
                        return;
                    }
                    if (mainWindow == null)
                    {
                        trayModeOverride.ClearThrough(Interlocked.Read(ref hotkeySequence));
                        client.SetStatusSubscriptionActive(true);
                        mainWindow = new MainWindow(client, prefs, prefsPath, powerHistory.ToArray(), lastHotkey, winKeyLocker);
                        mainWindow.AutoRefreshByPowerChanged += delegate { observePower(true); };
                        mainWindow.WinKeyChanged += delegate { tray.SetWinKeyLocked(winKeyLocker.IsHookActive); };
                        mainWindow.OsdEnabledChanged += delegate(object sender, bool enabled)
                        {
                            prefs.OsdEnabled = enabled;
                            if (!isDemo)
                            {
                                prefs.Save(prefsPath);
                            }
                            if (!enabled && osdWindow != null)
                            {
                                osdWindow.HideImmediately();
                            }
                            refreshTray();
                        };
                        mainWindow.Closed += delegate
                        {
                            mainWindow = null;
                            if (isShuttingDown)
                            {
                                return;
                            }
                            if (!prefs.CloseToTray)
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
                            if (mainWindow == null && atArrival != null &&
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
                    if (!isDemo && evt.State == null && (evt.Action == "microphoneMute" || evt.Action == "refreshRate"))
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

                tray.WinKeyToggleRequested += delegate { if (winKeyLocker.IsHookActive) winKeyLocker.Disable(); else winKeyLocker.Enable(); tray.SetWinKeyLocked(winKeyLocker.IsHookActive); if (mainWindow != null) mainWindow.SyncWinKey(); };

                tray.OpenRequested += delegate
                {
                    app.Dispatcher.BeginInvoke(DispatcherPriority.Normal, showMainWindow);
                };

                tray.OsdToggleRequested += delegate(object sender, bool nextEnabled)
                {
                    app.Dispatcher.BeginInvoke(DispatcherPriority.Normal, new Action(delegate
                    {
                        prefs.OsdEnabled = nextEnabled;
                        if (!isDemo)
                        {
                            prefs.Save(prefsPath);
                        }
                        if (mainWindow != null)
                        {
                            mainWindow.SyncOsdToggle(nextEnabled);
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
                    app.Dispatcher.BeginInvoke(DispatcherPriority.Normal, new Action(async delegate
                    {
                        isSwitchingFromTray = true;
                        refreshTray();
                        try
                        {
                            if (mainWindow != null)
                            {
                                await mainWindow.TriggerModeSwitchFromOutsideAsync(targetMode);
                            }
                            else
                            {
                                long beforeWrite = Interlocked.Read(ref hotkeySequence);
                                ModeSwitchResult result = await client.SetPerformanceModeAsync(targetMode, shutdownToken);
                                if (result.Success) trayModeOverride.ClearThrough(beforeWrite);
                            }
                        }
                        catch (OperationCanceledException) { }
                        finally
                        {
                            isSwitchingFromTray = false;
                            refreshTray();
                        }
                    }));
                };

                tray.ExitRequested += delegate
                {
                    app.Dispatcher.BeginInvoke(DispatcherPriority.Normal, shutdownAll);
                };

                if (activateEvent != null)
                {
                    waitHandle = ThreadPool.RegisterWaitForSingleObject(
                        activateEvent,
                        delegate { app.Dispatcher.BeginInvoke(DispatcherPriority.Normal, showMainWindow); },
                        null,
                        -1,
                        false);
                }

                app.Exit += delegate { cleanup(); };

                if (!isDemo)
                {
                    SystemEvents.PowerModeChanged += powerModeChanged;
                    app.Dispatcher.BeginInvoke(DispatcherPriority.Normal, new Action(() => observePower(true)));
                }
                client.Start();
                refreshTray();

                if (!startMinimized)
                {
                    showMainWindow();
                }

                app.Run();
                return 0;
            }
        }

    }
}
