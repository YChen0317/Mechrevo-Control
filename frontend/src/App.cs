using System;
using System.Threading;
using System.Windows;
using System.Windows.Threading;

namespace MechrevoControl.Frontend
{
    public static class Program
    {
        [STAThread]
        public static int Main(string[] args)
        {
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

                var osdWindow = new OsdWindow();
                var mainWindow = new MainWindow(client, prefs, prefsPath);
                var tray = new TrayManager(isDemo, prefs.OsdEnabled);

                bool isSwitchingFromTray = false;

                Action refreshTray = delegate
                {
                    tray.UpdateState(client.GetState(), prefs.OsdEnabled, isSwitchingFromTray);
                };

                Action showMainWindow = delegate
                {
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
                        mainWindow.ApplyClientState(state);
                        refreshTray();
                    }));
                };

                client.HotkeyReceived += delegate(object sender, HotkeyEventData evt)
                {
                    app.Dispatcher.BeginInvoke(DispatcherPriority.Normal, new Action(delegate
                    {
                        mainWindow.RecordHotkeyEvent(evt);
                        if (prefs.OsdEnabled)
                        {
                            osdWindow.ShowHotkey(evt, isDemo, prefs.OsdDurationMs);
                        }
                    }));
                };

                mainWindow.OsdEnabledChanged += delegate(object sender, bool enabled)
                {
                    prefs.OsdEnabled = enabled;
                    if (!isDemo)
                    {
                        prefs.Save(prefsPath);
                    }
                    if (!enabled)
                    {
                        osdWindow.HideImmediately();
                    }
                    refreshTray();
                };

                mainWindow.ClosedToTray += delegate
                {
                    tray.ShowTrayBalloon("机械革命控制台仍在运行", "状态与热键订阅在托盘继续工作，双击图标可重新打开主窗口。");
                };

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
                        mainWindow.SyncOsdToggle(nextEnabled);
                        if (!nextEnabled)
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
                            await mainWindow.TriggerModeSwitchFromOutsideAsync(targetMode);
                        }
                        finally
                        {
                            isSwitchingFromTray = false;
                            refreshTray();
                        }
                    }));
                };

                bool isShuttingDown = false;
                Action shutdownAll = delegate
                {
                    if (isShuttingDown)
                    {
                        return;
                    }
                    isShuttingDown = true;
                    client.Stop();
                    client.Dispose();
                    osdWindow.HideImmediately();
                    osdWindow.Close();
                    mainWindow.AllowRealClose();
                    mainWindow.Close();
                    tray.Dispose();
                    if (activateEvent != null)
                    {
                        activateEvent.Dispose();
                    }
                    app.Shutdown();
                };

                mainWindow.Closed += delegate
                {
                    if (!isShuttingDown)
                    {
                        shutdownAll();
                    }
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
                    mainWindow.Show();
                }

                app.Run();
                return 0;
            }
        }
    }
}
