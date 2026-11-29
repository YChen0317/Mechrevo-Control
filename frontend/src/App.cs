using System;
using System.Collections.Generic;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Threading;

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
                long hotkeySequence = 0;
                bool isSwitchingFromTray = false;
                bool isShuttingDown = false;
                var shutdownCts = new CancellationTokenSource();
                CancellationToken shutdownToken = shutdownCts.Token;
                bool trayHintShown = false;

                Action refreshTray = delegate
                {
                    tray.UpdateState(client.GetState(), prefs.OsdEnabled, isSwitchingFromTray);
                };

                Action shutdownAll = delegate
                {
                    if (isShuttingDown)
                    {
                        return;
                    }
                    isShuttingDown = true;
                    shutdownCts.Cancel();
                    shutdownCts.Dispose();
                    client.Stop();
                    client.Dispose();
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
                    winKeyLocker.Dispose();
                    tray.Dispose();
                    if (activateEvent != null)
                    {
                        activateEvent.Dispose();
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
                        mainWindow = new MainWindow(client, prefs, prefsPath, powerHistory.ToArray(), lastHotkey, winKeyLocker);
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
                            if (!trayHintShown)
                            {
                                trayHintShown = true;
                                tray.ShowTrayBalloon("机械革命控制台仍在运行", "状态与热键订阅在托盘继续工作，双击图标可重新打开主窗口。");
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
                    Action post = delegate
                    {
                        if (shutdownToken.IsCancellationRequested) return;
                        app.Dispatcher.BeginInvoke(DispatcherPriority.Normal, new Action(delegate
                        {
                            if (isShuttingDown || eventSequence != Interlocked.Read(ref hotkeySequence)) return;
                            lastHotkey = evt;
                            if (mainWindow != null) mainWindow.RecordHotkeyEvent(evt);
                            if (prefs.OsdEnabled)
                            {
                                if (osdWindow == null) osdWindow = new OsdWindow();
                                osdWindow.ShowHotkey(evt, isDemo, prefs.OsdDurationMs);
                            }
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
                                await client.SetPerformanceModeAsync(targetMode, CancellationToken.None);
                            }
                        }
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

                RegisteredWaitHandle waitHandle = null;
                if (activateEvent != null)
                {
                    waitHandle = ThreadPool.RegisterWaitForSingleObject(
                        activateEvent,
                        delegate { app.Dispatcher.BeginInvoke(DispatcherPriority.Normal, showMainWindow); },
                        null,
                        -1,
                        false);
                }

                app.Exit += delegate
                {
                    if (waitHandle != null)
                    {
                        waitHandle.Unregister(null);
                    }
                };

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
