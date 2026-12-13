using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Globalization;
using System.Threading;
using System.Threading.Tasks;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Shapes;
using System.Windows.Threading;

namespace MechrevoControl.Frontend
{
    public sealed class MainWindow : Window
    {
        private readonly IDeviceClient _client;
        private readonly UserPreferences _prefs;
        private readonly string _prefsPath;
        private readonly Queue<double> _powerHistory = new Queue<double>();
        private const int MaxPowerSamples = 60;

        private readonly bool _isDemo, _readOnly;
        private bool LocalWrites { get { return !_isDemo && !_readOnly; } }
        private readonly DispatcherTimer _hostWatch = new DispatcherTimer { Interval = TimeSpan.FromSeconds(1) };
        private bool _hostOnline;
        private CheckBox _frequency;
        private Action _syncDuration;
        private bool _trayBusy;
        private bool _isSwitchingMode;
        internal Func<string, CancellationToken, Task<ModeSwitchResult>> SwitchModeAsync { private get; set; }
        internal bool BackendBusy { get { return _isSwitchingMode || _extensionBusy; } }
        internal event EventHandler BackendBusyChanged;

        internal void SetTrayBusy(bool value)
        {
            if (_trayBusy == value) return;
            _trayBusy = value;
            UpdateUi(_client.GetState());
        }

        private void NotifyBackendBusy()
        {
            if (BackendBusyChanged != null) BackendBusyChanged(this, EventArgs.Empty);
            if (CanUpdateWindow) UpdateUi(_client.GetState());
        }
        private bool _suppressToggleEvent;
        private DateTime _lastSparklineTimeUtc = DateTime.MinValue;
        private string _lastCapsFingerprint;

        private TextBlock _extraTelemetry, _policyStatus, _sessionStatus;
        private Button _smartButton, _dailyButton;
        private CheckBox _batteryOption;
        private WrapPanel _refreshRates;
        private CheckBox _autoRefreshByPower;
        private SessionHardwareSnapshot _session;
        private WinKeyLocker _winKeyLocker;
        private TraySession _host;
        private CheckBox _closeToTray;
        private TextBlock _hostStatus;
        private bool _winKeyPending;
        private bool? WinKeyState
        {
            get { return _host != null ? _host.WinKeyActive() : (_winKeyLocker == null ? (bool?)null : _winKeyLocker.IsHookActive); }
        }
        private CheckBox _winKeyToggle, _startupToggle, _speakerMute;
        private Slider _brightness, _speakerVolume;
        private TextBlock _firmwareStatus, _versions, _diagStatus;
        private HotkeyEventData _lastEvent;
        private bool _syncSession;
        private bool _suppressSessionSliderEvents;
        private long _sessionRefreshSeq;
        private SliderWriteState _brightnessWrite, _volumeWrite;

        private sealed class SliderWriteState
        {
            public DispatcherTimer Timer;
            public Func<int, long, CancellationToken, bool> Write;
            public string Error;
            public int Target;
            public long Sequence;
            public bool Pending;
            public bool Busy;
        }
        public event EventHandler WinKeyChanged;
        public event EventHandler AutoRefreshByPowerChanged;
        public void SyncWinKey()
        {
            bool? active = WinKeyState;
            _winKeyToggle.IsChecked = active;
            _winKeyToggle.IsEnabled = LocalWrites && !_winKeyPending && active.HasValue;
            _winKeyToggle.ToolTip = _host == null ? null :
                (active.HasValue ? "由 MechrevoTray 管理" : "原生托盘状态不可用");
        }

        internal void AttachTray(TraySession host)
        {
            if (_readOnly) return;
            _host = host;
            _winKeyLocker = null;
            _hostStatus.Visibility = Visibility.Visible;
            _closeToTray.IsChecked = false;
            _closeToTray.IsEnabled = false;
            SetTrayBusy(false);
            SyncFromTray();
            _hostWatch.Start();
        }

        internal void SyncFromTray()
        {
            if (_host == null || _isClosing) return;
            _hostOnline = _host.Running();
            _hostStatus.Text = _hostOnline ? "当前由原生托盘 MechrevoTray 托管，关闭窗口后托盘继续常驻。"
                : "原生托盘已离线。Win 键锁、自动刷新率和 OSD 暂不可用，请重新启动 MechrevoTray。";
            _closeToTray.Content = _hostOnline ? "关闭窗口后托盘继续常驻" : "托盘已离线，关闭窗口将退出程序";
            Title = _hostOnline ? "机械革命控制台" : "机械革命控制台（原生托盘已离线）";
            SyncWinKey();
            if (_prefs.Reload(_prefsPath)) SyncPreferences();
        }

        internal void SyncPreferences()
        {
            SyncOsdToggle(_prefs.OsdEnabled);
            _autoRefreshByPower.IsChecked = _prefs.AutoRefreshByPower;
            UpdateAutoRefreshToggle();
            _frequency.IsChecked = _prefs.ShowCpuFrequency;
            if (_host == null) _closeToTray.IsChecked = _prefs.CloseToTray;
            if (_syncDuration != null) _syncDuration();
        }

        private async void SetWinKeyTarget(object sender, RoutedEventArgs args)
        {
            if (!LocalWrites || _winKeyPending) return;
            bool requested = _winKeyToggle.IsChecked == true;
            if (_host == null)
            {
                if (_winKeyLocker == null) return;
                if (requested) _winKeyLocker.Enable(); else _winKeyLocker.Disable();
                SyncWinKey();
                if (_winKeyLocker.IsHookActive == requested) SessionOsd("winKeyLock", requested ? "on" : "off");
                if (WinKeyChanged != null) WinKeyChanged(this, EventArgs.Empty);
                return;
            }

            // Keep the last verified state visible until the tray acknowledges the target.
            _winKeyPending = true;
            SyncWinKey();
            try
            {
                bool confirmed = await _host.RequestWinKeyAsync(requested, WindowToken);
                if (CanUpdateWindow && !confirmed)
                    _sessionStatus.Text = "Win 键锁切换未获托盘确认。";
            }
            catch (OperationCanceledException) { }
            finally
            {
                _winKeyPending = false;
                if (CanUpdateWindow) SyncWinKey();
            }
        }

        private bool _extensionBusy;
        private string _extensionFeedback;
        private readonly WindowLifetime _windowLifetime = new WindowLifetime();
        private readonly SessionRefreshQueue _sessionReads = new SessionRefreshQueue();
        private Action<int> _selectPage;
        internal WindowState LastNormalState { get; private set; }
        internal int SelectedPage { get; private set; }
        internal void RestorePage(int index) { _selectPage(index); }
        private readonly CancellationToken WindowToken;
        private bool _radioBusy;
        private Button _wifiButton, _bluetoothButton, _micButton;
        private TextBlock _wifiSummary, _bluetoothSummary, _brightnessValue, _volumeValue;
        private readonly Dictionary<string, TextBlock> _statValues = new Dictionary<string, TextBlock>();
        public event EventHandler<HotkeyEventData> SessionOsdRequested;

        private void SessionOsd(string action, string state)
        {
            if (CanUpdateWindow && _prefs.OsdEnabled && SessionOsdRequested != null)
                SessionOsdRequested(this, new HotkeyEventData { Action = action, State = state, SessionMeasured = true });
        }

        // Header & banners
        private TextBlock _deviceModelText;
        private Border _demoBadge;
        private Border _connectionPill;
        private Ellipse _connectionDot;
        private TextBlock _connectionText;
        private Button _refreshBtn;
        private Border _demoBanner;
        private Border _staleBanner;
        private TextBlock _staleBannerText;

        // Performance card
        private TextBlock _confirmedModeText;
        private TextBlock _modeFeedbackText;
        private TextBlock _modeCapabilityHint;
        private Button _balancedBtn;
        private Button _performanceBtn;

        // Telemetry
        private TextBlock _powerValueText;
        private TextBlock _cpuFreqText;
        private StackPanel _cpuFreqRow;
        private Polyline _sparkline;
        private Polygon _sparklineArea;
        private TextBlock _sparklineRangeText;
        private TextBlock _acText;
        private TextBlock _batteryPercentText;
        private Border _batteryBarTrack;
        private Border _batteryBarFill;
        private TextBlock _chargingText;
        private TextBlock _timestampText;
        private TextBlock _revisionText;

        // Hotkey & OSD
        private ToggleButton _osdToggle;
        private TextBlock _hotkeyStreamText;
        private TextBlock _lastHotkeyText;

        // Capabilities & future controls
        private WrapPanel _liveCapsPanel;
        private WrapPanel _futureCapsPanel, _sessionCapsPanel;

        // Demo panel
        private Border _demoPanel;
        private Button _demoNormalBtn;
        private Button _demoDualBurnBtn;

        public event EventHandler<bool> OsdEnabledChanged;

        public MainWindow(IDeviceClient client, UserPreferences prefs, string prefsPath)
            : this(client, prefs, prefsPath, null, null, null)
        {
        }

        public MainWindow(IDeviceClient client, UserPreferences prefs, string prefsPath, double[] initialPowerHistory, HotkeyEventData initialHotkey, WinKeyLocker winKeyLocker)
            : this(client, prefs, prefsPath, initialPowerHistory, initialHotkey, winKeyLocker, null)
        {
        }

        internal MainWindow(IDeviceClient client, UserPreferences prefs, string prefsPath, double[] initialPowerHistory,
            HotkeyEventData initialHotkey, WinKeyLocker winKeyLocker, TraySession host, bool readOnly = false)
        {
            WindowToken = _windowLifetime.Token;
            _client = client;
            SwitchModeAsync = client.SetPerformanceModeAsync;
            _isDemo = client.GetState().IsDemo;
            _readOnly = readOnly;
            _winKeyLocker = readOnly ? null : winKeyLocker;
            _prefs = prefs;
            _prefsPath = prefsPath;

            if (initialPowerHistory != null)
            {
                for (int i = 0; i < initialPowerHistory.Length; i++)
                {
                    _powerHistory.Enqueue(initialPowerHistory[i]);
                }
                while (_powerHistory.Count > MaxPowerSamples)
                {
                    _powerHistory.Dequeue();
                }
            }

            Title = client.GetState().IsDemo ? "机械革命控制台（演示数据）" : "机械革命控制台";
            Width = 710;
            Height = 760;
            MinWidth = 620;
            MinHeight = 600;
            WindowStartupLocation = WindowStartupLocation.CenterScreen;
            Background = Theme.CanvasBg;
            Foreground = Theme.TextPrimary;
            FontFamily = Theme.UiFont;

            try
            {
                using (var ico = Theme.CreateStatusTrayIcon(null, false, client.GetState().IsDemo))
                {
                    Icon = Imaging.CreateBitmapSourceFromHIcon(
                        ico.Handle,
                        Int32Rect.Empty,
                        BitmapSizeOptions.FromEmptyOptions());
                }
            }
            catch
            {
            }

            Content = BuildLayout(client.GetState().IsDemo);
            if (_readOnly)
            {
                Title += "（只读诊断）";
                _hostStatus.Visibility = Visibility.Visible;
                _hostStatus.Text = "只读诊断模式，控制写入和本地键盘钩子已禁用。";
                _closeToTray.IsEnabled = _frequency.IsEnabled = _osdToggle.IsEnabled = false;
            }
            _hostWatch.Tick += delegate
            {
                if (_host != null && _hostOnline != _host.Running()) SyncFromTray();
            };
            if (host != null && LocalWrites) AttachTray(host);
            Activated += delegate { SyncFromTray(); };
            SourceInitialized += delegate { Theme.ApplyDarkWindowChrome(this); };
            Closing += OnWindowClosing;
            StateChanged += delegate
            {
                if (WindowState != WindowState.Minimized) LastNormalState = WindowState;
                else if (!_readOnly && _host == null && _prefs.CloseToTray && !_isClosing) Close();
            };

            if (initialHotkey != null)
            {
                RecordHotkeyEvent(initialHotkey);
            }
            UpdateUi(client.GetState());
            RedrawSparkline(_sparkline.Parent as Canvas);
        }

        public void SyncOsdToggle(bool enabled)
        {
            _suppressToggleEvent = true;
            _osdToggle.IsChecked = enabled;
            _suppressToggleEvent = false;
        }

        public void ApplyClientState(DeviceClientState state)
        {
            UpdateUi(state);
        }

        public void RecordHotkeyEvent(HotkeyEventData evt)
        {
            if (evt == null)
            {
                return;
            }
            _lastEvent = evt;
            OsdPayload payload = Formatting.FormatHotkeyOsd(evt);
            string timeText = Formatting.FormatTimestampLocal(evt.TimestampUtc);
            string codeHex = evt.Code.HasValue ? string.Format("0x{0:X2}", evt.Code.Value) : "--";
            _lastHotkeyText.Text = string.Format("最近事件：{0} · {1}（事件码 {2}，{3}）",
                payload.Title,
                payload.StatusText,
                codeHex,
                timeText);
            _lastHotkeyText.Foreground = payload.IsStateUnknown ? Theme.AccentPerformance : Theme.TextPrimary;
        }

        public Task TriggerModeSwitchFromOutsideAsync(string targetMode) { return RequestModeSwitchAsync(targetMode); }

        private UIElement BuildLayout(bool isDemo)
        {
            var rootScroll = new ScrollViewer
            {
                VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
                HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled,
                Padding = new Thickness(18, 16, 18, 18)
            };

            var stack = new StackPanel();
            stack.Children.Add(BuildHeader());
            stack.Children.Add(BuildBanners());
            var tabs = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(0, 0, 0, 10) };
            var console = new StackPanel(); var sensors = new StackPanel(); var diagnostics = new StackPanel();
            console.Children.Add(BuildModeCard()); console.Children.Add(BuildPolicyCard()); console.Children.Add(BuildTelemetryGrid()); console.Children.Add(BuildExtraTelemetry()); console.Children.Add(BuildSessionCard());
            sensors.Children.Add(BuildBatteryHealthCard()); sensors.Children.Add(BuildSensorsCard()); sensors.Children.Add(BuildHotkeyCard());
            diagnostics.Children.Add(BuildCapabilitiesCard()); diagnostics.Children.Add(BuildDiagnosticsCard()); if (isDemo) diagnostics.Children.Add(BuildDemoPanel());
            StackPanel[] pages = new StackPanel[] { console, sensors, diagnostics };
            string[] labels = new string[] { "控制台", "设备与传感器", "能力与诊断" };
            _selectPage = delegate(int selected)
            {
                SelectedPage = selected;
                for (int i = 0; i < pages.Length; i++)
                {
                    pages[i].Visibility = i == selected ? Visibility.Visible : Visibility.Collapsed;
                    StyleSelectionButton((Button)tabs.Children[i], i == selected);
                }
            };
            for (int i = 0; i < pages.Length; i++)
            {
                int index = i;
                Button button = CreateSecondaryButton(labels[i]);
                button.Margin = new Thickness(0, 0, 6, 0);
                button.Click += delegate { _selectPage(index); };
                tabs.Children.Add(button);
            }
            _selectPage(0);
            stack.Children.Add(tabs); foreach (StackPanel page in pages) stack.Children.Add(page);

            rootScroll.Content = stack;
            return rootScroll;
        }

        private bool _isClosing;
        private bool CanUpdateWindow { get { return !_isClosing && IsLoaded; } }

        private UIElement BuildPolicyCard()
        {
            Border card = CreateCard(); var panel = new StackPanel();
            panel.Children.Add(new TextBlock { Text = "策略与固件实态", FontSize = 14, FontWeight = FontWeights.Bold, Foreground = Theme.TextPrimary });
            _policyStatus = new TextBlock { Foreground = Theme.TextSecondary, Margin = new Thickness(0, 6, 0, 6), TextWrapping = TextWrapping.Wrap }; panel.Children.Add(_policyStatus);
            _batteryOption = new CheckBox { Content = "离电允许自动升档", Foreground = Theme.TextPrimary, Margin = new Thickness(0, 4, 0, 8) }; panel.Children.Add(_batteryOption);
            var row = new WrapPanel();
            _smartButton = CreateSecondaryButton("智能选档");
            _smartButton.Margin = new Thickness(0, 0, 8, 0);
            _dailyButton = CreateSecondaryButton("日用流畅");
            _smartButton.Click += async delegate
            {
                if (_displayedPolicy == "smart" || _displayedPolicy == "manual")
                    await ChangePolicyAsync(_displayedPolicy == "smart" ? "manual" : "smart", null);
            };
            _batteryOption.Click += async delegate
            {
                if (_batteryOption.IsChecked.HasValue) await ChangePolicyAsync("smart", _batteryOption.IsChecked);
            };
            _dailyButton.Click += async delegate
            {
                if (!_displayedDaily.HasValue) return;
                bool target = !_displayedDaily.Value;
                await RunPolicyWriteAsync(async delegate
                {
                    var state = _client.GetState();
                    if (!state.CanWrite("dailySmooth") || state.Snapshot.DailySmooth != !target)
                        return "日用流畅状态已变化，请刷新后重试。";
                    DailySmoothResult result = await _client.SetDailySmoothAsync(target, WindowToken);
                    return result.Success ? null : Formatting.WriteError(result.ErrorCode, result.ErrorMessage);
                });
            };
            row.Children.Add(_smartButton); row.Children.Add(_dailyButton); panel.Children.Add(row); card.Child = panel; return card;
        }
        private string _displayedPolicy;
        private bool? _displayedDaily;
        private Task ChangePolicyAsync(string target, bool? explicitBattery)
        {
            string expected = _displayedPolicy;
            return RunPolicyWriteAsync(async delegate
            {
                var state = _client.GetState();
                bool? battery = state.PolicyBatteryTarget(explicitBattery);
                if (!battery.HasValue || state.Snapshot.Policy != expected || (explicitBattery.HasValue && expected != "smart"))
                    return "策略或离电设置未知或已变化，请刷新后重试。";
                PolicySwitchResult result = await _client.SetPerformancePolicyAsync(target, battery.Value, WindowToken);
                return result.Success ? null : Formatting.WriteError(result.ErrorCode, result.ErrorMessage);
            });
        }

        private async Task RunPolicyWriteAsync(Func<Task<string>> write)
        {
            if (_readOnly || BackendBusy || _trayBusy || !CanUpdateWindow) return;
            _extensionBusy = true;
            _extensionFeedback = null;
            NotifyBackendBusy();
            try { _extensionFeedback = await _windowLifetime.Run(write); }
            catch (OperationCanceledException) { }
            catch (Exception ex) { _extensionFeedback = "策略设置失败：" + ex.Message; }
            finally
            {
                _extensionBusy = false;
                NotifyBackendBusy();
            }
        }

        private UIElement BuildExtraTelemetry() { Border card = CreateCard(); _extraTelemetry = new TextBlock { Foreground = Theme.TextPrimary, TextWrapping = TextWrapping.Wrap }; card.Child = _extraTelemetry; return card; }
        private UIElement BuildStatCard(string title, string note, params string[] labels)
        {
            Border card = CreateCard();
            var panel = new StackPanel();
            panel.Children.Add(new TextBlock { Text = title, FontSize = 14, FontWeight = FontWeights.Bold, Margin = new Thickness(0, 0, 0, 12) });
            foreach (string label in labels)
            {
                TextBlock value;
                panel.Children.Add(CreateStatRow(label, out value));
                _statValues.Add(label, value);
            }
            panel.Children.Add(new TextBlock { Text = note, Foreground = Theme.TextMuted, TextWrapping = TextWrapping.Wrap });
            card.Child = panel;
            return card;
        }

        private UIElement BuildSensorsCard()
        {
            return BuildStatCard("固件与系统传感", "风扇、EC TSR4 和 Type-C VBUS 为原始值，单位待标定。",
                "风扇 1", "风扇 2", "EC TSR4", "ACPI TZ00", "Type-C VBUS", "摄像头连接", "Wi-Fi 连接", "蓝牙设备存在", "IPC v1 实例");
        }

        private UIElement BuildBatteryHealthCard()
        {
            return BuildStatCard("电池健康与限充", "KEEP_READ_ONLY · 固件限充仅供读取。",
                "设计容量", "满充容量", "健康度", "循环次数", "限充寄存器");
        }

        private UIElement BuildDiagnosticsCard() {
            Border card = CreateCard(); var panel = new StackPanel();
            _versions = new TextBlock { Foreground = Theme.TextSecondary, Margin = new Thickness(0, 0, 0, 12) };
            panel.Children.Add(_versions);
            _hostStatus = new TextBlock {
                Text = "当前由原生托盘 MechrevoTray 托管常驻（关闭主窗口自动释放全部窗口内存）",
                Foreground = Theme.TextPrimary, TextWrapping = TextWrapping.Wrap,
                Margin = new Thickness(0, 0, 0, 12), Visibility = Visibility.Collapsed
            };
            panel.Children.Add(_hostStatus);
            _startupToggle = new CheckBox { Content = "开机自动最小化启动（托盘静默）", IsChecked = null, IsEnabled = false, Foreground = Theme.TextPrimary }; panel.Children.Add(_startupToggle);
            _startupToggle.Click += delegate {
                if (_syncSession || !LocalWrites) return;
                Interlocked.Increment(ref _sessionRefreshSeq);
                bool ok = SessionHardware.SetStartupEnabled(_startupToggle.IsChecked == true, System.Reflection.Assembly.GetExecutingAssembly().Location);
                bool? confirmed = SessionHardware.ReadStartupEnabled();
                _syncSession = true;
                try { _startupToggle.IsEnabled = confirmed.HasValue && LocalWrites; _startupToggle.IsChecked = confirmed; }
                finally { _syncSession = false; }
                if (!ok) _diagStatus.Text = "开机启动设置失败";
            };
            _closeToTray = new CheckBox { Content = "关闭或最小化主窗口时隐藏到托盘", IsChecked = _prefs.CloseToTray,
                Foreground = Theme.TextPrimary, Margin = new Thickness(0, 8, 0, 8) };
            _closeToTray.Click += delegate
            {
                bool old = _prefs.CloseToTray;
                _prefs.CloseToTray = _closeToTray.IsChecked == true;
                if (!SavePreferences(PreferenceField.CloseToTray)) _closeToTray.IsChecked = _prefs.CloseToTray = old;
            };
            panel.Children.Add(_closeToTray);
            var frequency = _frequency = new CheckBox { Content = "显示 CPU 频率", IsChecked = _prefs.ShowCpuFrequency,
                Foreground = Theme.TextPrimary, Margin = new Thickness(0, 0, 0, 12) };
            frequency.Click += delegate
            {
                bool old = _prefs.ShowCpuFrequency;
                _prefs.ShowCpuFrequency = frequency.IsChecked == true;
                if (!SavePreferences(PreferenceField.ShowCpuFrequency)) frequency.IsChecked = _prefs.ShowCpuFrequency = old;
                UpdateUi(_client.GetState());
            };
            panel.Children.Add(frequency);
            Button export = CreateSecondaryButton("一键导出诊断报告"); export.IsEnabled = !_readOnly; panel.Children.Add(export); _diagStatus = new TextBlock { Foreground = Theme.TextSecondary, TextWrapping = TextWrapping.Wrap }; panel.Children.Add(_diagStatus);
            export.Click += delegate { if (_readOnly) return; try { _diagStatus.Text = SessionHardware.ExportDiagnosticsReport(_client.GetState(), _session, _lastEvent, WinKeyState, AppInfo.Version); } catch (Exception ex) { _diagStatus.Text = "导出失败：" + ex.Message; } };
            card.Child = panel; return card;
        }
        private bool SavePreferences(PreferenceField changed)
        {
            if (_readOnly) return false;
            if (_isDemo) return true;
            if (!_prefs.Save(_prefsPath, changed))
            {
                _sessionStatus.Text = _diagStatus.Text = "无法保存设置，请检查文件或稍后重试。";
                return false;
            }
            SyncPreferences();
            if (_host != null)
            {
                if (!_host.Signal("ReloadSettings")) _diagStatus.Text = "设置已保存，原生托盘暂不可用。";
            }
            return true;
        }

        private UIElement BuildSessionCard()
        {
            Border card = CreateCard(); var panel = new StackPanel(); panel.Children.Add(new TextBlock { Text = "会话快捷控制", FontWeight = FontWeights.Bold, Foreground = Theme.TextPrimary });
            _sessionStatus = new TextBlock { Text = "读取中…", Foreground = Theme.TextSecondary, Margin = new Thickness(0, 6, 0, 6) }; panel.Children.Add(_sessionStatus);
            _refreshRates = new WrapPanel(); panel.Children.Add(_refreshRates);
            _autoRefreshByPower = new CheckBox
            {
                Content = "插电自动高刷 / 离电自动 60 Hz",
                ToolTip = "插电选最高刷新率，离电选支持的最低刷新率（至少 60 Hz）。",
                Foreground = Theme.TextPrimary,
                Margin = new Thickness(0, 6, 0, 6),
                IsEnabled = LocalWrites && _prefs.AutoRefreshByPower,
                IsChecked = _prefs.AutoRefreshByPower
            };
            _autoRefreshByPower.Click += delegate
            {
                bool old = _prefs.AutoRefreshByPower;
                _prefs.AutoRefreshByPower = _autoRefreshByPower.IsChecked == true;
                if (!SavePreferences(PreferenceField.AutoRefreshByPower))
                {
                    _autoRefreshByPower.IsChecked = _prefs.AutoRefreshByPower = old;
                    return;
                }
                UpdateAutoRefreshToggle();
                if (_host == null && AutoRefreshByPowerChanged != null) AutoRefreshByPowerChanged(this, EventArgs.Empty);
            };
            panel.Children.Add(_autoRefreshByPower);
            panel.Children.Add(CreateStatRow("屏幕亮度", out _brightnessValue));
            _brightness = new Slider { Minimum = 0, Maximum = 100, IsEnabled = false, Margin = new Thickness(0, 0, 0, 12) };
            panel.Children.Add(_brightness);
            _brightnessWrite = ConnectSessionSlider(_brightness, SessionHardware.BrightnessRequests, SessionHardware.SetBrightnessPercent, "亮度设置失败");
            panel.Children.Add(CreateStatRow("扬声器音量", out _volumeValue));
            _speakerVolume = new Slider { Minimum = 0, Maximum = 100, IsEnabled = false, Margin = new Thickness(0, 0, 0, 8) };
            panel.Children.Add(_speakerVolume);
            _volumeWrite = ConnectSessionSlider(_speakerVolume, SessionHardware.VolumeRequests, SessionHardware.SetSpeakerVolume, "音量设置失败");

            var audio = new WrapPanel { Margin = new Thickness(0, 0, 0, 12) };
            _micButton = CreateSecondaryButton("麦克风：未知");
            _micButton.IsEnabled = false;
            _micButton.Click += async delegate
            {
                if (!LocalWrites || _session == null || !_session.MicMuted.HasValue) return;
                bool targetMuted = !_session.MicMuted.Value;
                _micButton.IsEnabled = false;
                try
                {
                    bool? muted = await _windowLifetime.Run(() => Task.Run(() => SessionHardware.SetMicMuted(targetMuted, WindowToken), WindowToken));
                    if (muted.HasValue) SessionOsd("microphoneMute", muted.Value ? "muted" : "unmuted");
                    if (CanUpdateWindow) await RefreshSessionAsync();
                    if (CanUpdateWindow && !muted.HasValue) _sessionStatus.Text = "麦克风静音切换未获确认。";
                }
                catch (OperationCanceledException) { }
            };
            audio.Children.Add(_micButton);
            _speakerMute = new CheckBox { Content = "扬声器静音", IsChecked = null, Foreground = Theme.TextPrimary, IsEnabled = false,
                Margin = new Thickness(14, 0, 14, 0), VerticalAlignment = VerticalAlignment.Center };
            audio.Children.Add(_speakerMute);
            _speakerMute.Click += async delegate
            {
                if (!LocalWrites) return;
                bool mute = _speakerMute.IsChecked == true;
                long sequence = SessionHardware.MuteRequests.Reserve();
                try
                {
                    await _windowLifetime.Run(() => Task.Run(() => SessionHardware.SetSpeakerMute(mute, sequence, WindowToken), WindowToken));
                    if (CanUpdateWindow) await RefreshSessionAsync();
                }
                catch (OperationCanceledException) { }
            };
            _winKeyToggle = new CheckBox { Content = "Win 键锁", Foreground = Theme.TextPrimary,
                VerticalAlignment = VerticalAlignment.Center, IsEnabled = LocalWrites && _winKeyLocker != null };
            audio.Children.Add(_winKeyToggle);
            SyncWinKey();
            _winKeyToggle.Click += SetWinKeyTarget;
            panel.Children.Add(audio);
            panel.Children.Add(BuildRadioRow(WirelessKind.Wifi, out _wifiSummary, out _wifiButton));
            panel.Children.Add(BuildRadioRow(WirelessKind.Bluetooth, out _bluetoothSummary, out _bluetoothButton));
            _firmwareStatus = new TextBlock { Foreground = Theme.TextSecondary, TextWrapping = TextWrapping.Wrap }; panel.Children.Add(_firmwareStatus);
            Button refresh = CreateSecondaryButton("刷新会话状态"); refresh.ToolTip = "SSID 不可用时将查询 WLAN 连接详情，Windows 可能请求位置权限。"; refresh.Click += async delegate { try { await _sessionReads.Request(ReadSessionAsync, true); } catch (OperationCanceledException) { } }; panel.Children.Add(refresh); card.Child = panel; Loaded += async delegate { try { await RefreshSessionAsync(); } catch (OperationCanceledException) { } }; return card;
        }
        private UIElement BuildRadioRow(WirelessKind kind, out TextBlock summary, out Button toggle)
        {
            bool wifi = kind == WirelessKind.Wifi;
            var row = new DockPanel { Margin = new Thickness(0, 0, 0, 10) };
            var settings = CreateSecondaryButton("设置");
            string uri = wifi ? "ms-settings:network-wifi" : "ms-settings:bluetooth";
            settings.Click += delegate { if (!SessionHardware.OpenWindowsSettings(uri)) _sessionStatus.Text = "无法打开 Windows 设置。"; };
            DockPanel.SetDock(settings, Dock.Right);
            row.Children.Add(settings);
            toggle = CreateSecondaryButton("切换");
            toggle.IsEnabled = false;
            toggle.Margin = new Thickness(8, 0, 8, 0);
            toggle.Click += async delegate { await ToggleRadioAsync(kind); };
            DockPanel.SetDock(toggle, Dock.Right);
            row.Children.Add(toggle);
            row.Children.Add(new TextBlock { Text = wifi ? "Wi-Fi" : "蓝牙", Width = 66, VerticalAlignment = VerticalAlignment.Center });
            summary = new TextBlock { Text = "读取中…", Foreground = Theme.TextSecondary,
                VerticalAlignment = VerticalAlignment.Center, TextWrapping = TextWrapping.Wrap };
            row.Children.Add(summary);
            return row;
        }

        private async Task ToggleRadioAsync(WirelessKind kind)
        {
            if (_radioBusy || _session == null || !LocalWrites) return;
            bool wifi = kind == WirelessKind.Wifi;
            if (!(wifi ? _session.WifiCanToggle : _session.BluetoothCanToggle)) return;
            RadioPowerState? before = wifi ? _session.WifiRadioState : _session.BluetoothRadioState;
            RadioPowerState target = before == RadioPowerState.On ? RadioPowerState.Off : RadioPowerState.On;
            _radioBusy = true;
            UpdateWirelessControls();
            try
            {
                RadioToggleResult result = await _windowLifetime.Run(() => SessionHardware.SetRadioStateAsync(kind, target, WindowToken));
                if (!CanUpdateWindow) return;
                if (result.Ok) SessionOsd(wifi ? "wifi" : "bluetooth", result.ConfirmedState == RadioPowerState.On ? "on" : "off");
                if (!result.Ok) _sessionStatus.Text = result.Error;
                await RefreshSessionAsync();
                if (CanUpdateWindow && !result.Ok) _sessionStatus.Text = result.Error;
            }
            catch (OperationCanceledException) { }
            finally { _radioBusy = false; if (CanUpdateWindow) UpdateWirelessControls(); }
        }

        private void UpdateWirelessControls()
        {
            _wifiSummary.Text = Formatting.FormatWifiSummary(_session);
            _bluetoothSummary.Text = Formatting.FormatBluetoothSummary(_session);
            _wifiButton.Content = ToggleLabel(_session.WifiRadioState);
            _bluetoothButton.Content = ToggleLabel(_session.BluetoothRadioState);
            bool writable = !_radioBusy && LocalWrites;
            _wifiButton.IsEnabled = writable && _session.WifiCanToggle;
            _bluetoothButton.IsEnabled = writable && _session.BluetoothCanToggle;
        }

        private static string ToggleLabel(RadioPowerState? state)
        {
            return state == RadioPowerState.On ? "关闭" : state == RadioPowerState.Off ? "开启" : "切换";
        }

        private SliderWriteState ConnectSessionSlider(Slider slider, OrderedDeviceWrites requests, Func<int, long, CancellationToken, bool> write, string error)
        {
            var state = new SliderWriteState { Write = write, Error = error, Timer = new DispatcherTimer() };
            state.Timer.Interval = TimeSpan.FromMilliseconds(120);
            state.Timer.Tick += async delegate { state.Timer.Stop(); await FlushSessionSliderAsync(state); };
            slider.ValueChanged += delegate {
                if (!LocalWrites || _suppressSessionSliderEvents) return;
                state.Target = (int)slider.Value;
                if (slider == _brightness) _brightnessValue.Text = Formatting.FormatPercent(state.Target);
                else _volumeValue.Text = Formatting.FormatSpeaker(state.Target, _speakerMute.IsChecked);
                state.Sequence = requests.Reserve();
                state.Pending = true;
                Interlocked.Increment(ref _sessionRefreshSeq);
                state.Timer.Stop(); state.Timer.Start();
            };
            slider.AddHandler(Thumb.DragCompletedEvent, new DragCompletedEventHandler(async delegate {
                state.Timer.Stop(); await FlushSessionSliderAsync(state);
            }));
            return state;
        }

        private async Task FlushSessionSliderAsync(SliderWriteState state)
        {
            if (state.Busy || !state.Pending || !CanUpdateWindow) return;
            state.Busy = true;
            state.Pending = false;
            int target = state.Target;
            long sequence = state.Sequence;
            bool ok = false;
            try { ok = await _windowLifetime.Run(() => Task.Run(() => state.Write(target, sequence, WindowToken), WindowToken)); }
            catch (OperationCanceledException) { return; }
            finally { state.Busy = false; }
            if (!CanUpdateWindow) return;
            if (state.Pending) {
                if (!state.Timer.IsEnabled) await FlushSessionSliderAsync(state);
                return;
            }
            Interlocked.Increment(ref _sessionRefreshSeq);
            await RefreshSessionAsync();
            if (CanUpdateWindow && sequence == state.Sequence && !ok) _sessionStatus.Text += " · " + state.Error;
        }

        public Task RefreshSessionAsync() { return _sessionReads.Request(ReadSessionAsync, false); }

        private async Task ReadSessionAsync(bool requestWifiDetails)
        {
            long sequence = Interlocked.Increment(ref _sessionRefreshSeq);
            SessionHardwareSnapshot session;
            try
            {
                session = _isDemo ? new SessionHardwareSnapshot {
                    SupportedRefreshHz = new[] { 60, 120 }, RefreshHz = 120, BrightnessPercent = 75, SpeakerVolumePercent = 40,
                    SpeakerMuted = false, MicMuted = false, WifiRadioState = RadioPowerState.On, WifiConnected = true,
                    WifiSsid = "演示网络", BluetoothRadioState = RadioPowerState.Off, BluetoothPresent = true
                } : await _windowLifetime.Run(() => Task.Run(() => SessionHardware.ReadSnapshot(WindowToken, requestWifiDetails), WindowToken));
            }
            catch (OperationCanceledException) { return; }
            if (!CanUpdateWindow || sequence != Interlocked.Read(ref _sessionRefreshSeq)) return;
            _session = session;
            SyncWinKey();
            UpdateAutoRefreshToggle();
            _syncSession = true; _suppressSessionSliderEvents = true;
            try {
                _brightness.IsEnabled = session.BrightnessPercent.HasValue && LocalWrites; if (session.BrightnessPercent.HasValue && !_brightnessWrite.Pending && !_brightnessWrite.Busy) _brightness.Value = session.BrightnessPercent.Value;
                _speakerVolume.IsEnabled = session.SpeakerVolumePercent.HasValue && LocalWrites; if (session.SpeakerVolumePercent.HasValue && !_volumeWrite.Pending && !_volumeWrite.Busy) _speakerVolume.Value = session.SpeakerVolumePercent.Value;
            } finally { _suppressSessionSliderEvents = false; }
            _speakerMute.IsEnabled = session.SpeakerMuted.HasValue && LocalWrites; _speakerMute.IsChecked = session.SpeakerMuted;
            _startupToggle.IsEnabled = session.StartupEnabled.HasValue && LocalWrites; _startupToggle.IsChecked = session.StartupEnabled; _syncSession = false;
            _sessionStatus.Text = "屏幕刷新率：" + (session.RefreshHz.HasValue ? session.RefreshHz.Value + " Hz" : "不可用");
            _micButton.IsEnabled = session.MicMuted.HasValue && LocalWrites;
            _micButton.Content = "麦克风：" + (session.MicMuted.HasValue ? session.MicMuted.Value ? "已静音" : "已开启" : "未知");
            if (!_brightnessWrite.Pending && !_brightnessWrite.Busy) _brightnessValue.Text = Formatting.FormatPercent(session.BrightnessPercent);
            if (!_volumeWrite.Pending && !_volumeWrite.Busy) _volumeValue.Text = Formatting.FormatSpeaker(session.SpeakerVolumePercent, session.SpeakerMuted);
            UpdateWirelessControls();
            _refreshRates.Children.Clear();
            foreach (int hz in session.SupportedRefreshHz)
            {
                int target = hz;
                Button button = CreateSecondaryButton(hz + " Hz");
                button.Margin = new Thickness(0, 0, 6, 0);
                bool selected = hz == session.RefreshHz;
                StyleSelectionButton(button, selected);
                button.IsEnabled = LocalWrites && !selected;
                button.Click += async delegate
                {
                    try
                    {
                        if (!LocalWrites) return;
                        long sequenceId = SessionHardware.ReserveRefreshRate();
                        RefreshRateResult result = await _windowLifetime.Run(() => Task.Run(() => SessionHardware.SetRefreshRate(target, sequenceId, WindowToken), WindowToken));
                        if (!CanUpdateWindow) return;
                        if (result.Ok) SessionOsd("refreshRate", result.ConfirmedHz + " Hz");
                        await RefreshSessionAsync();
                        if (CanUpdateWindow && !result.Ok) _sessionStatus.Text = result.Error;
                    }
                    catch (OperationCanceledException) { }
                };
                _refreshRates.Children.Add(button);
            }
            UpdateUi(_client.GetState());
        }
        private void UpdateAutoRefreshToggle()
        {
            bool multipleRates = _session != null && SessionHardware.SelectAutoRefreshRate(true, null, _session.SupportedRefreshHz).HasValue;
            _autoRefreshByPower.IsEnabled = LocalWrites && (_prefs.AutoRefreshByPower || multipleRates);
        }
        private static string SessionBool(bool? value) { return value.HasValue ? (value.Value ? "是" : "否") : "未知"; }

        private UIElement BuildHeader()
        {
            var grid = new Grid { Margin = new Thickness(0, 0, 0, 12) };
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            var left = new StackPanel();
            var titleRow = new StackPanel { Orientation = Orientation.Horizontal };
            titleRow.Children.Add(new TextBlock
            {
                Text = "机械革命控制台",
                FontSize = 21,
                FontWeight = FontWeights.Bold,
                Foreground = Theme.TextPrimary
            });

            _demoBadge = new Border
            {
                Margin = new Thickness(10, 0, 0, 0),
                Padding = new Thickness(8, 2, 8, 2),
                CornerRadius = new CornerRadius(6),
                Background = Theme.AccentDemoTint,
                BorderBrush = Theme.AccentDemo,
                BorderThickness = new Thickness(1),
                VerticalAlignment = VerticalAlignment.Center,
                Visibility = Visibility.Collapsed,
                Child = new TextBlock
                {
                    Text = "演示数据",
                    FontSize = 11,
                    FontWeight = FontWeights.Bold,
                    Foreground = Theme.AccentDemo
                }
            };
            titleRow.Children.Add(_demoBadge);

            _deviceModelText = new TextBlock
            {
                Margin = new Thickness(0, 3, 0, 0),
                FontSize = 12,
                Foreground = Theme.TextSecondary,
                Text = "正在读取设备信息..."
            };

            left.Children.Add(titleRow);
            left.Children.Add(_deviceModelText);

            var right = new StackPanel
            {
                Orientation = Orientation.Horizontal,
                VerticalAlignment = VerticalAlignment.Center
            };

            _connectionDot = new Ellipse
            {
                Width = 8,
                Height = 8,
                Fill = Theme.TextMuted,
                VerticalAlignment = VerticalAlignment.Center,
                Margin = new Thickness(0, 0, 6, 0)
            };
            _connectionText = new TextBlock
            {
                FontSize = 12,
                FontWeight = FontWeights.SemiBold,
                Foreground = Theme.TextSecondary,
                VerticalAlignment = VerticalAlignment.Center,
                Text = "正在连接"
            };
            var pillRow = new StackPanel { Orientation = Orientation.Horizontal };
            pillRow.Children.Add(_connectionDot);
            pillRow.Children.Add(_connectionText);

            _connectionPill = new Border
            {
                Padding = new Thickness(10, 5, 10, 5),
                CornerRadius = new CornerRadius(14),
                Background = Theme.CardBg,
                BorderBrush = Theme.BorderSubtle,
                BorderThickness = new Thickness(1),
                Margin = new Thickness(0, 0, 8, 0),
                Child = pillRow
            };

            _refreshBtn = CreateSecondaryButton("刷新");
            _refreshBtn.Click += async delegate
            {
                _refreshBtn.IsEnabled = false;
                try
                {
                    await _windowLifetime.Run(() => _client.RefreshNowAsync(WindowToken));
                }
                catch (OperationCanceledException) { }
                finally
                {
                    if (CanUpdateWindow) _refreshBtn.IsEnabled = true;
                }
            };

            right.Children.Add(_connectionPill);
            right.Children.Add(_refreshBtn);

            Grid.SetColumn(left, 0);
            Grid.SetColumn(right, 1);
            grid.Children.Add(left);
            grid.Children.Add(right);
            return grid;
        }

        private UIElement BuildBanners()
        {
            var stack = new StackPanel();

            _demoBanner = new Border
            {
                Margin = new Thickness(0, 0, 0, 10),
                Padding = new Thickness(12, 8, 12, 8),
                CornerRadius = new CornerRadius(8),
                Background = Theme.AccentDemoTint,
                BorderBrush = Theme.AccentDemo,
                BorderThickness = new Thickness(1),
                Visibility = Visibility.Collapsed,
                Child = new TextBlock
                {
                    Text = "当前处于独立演示模式（演示数据），所有读数和切换均在本地模拟，不会修改本机硬件状态。",
                    FontSize = 12,
                    Foreground = Theme.TextPrimary,
                    TextWrapping = TextWrapping.Wrap
                }
            };

            _staleBannerText = new TextBlock
            {
                FontSize = 12,
                Foreground = Theme.TextPrimary,
                TextWrapping = TextWrapping.Wrap
            };
            var staleRow = new StackPanel { Orientation = Orientation.Horizontal };
            staleRow.Children.Add(new Path
            {
                Width = 15,
                Height = 15,
                Stretch = Stretch.Uniform,
                Fill = Theme.AccentPerformance,
                Data = Theme.GetIconGeometry("warning"),
                Margin = new Thickness(0, 1, 8, 0),
                VerticalAlignment = VerticalAlignment.Top
            });
            staleRow.Children.Add(_staleBannerText);

            _staleBanner = new Border
            {
                Margin = new Thickness(0, 0, 0, 10),
                Padding = new Thickness(12, 8, 12, 8),
                CornerRadius = new CornerRadius(8),
                Background = Theme.AccentPerformanceTint,
                BorderBrush = Theme.AccentPerformance,
                BorderThickness = new Thickness(1),
                Visibility = Visibility.Collapsed,
                Child = staleRow
            };

            stack.Children.Add(_demoBanner);
            stack.Children.Add(_staleBanner);
            return stack;
        }

        private UIElement BuildModeCard()
        {
            var card = CreateCard();
            var stack = new StackPanel();

            var topRow = new Grid { Margin = new Thickness(0, 0, 0, 10) };
            topRow.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            topRow.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            var titleStack = new StackPanel();
            titleStack.Children.Add(new TextBlock
            {
                Text = "性能档位",
                FontSize = 14,
                FontWeight = FontWeights.SemiBold,
                Foreground = Theme.TextPrimary
            });
            titleStack.Children.Add(new TextBlock
            {
                Text = "向本机服务请求切档，界面以固件最后一次有效读回为准",
                FontSize = 11.5,
                Foreground = Theme.TextMuted,
                Margin = new Thickness(0, 2, 0, 0)
            });

            _confirmedModeText = new TextBlock
            {
                FontSize = 20,
                FontWeight = FontWeights.Bold,
                Foreground = Theme.AccentBalanced,
                VerticalAlignment = VerticalAlignment.Center,
                Text = "未知"
            };

            Grid.SetColumn(titleStack, 0);
            Grid.SetColumn(_confirmedModeText, 1);
            topRow.Children.Add(titleStack);
            topRow.Children.Add(_confirmedModeText);

            var btnGrid = new Grid { Margin = new Thickness(0, 2, 0, 8) };
            btnGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            btnGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(10) });
            btnGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });

            _balancedBtn = CreateModeButton("平衡模式", "安静均衡 · 双烤参考约 17 W");
            _performanceBtn = CreateModeButton("性能模式", "高负载释放 · 双烤参考约 30 W");

            _balancedBtn.Click += async delegate { await RequestModeSwitchAsync("balanced"); };
            _performanceBtn.Click += async delegate { await RequestModeSwitchAsync("performance"); };

            Grid.SetColumn(_balancedBtn, 0);
            Grid.SetColumn(_performanceBtn, 2);
            btnGrid.Children.Add(_balancedBtn);
            btnGrid.Children.Add(_performanceBtn);

            _modeFeedbackText = new TextBlock
            {
                FontSize = 12,
                Foreground = Theme.TextSecondary,
                TextWrapping = TextWrapping.Wrap,
                Text = "等待服务端能力与档位读回"
            };

            _modeCapabilityHint = new TextBlock
            {
                FontSize = 11,
                Foreground = Theme.TextMuted,
                Margin = new Thickness(0, 3, 0, 0),
                TextWrapping = TextWrapping.Wrap,
                Visibility = Visibility.Collapsed
            };

            stack.Children.Add(topRow);
            stack.Children.Add(btnGrid);
            stack.Children.Add(_modeFeedbackText);
            stack.Children.Add(_modeCapabilityHint);

            card.Child = stack;
            return card;
        }

        private UIElement BuildTelemetryGrid()
        {
            var outer = new Grid { Margin = new Thickness(0, 0, 0, 12) };
            outer.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1.2, GridUnitType.Star) });
            outer.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(12) });
            outer.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1.0, GridUnitType.Star) });

            // Left: CPU Package Power + Sparkline + CPU Frequency
            var powerCard = CreateCard();
            powerCard.Margin = new Thickness(0);
            var powerStack = new StackPanel();
            powerStack.Children.Add(new TextBlock
            {
                Text = "CPU 封装功耗",
                FontSize = 13,
                FontWeight = FontWeights.SemiBold,
                Foreground = Theme.TextSecondary
            });

            _powerValueText = new TextBlock
            {
                Text = "不可用",
                FontSize = 28,
                FontWeight = FontWeights.Bold,
                Foreground = Theme.TextPrimary,
                Margin = new Thickness(0, 4, 0, 2)
            };
            powerStack.Children.Add(_powerValueText);

            _cpuFreqRow = new StackPanel
            {
                Orientation = Orientation.Horizontal,
                Margin = new Thickness(0, 0, 0, 8)
            };
            _cpuFreqRow.Children.Add(new TextBlock
            {
                Text = "CPU 频率：",
                FontSize = 12,
                Foreground = Theme.TextMuted
            });
            _cpuFreqText = new TextBlock
            {
                Text = "不可用",
                FontSize = 12,
                FontWeight = FontWeights.SemiBold,
                Foreground = Theme.TextSecondary
            };
            _cpuFreqRow.Children.Add(_cpuFreqText);
            powerStack.Children.Add(_cpuFreqRow);

            var sparkBorder = new Border
            {
                Height = 56,
                CornerRadius = new CornerRadius(6),
                Background = Theme.CanvasBg,
                BorderBrush = Theme.BorderSubtle,
                BorderThickness = new Thickness(1),
                Padding = new Thickness(4)
            };
            var sparkCanvas = new Canvas { ClipToBounds = true };
            _sparklineArea = new Polygon
            {
                Fill = new SolidColorBrush(Color.FromArgb(40, 56, 189, 248))
            };
            _sparkline = new Polyline
            {
                Stroke = Theme.AccentBalanced,
                StrokeThickness = 1.8,
                StrokeLineJoin = PenLineJoin.Round
            };
            sparkCanvas.Children.Add(_sparklineArea);
            sparkCanvas.Children.Add(_sparkline);
            sparkCanvas.SizeChanged += delegate { RedrawSparkline(sparkCanvas); };
            sparkBorder.Child = sparkCanvas;
            powerStack.Children.Add(sparkBorder);

            _sparklineRangeText = new TextBlock
            {
                FontSize = 10.5,
                Foreground = Theme.TextMuted,
                Margin = new Thickness(0, 4, 0, 0),
                Text = "来源：Windows Energy Meter (RAPL)"
            };
            powerStack.Children.Add(_sparklineRangeText);
            powerCard.Child = powerStack;

            // Right: AC, Battery, Charging, Timestamp
            var supplyCard = CreateCard();
            supplyCard.Margin = new Thickness(0);
            var supplyStack = new StackPanel();
            supplyStack.Children.Add(new TextBlock
            {
                Text = "供电与电池",
                FontSize = 13,
                FontWeight = FontWeights.SemiBold,
                Foreground = Theme.TextSecondary,
                Margin = new Thickness(0, 0, 0, 8)
            });

            supplyStack.Children.Add(CreateStatRow("供电方式", out _acText));
            supplyStack.Children.Add(CreateStatRow("电池电量", out _batteryPercentText));

            _batteryBarTrack = new Border
            {
                Height = 6,
                CornerRadius = new CornerRadius(3),
                Background = Theme.CanvasBg,
                BorderBrush = Theme.BorderSubtle,
                BorderThickness = new Thickness(1),
                Margin = new Thickness(0, 0, 0, 8),
                HorizontalAlignment = HorizontalAlignment.Stretch
            };
            _batteryBarFill = new Border
            {
                Height = 4,
                CornerRadius = new CornerRadius(2),
                Background = Theme.AccentSuccess,
                HorizontalAlignment = HorizontalAlignment.Left,
                Width = 0
            };
            _batteryBarTrack.Child = _batteryBarFill;
            _batteryBarTrack.SizeChanged += delegate { UpdateBatteryBarWidth(GetCurrentBatteryPercent()); };
            supplyStack.Children.Add(_batteryBarTrack);

            supplyStack.Children.Add(CreateStatRow("充电状态", out _chargingText));
            supplyStack.Children.Add(CreateStatRow("采集时间", out _timestampText));

            _revisionText = new TextBlock
            {
                FontSize = 10.5,
                Foreground = Theme.TextMuted,
                Margin = new Thickness(0, 4, 0, 0),
                Text = "修订号：--"
            };
            supplyStack.Children.Add(_revisionText);
            supplyCard.Child = supplyStack;

            Grid.SetColumn(powerCard, 0);
            Grid.SetColumn(supplyCard, 2);
            outer.Children.Add(powerCard);
            outer.Children.Add(supplyCard);
            return outer;
        }

        private UIElement BuildHotkeyCard()
        {
            var card = CreateCard();
            var stack = new StackPanel();

            var top = new Grid();
            top.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            top.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            var left = new StackPanel();
            left.Children.Add(new TextBlock
            {
                Text = "热键事件与本应用 OSD 提示",
                FontSize = 14,
                FontWeight = FontWeights.SemiBold,
                Foreground = Theme.TextPrimary
            });
            left.Children.Add(new TextBlock
            {
                Text = "本应用可独立显示热键与会话操作提示。新配置默认开启，可在此处或托盘菜单调整。",
                FontSize = 11.5,
                Foreground = Theme.TextMuted,
                Margin = new Thickness(0, 2, 10, 0),
                TextWrapping = TextWrapping.Wrap
            });

            _osdToggle = CreateSwitchButton("本应用 OSD", _prefs.OsdEnabled);
            _osdToggle.Checked += delegate { OnOsdToggleInteraction(true); };
            _osdToggle.Unchecked += delegate { OnOsdToggleInteraction(false); };

            Grid.SetColumn(left, 0);
            Grid.SetColumn(_osdToggle, 1);
            top.Children.Add(left);
            top.Children.Add(_osdToggle);
            stack.Children.Add(top);

            var durations = new StackPanel { Orientation = Orientation.Horizontal, Margin = new Thickness(0, 8, 0, 0) };
            var durationLabel = new TextBlock { Foreground = Theme.TextSecondary, VerticalAlignment = VerticalAlignment.Center };
            durations.Children.Add(durationLabel);
            int[] presets = { 1200, 1800, 2500 };
            Action updateDuration = _syncDuration = delegate
            {
                durationLabel.Text = Array.IndexOf(presets, _prefs.OsdDurationMs) >= 0 ? "显示时长" :
                    string.Format(CultureInfo.InvariantCulture, "显示时长（当前 {0:0.###} 秒）", _prefs.OsdDurationMs / 1000.0);
                for (int i = 0; i < presets.Length; i++)
                    StyleSelectionButton((Button)durations.Children[i + 1], presets[i] == _prefs.OsdDurationMs);
            };
            foreach (int ms in presets)
            {
                Button preset = CreateSecondaryButton(string.Format(CultureInfo.InvariantCulture, "{0:0.0} 秒", ms / 1000.0));
                preset.IsEnabled = !_readOnly;
                preset.Margin = new Thickness(6, 0, 0, 0);
                preset.Click += delegate
                {
                    int old = _prefs.OsdDurationMs;
                    _prefs.OsdDurationMs = ms;
                    if (!SavePreferences(PreferenceField.OsdDurationMs)) _prefs.OsdDurationMs = old;
                    updateDuration();
                };
                durations.Children.Add(preset);
            }
            updateDuration();
            stack.Children.Add(durations);

            _hotkeyStreamText = new TextBlock
            {
                Margin = new Thickness(0, 10, 0, 2),
                FontSize = 12,
                Foreground = Theme.TextSecondary,
                Text = "热键订阅：等待建立连接..."
            };
            _lastHotkeyText = new TextBlock
            {
                FontSize = 12,
                Foreground = Theme.TextMuted,
                TextWrapping = TextWrapping.Wrap,
                Text = "最近事件：尚未收到触摸板、键盘背光或功能键事件"
            };

            stack.Children.Add(_hotkeyStreamText);
            stack.Children.Add(_lastHotkeyText);
            card.Child = stack;
            return card;
        }

        private UIElement BuildCapabilitiesCard()
        {
            var card = CreateCard();
            var stack = new StackPanel();
            stack.Children.Add(new TextBlock
            {
                Text = "后端能力与功能开放状态",
                FontSize = 14,
                FontWeight = FontWeights.SemiBold,
                Foreground = Theme.TextPrimary
            });
            stack.Children.Add(new TextBlock
            {
                Text = "控件严格按后端 getCapabilities 的 readable / writable / reason 开放",
                FontSize = 11.5,
                Foreground = Theme.TextMuted,
                Margin = new Thickness(0, 2, 0, 8)
            });

            _liveCapsPanel = new WrapPanel { Margin = new Thickness(0, 0, 0, 8) };
            _futureCapsPanel = new WrapPanel();
            stack.Children.Add(new TextBlock { Text = "会话能力", Foreground = Theme.TextSecondary });
            _sessionCapsPanel = new WrapPanel(); stack.Children.Add(_sessionCapsPanel);

            stack.Children.Add(_liveCapsPanel);
            stack.Children.Add(new TextBlock
            {
                Text = "扩展能力",
                FontSize = 11.5,
                Foreground = Theme.TextMuted,
                Margin = new Thickness(0, 2, 0, 6)
            });
            stack.Children.Add(_futureCapsPanel);

            card.Child = stack;
            return card;
        }

        private UIElement BuildDemoPanel()
        {
            _demoPanel = CreateCard();
            _demoPanel.BorderBrush = Theme.AccentDemo;
            var stack = new StackPanel();
            stack.Children.Add(new TextBlock
            {
                Text = "演示控制台（仅演示模式可见）",
                FontSize = 14,
                FontWeight = FontWeights.Bold,
                Foreground = Theme.AccentDemo
            });
            stack.Children.Add(new TextBlock
            {
                Text = "快速切换成功、读回失败、只读权限、断线重连、未知值 (null)、零值 (0) 与热键 OSD 场景",
                FontSize = 11.5,
                Foreground = Theme.TextSecondary,
                Margin = new Thickness(0, 2, 0, 10),
                TextWrapping = TextWrapping.Wrap
            });

            var demoClient = _client as DemoDeviceClient;
            var stateRow = new WrapPanel { Margin = new Thickness(0, 0, 0, 8) };

            _demoNormalBtn = CreateDemoButton("正常态（待机功耗）", delegate
            {
                if (demoClient != null) demoClient.SetScenarioNormal(false);
                _modeFeedbackText.Text = "已切换到正常演示态。";
            });
            _demoDualBurnBtn = CreateDemoButton("双烤参考功耗（~17 W / ~30 W）", delegate
            {
                if (demoClient != null) demoClient.SetScenarioNormal(true);
                _modeFeedbackText.Text = "已切换到双烤参考功耗演示数据（来自实机双烤记录）。";
            });
            stateRow.Children.Add(_demoNormalBtn);
            stateRow.Children.Add(_demoDualBurnBtn);
            stateRow.Children.Add(CreateDemoButton("下次切档读回失败", delegate
            {
                if (demoClient != null) demoClient.SetScenarioReadbackFailure();
                _modeFeedbackText.Text = "已设防：下一次点击「平衡/性能」将返回 ReadbackMismatch。";
                _modeFeedbackText.Foreground = Theme.AccentPerformance;
            }));
            stateRow.Children.Add(CreateDemoButton("只读受限模式", delegate
            {
                if (demoClient != null) demoClient.SetScenarioReadOnly();
                _modeFeedbackText.Text = "已切换为只读能力（禁止切档，显示后端原因）。";
            }));
            stateRow.Children.Add(CreateDemoButton("模拟断线（保留旧快照）", delegate
            {
                if (demoClient != null) demoClient.SimulateDisconnect();
            }));
            stateRow.Children.Add(CreateDemoButton("恢复重连", delegate
            {
                if (demoClient != null) demoClient.SimulateReconnect();
            }));
            stateRow.Children.Add(CreateDemoButton("不可用读数 (null)", delegate
            {
                if (demoClient != null) demoClient.SetScenarioAllUnknown();
            }));
            stateRow.Children.Add(CreateDemoButton("合法零值 (0% / 0.0 W)", delegate
            {
                if (demoClient != null) demoClient.SetScenarioZeroValues();
            }));

            stateRow.Children.Add(CreateDemoButton("智能选档演示", async delegate { if (demoClient != null) { demoClient.SetScenarioNormal(false); await demoClient.SetPerformancePolicyAsync("smart", false, CancellationToken.None); } }));
            stateRow.Children.Add(CreateDemoButton("日用流畅演示", async delegate { if (demoClient != null) { demoClient.SetScenarioNormal(false); await demoClient.SetDailySmoothAsync(true, CancellationToken.None); } }));
            stateRow.Children.Add(CreateDemoButton("模拟 0.4.0 旧版后端", delegate { if (demoClient != null) demoClient.SimulateLegacy04(); }));
            stateRow.Children.Add(CreateDemoButton("模拟 0.3.1 旧版后端", delegate { if (demoClient != null) demoClient.SimulateLegacy(); }));
            var osdRow = new WrapPanel();
            osdRow.Children.Add(CreateDemoButton("OSD：触摸板关", delegate { TriggerDemoHotkey(demoClient, "touchpad", "off", 0x30); }));
            osdRow.Children.Add(CreateDemoButton("OSD：触摸板开", delegate { TriggerDemoHotkey(demoClient, "touchpad", "on", 0x31); }));
            osdRow.Children.Add(CreateDemoButton("OSD：键盘灯关", delegate { TriggerDemoHotkey(demoClient, "keyboardBacklight", "off", 0x20); }));
            osdRow.Children.Add(CreateDemoButton("OSD：键盘灯半亮", delegate { TriggerDemoHotkey(demoClient, "keyboardBacklight", "low", 0x21); }));
            osdRow.Children.Add(CreateDemoButton("OSD：键盘灯高亮", delegate { TriggerDemoHotkey(demoClient, "keyboardBacklight", "high", 0x22); }));
            osdRow.Children.Add(CreateDemoButton("OSD：麦克风键(未知)", delegate { TriggerDemoHotkey(demoClient, "microphoneMute", null, 0xA1); }));
            osdRow.Children.Add(CreateDemoButton("OSD：刷新率键(未知)", delegate { TriggerDemoHotkey(demoClient, "refreshRate", null, 0xA2); }));

            stack.Children.Add(stateRow);
            stack.Children.Add(osdRow);
            _demoPanel.Child = stack;
            return _demoPanel;
        }

        private void TriggerDemoHotkey(DemoDeviceClient demoClient, string action, string state, int code)
        {
            if (demoClient == null)
            {
                return;
            }
            if (!_prefs.OsdEnabled)
            {
                OnOsdToggleInteraction(true);
                SyncOsdToggle(true);
            }
            demoClient.EmitDemoHotkey(action, state, code);
        }

        private async Task RequestModeSwitchAsync(string targetMode)
        {
            if (_readOnly || BackendBusy || _trayBusy || !CanUpdateWindow)
            {
                return;
            }
            _isSwitchingMode = true;
            _modeFeedbackText.Foreground = Theme.AccentBalanced;
            _modeFeedbackText.Text = string.Format("正在向本机服务请求切换到「{0}」并等待固件读回...", Formatting.FormatMode(targetMode));
            NotifyBackendBusy();

            try
            {
                ModeSwitchResult result = await _windowLifetime.Run(() => SwitchModeAsync(targetMode, WindowToken));
                if (!CanUpdateWindow) return;
                if (result.Success)
                {
                    _modeFeedbackText.Foreground = Theme.AccentSuccess;
                    _modeFeedbackText.Text = string.Format("固件已确认当前档位：{0}", Formatting.FormatMode(result.ConfirmedMode));
                }
                else
                {
                    _modeFeedbackText.Foreground = Theme.AccentDanger;
                    _modeFeedbackText.Text = result.ErrorMessage ?? "切档失败，已保持固件实际档位。";
                }
            }
            catch (OperationCanceledException) { }
            catch (Exception ex)
            {
                if (!CanUpdateWindow) return;
                _modeFeedbackText.Foreground = Theme.AccentDanger;
                _modeFeedbackText.Text = "切档异常：" + ex.GetBaseException().Message;
            }
            finally
            {
                _isSwitchingMode = false;
                NotifyBackendBusy();
            }
        }

        private void UpdateUi(DeviceClientState state)
        {
            if (state == null)
            {
                return;
            }

            _demoBadge.Visibility = state.IsDemo ? Visibility.Visible : Visibility.Collapsed;
            _demoBanner.Visibility = state.IsDemo ? Visibility.Visible : Visibility.Collapsed;

            DeviceSnapshot snap = state.Snapshot;
            string modelText = snap != null && !string.IsNullOrEmpty(snap.Model) ? snap.Model : "型号未知";
            string versionText = snap != null && !string.IsNullOrEmpty(snap.ServiceVersion) ? ("后端 " + snap.ServiceVersion) : "后端版本未知";
            _deviceModelText.Text = state.IsDemo
                ? (modelText + " · 演示通道")
                : (modelText + " · " + versionText + " · IPC v1");

            _connectionText.Text = Formatting.FormatConnectionPhase(state.Phase, state.IsDemo);
            if (state.Phase == ConnectionPhase.Connected)
            {
                _connectionDot.Fill = state.IsDemo ? Theme.AccentDemo : Theme.AccentSuccess;
                _connectionText.Foreground = Theme.TextPrimary;
            }
            else if (state.Phase == ConnectionPhase.Reconnecting || state.Phase == ConnectionPhase.Connecting)
            {
                _connectionDot.Fill = Theme.AccentPerformance;
                _connectionText.Foreground = Theme.AccentPerformance;
            }
            else
            {
                _connectionDot.Fill = Theme.AccentDanger;
                _connectionText.Foreground = Theme.AccentDanger;
            }

            if (state.IsSnapshotStale)
            {
                string timeHint = snap != null ? Formatting.FormatTimestampLocal(snap.TimestampUtc) : "未知";
                _staleBannerText.Text = string.Format("旧快照：当前展示的是 {0} 的最后确认状态。{1}",
                    timeHint,
                    state.StaleReason ?? "服务连接中断，恢复连接后将自动刷新。");
                _staleBanner.Visibility = Visibility.Visible;
            }
            else
            {
                _staleBanner.Visibility = Visibility.Collapsed;
            }

            UpdateModeButtons(state);

            if (snap != null)
            {
                _confirmedModeText.Text = Formatting.FormatMode(snap.Mode);
                if (string.Equals(snap.Mode, "performance", StringComparison.Ordinal))
                {
                    _confirmedModeText.Foreground = Theme.AccentPerformance;
                }
                else if (string.Equals(snap.Mode, "balanced", StringComparison.Ordinal))
                {
                    _confirmedModeText.Foreground = Theme.AccentBalanced;
                }
                else
                {
                    _confirmedModeText.Foreground = Theme.TextMuted;
                }

                _powerValueText.Text = Formatting.FormatPackageW(snap.PackageW);
                _powerValueText.Foreground = snap.PackageW.HasValue ? Theme.TextPrimary : Theme.TextMuted;

                _cpuFreqRow.Visibility = _prefs.ShowCpuFrequency ? Visibility.Visible : Visibility.Collapsed;
                _cpuFreqText.Text = Formatting.FormatCpuMHz(snap.CpuMHz);

                if (!state.IsSnapshotStale && snap.PackageW.HasValue && snap.TimestampUtc.HasValue && snap.TimestampUtc.Value != _lastSparklineTimeUtc)
                {
                    _lastSparklineTimeUtc = snap.TimestampUtc.Value;
                    _powerHistory.Enqueue(snap.PackageW.Value);
                    while (_powerHistory.Count > MaxPowerSamples)
                    {
                        _powerHistory.Dequeue();
                    }
                    RedrawSparkline(_sparkline.Parent as Canvas);
                }

                _acText.Text = Formatting.FormatAc(snap.Ac);
                _batteryPercentText.Text = Formatting.FormatBatteryPercent(snap.BatteryPercent);
                _chargingText.Text = Formatting.FormatCharging(snap.Charging, snap.Ac);
                _timestampText.Text = Formatting.FormatTimestampLocal(snap.TimestampUtc) + (state.IsSnapshotStale ? " (旧)" : "");
                _revisionText.Text = string.Format("修订号：{0} · 代际：{1}",
                    snap.Revision,
                    snap.DeviceGeneration.HasValue ? snap.DeviceGeneration.Value.ToString(CultureInfo.InvariantCulture) : "--");

                UpdateBatteryBarWidth(snap.BatteryPercent);
            }
            else
            {
                _confirmedModeText.Text = "未知";
                _confirmedModeText.Foreground = Theme.TextMuted;
                _powerValueText.Text = "不可用";
                _powerValueText.Foreground = Theme.TextMuted;
                _cpuFreqRow.Visibility = _prefs.ShowCpuFrequency ? Visibility.Visible : Visibility.Collapsed;
                _cpuFreqText.Text = "不可用";
                _acText.Text = "不可用";
                _batteryPercentText.Text = "不可用";
                _chargingText.Text = "未知";
                _timestampText.Text = "未知";
                _revisionText.Text = "修订号：--";
                UpdateBatteryBarWidth(null);
            }

            if (state.HotkeyStreamAvailable)
            {
                _hotkeyStreamText.Text = state.IsDemo ? "热键订阅：演示通道就绪" : "热键订阅：已连接独立事件通道（等待硬件热键）";
                _hotkeyStreamText.Foreground = Theme.AccentSuccess;
            }
            else
            {
                _hotkeyStreamText.Text = "热键订阅：不可用（" + (state.HotkeyStreamReason ?? "等待重连") + "）";
                _hotkeyStreamText.Foreground = Theme.TextSecondary;
            }

            DeviceSnapshot extraSnap = state.Snapshot;
            _extraTelemetry.Text = "CPU 占用：" + Formatting.FormatCpuPercent(extraSnap != null ? extraSnap.CpuPercent : null) + "    充放电功率：" + Formatting.FormatBatteryRateW(extraSnap != null ? extraSnap.BatteryRateW : null);
            _firmwareStatus.Text = "固件只读：触摸板 " + Formatting.FormatTouchpad(extraSnap != null ? extraSnap.TouchpadEnabled : null) + " · 键盘背光 " + Formatting.FormatKeyboardBacklight(extraSnap != null ? extraSnap.KeyboardBacklight : null) + "（按热键更新） · Fn 锁 " + Formatting.FormatFnLockRaw(extraSnap != null ? extraSnap.FnLockRaw : null) + "（极性未验证）";
            double? health = snap != null ? snap.BatteryHealthPercent : null;
            _statValues["设计容量"].Text = Formatting.FormatWhFromMWh(snap != null ? snap.BatteryDesignMWh : null);
            _statValues["满充容量"].Text = Formatting.FormatWhFromMWh(snap != null ? snap.BatteryFullMWh : null);
            _statValues["健康度"].Text = Formatting.FormatPercent(health) + (health > 100 ? "（满充容量高于标称容量）" : "");
            _statValues["循环次数"].Text = Formatting.FormatCycles(snap != null ? snap.BatteryCycles : null);
            _statValues["限充寄存器"].Text = Formatting.FormatChargeLimit(snap != null ? snap.ChargeLimitMin : null, snap != null ? snap.ChargeLimitMax : null, snap != null ? snap.ChargeMode : null);
            _statValues["风扇 1"].Text = Formatting.FormatFanRaw(snap != null ? snap.Fan1Raw : null);
            _statValues["风扇 2"].Text = Formatting.FormatFanRaw(snap != null ? snap.Fan2Raw : null);
            _statValues["EC TSR4"].Text = Formatting.FormatEcTempRaw(snap != null ? snap.EcTempRaw : null);
            _statValues["ACPI TZ00"].Text = Formatting.FormatAcpiTempC(snap != null ? snap.AcpiTempC : null);
            _statValues["Type-C VBUS"].Text = Formatting.FormatTypeCVbusRaw(snap != null ? snap.TypeCVbusRaw : null);
            _statValues["摄像头连接"].Text = SessionBool(_session != null ? _session.CameraConnected : null);
            _statValues["Wi-Fi 连接"].Text = SessionBool(_session != null ? _session.WifiConnected : null);
            _statValues["蓝牙设备存在"].Text = SessionBool(_session != null ? _session.BluetoothPresent : null);
            _statValues["IPC v1 实例"].Text = snap != null ? snap.InstanceId ?? "未知" : "未知";
            _versions.Text = "前端 " + AppInfo.Version + " · " + versionText;
            FeatureCapability policyCap = state.Capabilities != null ? state.Capabilities.Policy : null; FeatureCapability dailyCap = state.Capabilities != null ? state.Capabilities.DailySmooth : null;
            _smartButton.IsEnabled = !_readOnly && !BackendBusy && !_trayBusy && !state.IsSnapshotStale && state.Phase == ConnectionPhase.Connected && policyCap != null && policyCap.Writable && snap != null && (snap.Policy == "manual" || snap.Policy == "smart"); _batteryOption.IsEnabled = _smartButton.IsEnabled && snap != null && snap.Policy == "smart";
            _dailyButton.IsEnabled = !_readOnly && !BackendBusy && !_trayBusy && !state.IsSnapshotStale && state.Phase == ConnectionPhase.Connected && dailyCap != null && dailyCap.Writable && snap != null && snap.DailySmooth.HasValue;
            _policyStatus.Text = "当前策略：" + Formatting.FormatPolicy(extraSnap != null ? extraSnap.Policy : null) + " · 固件实态：" + Formatting.FormatMode(extraSnap != null ? extraSnap.Mode : null) + " · 日用流畅：" + SessionBool(extraSnap != null ? extraSnap.DailySmooth : null) + (policyCap == null || dailyCap == null ? "\n需 0.4.0 及以上后端服务" : "");
            _displayedPolicy = snap == null ? null : snap.Policy;
            _displayedDaily = snap == null ? null : snap.DailySmooth;
            bool? smart = _displayedPolicy == "smart" ? true : _displayedPolicy == "manual" ? false : (bool?)null;
            bool? daily = snap == null ? null : snap.DailySmooth;
            _smartButton.Content = "智能选档：" + Formatting.FormatTouchpad(smart);
            _dailyButton.Content = "日用流畅：" + Formatting.FormatTouchpad(daily);
            StyleSelectionButton(_smartButton, smart == true);
            StyleSelectionButton(_dailyButton, daily == true);
            if (!BackendBusy && !_trayBusy) _batteryOption.IsChecked = snap != null ? snap.SmartOnBattery : null;
            if (snap != null && snap.DailySmooth == true)
                _policyStatus.Text += "\n日用流畅已调整 Windows 处理器电源设置，关闭后恢复原值。";
            else if (snap != null && snap.Policy == "smart")
                _policyStatus.Text += snap.SmartOnBattery == null ? "\n离电自动升档设置未知，请刷新或选择离电设置。" : snap.SmartOnBattery == true ? "\n插电和离电均可在持续高负载时升至性能档，空闲回落平衡。" :
                    "\n插电持续高负载时自动升至性能档，空闲回落平衡。";
            if (!string.IsNullOrEmpty(_extensionFeedback)) _policyStatus.Text += "\n" + _extensionFeedback;
            RenderCapabilityBadges(state.Capabilities);
        }

        private void UpdateModeButtons(DeviceClientState state)
        {
            bool connected = state != null && state.Phase == ConnectionPhase.Connected;
            FeatureCapability modeCap = (state != null && state.Capabilities != null) ? state.Capabilities.Mode : null;
            bool writable = !_readOnly && connected && !state.IsSnapshotStale && !BackendBusy && !_trayBusy && modeCap != null && modeCap.Writable;
            string currentMode = (state != null && state.Snapshot != null) ? state.Snapshot.Mode : null;

            _balancedBtn.IsEnabled = writable;
            _performanceBtn.IsEnabled = writable;

            StyleModeButton(_balancedBtn, string.Equals(currentMode, "balanced", StringComparison.Ordinal), Theme.AccentBalanced, Theme.AccentBalancedTint);
            StyleModeButton(_performanceBtn, string.Equals(currentMode, "performance", StringComparison.Ordinal), Theme.AccentPerformance, Theme.AccentPerformanceTint);

            if (!connected)
            {
                _modeCapabilityHint.Text = "未连接服务时禁止切档；恢复连接并刷新能力后自动恢复可用。";
                _modeCapabilityHint.Visibility = Visibility.Visible;
            }
            else if (modeCap != null && !modeCap.Writable)
            {
                _modeCapabilityHint.Text = "当前不可切档：" + Formatting.FormatCapabilityReason(modeCap);
                _modeCapabilityHint.Visibility = Visibility.Visible;
            }
            else if (state != null && state.Snapshot != null && !string.IsNullOrEmpty(state.Snapshot.ModeError))
            {
                _modeCapabilityHint.Text = "固件读数异常：" + state.Snapshot.ModeError;
                _modeCapabilityHint.Visibility = Visibility.Visible;
            }
            else
            {
                _modeCapabilityHint.Visibility = Visibility.Collapsed;
            }
        }

        private void RenderCapabilityBadges(DeviceCapabilities caps)
        {
            string[] coreKeys = new string[] { "mode", "ac", "batteryPercent", "charging", "packageW", "cpuMHz", "hotkeys" };
            string[] futureKeys = new string[] { "policy", "dailySmooth", "cpuPercent", "batteryRateW", "fan1Raw", "fan2Raw", "ecTempRaw", "acpiTempC", "typeCVbusRaw", "batteryDesignMWh", "batteryFullMWh", "batteryHealthPercent", "batteryCycles", "chargeLimit", "touchpadEnabled", "fnLockRaw", "keyboardBacklight" };

            var fpBuilder = new System.Text.StringBuilder();
            for (int i = 0; i < coreKeys.Length; i++)
            {
                FeatureCapability c = caps != null ? caps.Get(coreKeys[i]) : null;
                fpBuilder.Append(coreKeys[i]).Append(':');
                if (c != null)
                {
                    fpBuilder.Append(c.Readable ? '1' : '0').Append(c.Writable ? '1' : '0').Append(c.Reason ?? "");
                }
                fpBuilder.Append('|');
            }
            for (int i = 0; i < futureKeys.Length; i++)
            {
                FeatureCapability c = caps != null ? caps.Get(futureKeys[i]) : null;
                fpBuilder.Append(futureKeys[i]).Append(':');
                if (c != null)
                {
                    fpBuilder.Append(c.Readable ? '1' : '0').Append(c.Writable ? '1' : '0').Append(c.Reason ?? "");
                }
                fpBuilder.Append('|');
            }
            fpBuilder.Append("session:").Append(_session != null && _session.RefreshHz.HasValue).Append(_session != null && _session.MicMuted.HasValue).Append(_session != null && _session.BrightnessPercent.HasValue).Append(_session != null && _session.SpeakerVolumePercent.HasValue).Append(_session != null && _session.StartupEnabled.HasValue).Append(_session != null && _session.CameraConnected.HasValue).Append(_session != null && _session.WifiConnected.HasValue).Append(_session != null && _session.BluetoothPresent.HasValue).Append(_winKeyToggle.IsChecked.HasValue);
            bool wifiRead = _session != null && (_session.WifiRadioState.HasValue || _session.WifiConnected.HasValue);
            bool bluetoothRead = _session != null && (_session.BluetoothRadioState.HasValue || _session.BluetoothPresent.HasValue);
            bool wifiWrite = _session != null && _session.WifiCanToggle && LocalWrites;
            bool bluetoothWrite = _session != null && _session.BluetoothCanToggle && LocalWrites;
            fpBuilder.Append(wifiRead).Append(wifiWrite).Append(bluetoothRead).Append(bluetoothWrite);
            string fingerprint = fpBuilder.ToString();
            if (string.Equals(fingerprint, _lastCapsFingerprint, StringComparison.Ordinal))
            {
                return;
            }
            _lastCapsFingerprint = fingerprint;

            _liveCapsPanel.Children.Clear();
            _futureCapsPanel.Children.Clear(); _sessionCapsPanel.Children.Clear();
            AddSessionChip("刷新率", _session != null && _session.RefreshHz.HasValue); AddSessionChip("麦克风", _session != null && _session.MicMuted.HasValue); AddSessionChip("亮度", _session != null && _session.BrightnessPercent.HasValue); AddSessionChip("扬声器", _session != null && _session.SpeakerVolumePercent.HasValue); AddSessionChip("开机自启", _session != null && _session.StartupEnabled.HasValue); AddSessionChip("摄像头", _session != null && _session.CameraConnected.HasValue); AddSessionChip("Wi-Fi", wifiRead, wifiWrite); AddSessionChip("蓝牙", bluetoothRead, bluetoothWrite); AddSessionChip("Win 键锁", _winKeyToggle.IsChecked.HasValue);

            var coreLabels = new Dictionary<string, string>
            {
                { "mode", "性能档位" },
                { "ac", "供电状态" },
                { "batteryPercent", "电池电量" },
                { "charging", "充电状态" },
                { "packageW", "封装功耗" },
                { "cpuMHz", "CPU 频率" },
                { "hotkeys", "固件热键" }
            };

            foreach (string key in coreKeys)
            {
                FeatureCapability cap = caps != null ? caps.Get(key) : null;
                _liveCapsPanel.Children.Add(CreateCapabilityChip(coreLabels[key], cap));
            }

            // Show any future backend-reported capabilities dynamically, or show planned placeholders.
            var futureLabels = new Dictionary<string, string>
            {
                { "policy", "智能选档" },
                { "cpuPercent", "CPU 占用" }, { "batteryRateW", "充放电功率" }, { "fan1Raw", "风扇 1" }, { "fan2Raw", "风扇 2" }, { "ecTempRaw", "EC 温度" }, { "acpiTempC", "ACPI 温度" }, { "typeCVbusRaw", "Type-C VBUS" },
                { "dailySmooth", "日用流畅" },
                { "batteryDesignMWh", "设计容量" }, { "batteryFullMWh", "满充容量" }, { "batteryHealthPercent", "电池健康" }, { "batteryCycles", "循环次数" }, { "touchpadEnabled", "触摸板" }, { "fnLockRaw", "Fn 锁" }, { "keyboardBacklight", "键盘背光" },
                { "chargeLimit", "充电上限" },
                { "fanControl", "风扇控制" },
                { "wireless", "无线开关" },
                { "camera", "摄像头开关" },
                { "winKeyLock", "Win 键锁" }
            };

            foreach (string key in futureKeys)
            {
                FeatureCapability cap = caps != null ? caps.Get(key) : null;
                if (cap != null)
                {
                    _futureCapsPanel.Children.Add(CreateCapabilityChip(futureLabels[key], cap));
                }
                else
                {
                    _futureCapsPanel.Children.Add(CreatePlannedChip(futureLabels[key]));
                }
            }
        }

        private void AddSessionChip(string label, bool available, bool writable = false) { _sessionCapsPanel.Children.Add(CreateCapabilityChip(label, new FeatureCapability { Readable = available, Writable = writable, Reason = available ? null : "会话状态不可用" })); }

        private Border CreateCapabilityChip(string label, FeatureCapability cap)
        {
            Brush border = Theme.BorderSubtle;
            Brush dot = Theme.TextMuted;
            string detail = "待检测";
            if (cap != null)
            {
                if (cap.Writable)
                {
                    border = Theme.AccentBalanced;
                    dot = Theme.AccentSuccess;
                    detail = "可读/可写";
                }
                else if (cap.Readable)
                {
                    border = Theme.BorderStrong;
                    dot = Theme.AccentBalanced;
                    detail = "只读";
                }
                else
                {
                    border = Theme.AccentPerformance;
                    dot = Theme.AccentPerformance;
                    detail = "不可用";
                }
            }

            var row = new StackPanel { Orientation = Orientation.Horizontal };
            row.Children.Add(new Ellipse
            {
                Width = 6,
                Height = 6,
                Fill = dot,
                Margin = new Thickness(0, 0, 6, 0),
                VerticalAlignment = VerticalAlignment.Center
            });
            row.Children.Add(new TextBlock
            {
                Text = label + " · " + detail,
                FontSize = 11,
                Foreground = Theme.TextSecondary
            });

            var chip = new Border
            {
                Margin = new Thickness(0, 0, 6, 6),
                Padding = new Thickness(8, 4, 8, 4),
                CornerRadius = new CornerRadius(6),
                Background = Theme.ElevatedBg,
                BorderBrush = border,
                BorderThickness = new Thickness(1),
                Child = row,
                ToolTip = Formatting.FormatCapabilityReason(cap)
            };
            return chip;
        }

        private Border CreatePlannedChip(string label)
        {
            return new Border
            {
                Margin = new Thickness(0, 0, 6, 6),
                Padding = new Thickness(8, 4, 8, 4),
                CornerRadius = new CornerRadius(6),
                Background = Theme.CanvasBg,
                BorderBrush = Theme.BorderSubtle,
                BorderThickness = new Thickness(1),
                Child = new TextBlock
                {
                    Text = label + " · 待后端开放能力",
                    FontSize = 11,
                    Foreground = Theme.TextMuted
                }
            };
        }

        private double? GetCurrentBatteryPercent()
        {
            DeviceClientState s = _client.GetState();
            return s != null && s.Snapshot != null ? s.Snapshot.BatteryPercent : null;
        }

        private void UpdateBatteryBarWidth(double? percent)
        {
            double trackWidth = _batteryBarTrack.ActualWidth - 2;
            if (trackWidth < 0)
            {
                trackWidth = 0;
            }
            if (!percent.HasValue)
            {
                _batteryBarTrack.Visibility = Visibility.Collapsed;
                _batteryBarFill.Width = 0;
                return;
            }
            _batteryBarTrack.Visibility = Visibility.Visible;
            double clamped = Math.Max(0, Math.Min(100, percent.Value));
            _batteryBarFill.Width = trackWidth * (clamped / 100.0);
            _batteryBarFill.Background = clamped <= 15 ? Theme.AccentDanger : (clamped <= 30 ? Theme.AccentPerformance : Theme.AccentSuccess);
        }

        private void RedrawSparkline(Canvas canvas)
        {
            if (canvas == null || _powerHistory.Count == 0)
            {
                return;
            }
            double w = canvas.ActualWidth;
            double h = canvas.ActualHeight;
            if (w <= 4 || h <= 4)
            {
                return;
            }

            double[] samples = _powerHistory.ToArray();
            double min = double.MaxValue;
            double max = double.MinValue;
            for (int i = 0; i < samples.Length; i++)
            {
                if (samples[i] < min) min = samples[i];
                if (samples[i] > max) max = samples[i];
            }
            double axisMax = Math.Max(10.0, Math.Ceiling(max * 1.15));
            double axisMin = 0.0;
            double span = Math.Max(1.0, axisMax - axisMin);

            var linePoints = new PointCollection();
            var areaPoints = new PointCollection();
            int count = samples.Length;

            if (count == 1)
            {
                double y = h - 4 - ((samples[0] - axisMin) / span) * (h - 8);
                linePoints.Add(new Point(0, y));
                linePoints.Add(new Point(w, y));
                areaPoints.Add(new Point(0, h));
                areaPoints.Add(new Point(0, y));
                areaPoints.Add(new Point(w, y));
                areaPoints.Add(new Point(w, h));
            }
            else
            {
                areaPoints.Add(new Point(0, h));
                for (int i = 0; i < count; i++)
                {
                    double x = (w * i) / (count - 1);
                    double y = h - 4 - ((samples[i] - axisMin) / span) * (h - 8);
                    var pt = new Point(x, y);
                    linePoints.Add(pt);
                    areaPoints.Add(pt);
                }
                areaPoints.Add(new Point(w, h));
            }

            _sparkline.Points = linePoints;
            _sparklineArea.Points = areaPoints;
            _sparklineRangeText.Text = string.Format(CultureInfo.InvariantCulture,
                "最近 {0} 次采样 · 范围 {1:0.0}–{2:0.0} W",
                count,
                min,
                max);
        }

        private void OnOsdToggleInteraction(bool enabled)
        {
            if (_suppressToggleEvent)
            {
                return;
            }
            bool old = _prefs.OsdEnabled;
            _prefs.OsdEnabled = enabled;
            if (!SavePreferences(PreferenceField.OsdEnabled))
            {
                _prefs.OsdEnabled = old;
                SyncOsdToggle(old);
                return;
            }
            EventHandler<bool> handler = OsdEnabledChanged;
            if (handler != null)
            {
                handler(this, enabled);
            }
        }

        private void OnWindowClosing(object sender, CancelEventArgs e)
        {
            _isClosing = true;
            _hostWatch.Stop();
            _brightnessWrite.Timer.Stop();
            _volumeWrite.Timer.Stop();
            _sessionReads.Close();
            _windowLifetime.Close();
        }

        private Border CreateCard()
        {
            return new Border
            {
                Margin = new Thickness(0, 0, 0, 12),
                Padding = new Thickness(16, 14, 16, 14),
                CornerRadius = new CornerRadius(12),
                Background = Theme.CardBg,
                BorderBrush = Theme.BorderSubtle,
                BorderThickness = new Thickness(1)
            };
        }

        private Grid CreateStatRow(string label, out TextBlock valueText)
        {
            var g = new Grid { Margin = new Thickness(0, 0, 0, 7) };
            g.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            g.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

            var lbl = new TextBlock
            {
                Text = label,
                FontSize = 12.5,
                Foreground = Theme.TextMuted,
                VerticalAlignment = VerticalAlignment.Center
            };
            valueText = new TextBlock
            {
                Text = "未知",
                FontSize = 13,
                FontWeight = FontWeights.SemiBold,
                Foreground = Theme.TextPrimary,
                VerticalAlignment = VerticalAlignment.Center
            };

            Grid.SetColumn(lbl, 0);
            Grid.SetColumn(valueText, 1);
            g.Children.Add(lbl);
            g.Children.Add(valueText);
            return g;
        }

        private static void StyleSelectionButton(Button button, bool selected)
        {
            button.Background = selected ? Theme.AccentBalancedTint : Theme.ElevatedBg;
            button.BorderBrush = selected ? Theme.AccentBalanced : Theme.BorderStrong;
            button.FontWeight = selected ? FontWeights.Bold : FontWeights.Normal;
        }

        private Button CreateSecondaryButton(string text)
        {
            var btn = new Button
            {
                Content = text,
                Padding = new Thickness(12, 5, 12, 5),
                FontSize = 12,
                Foreground = Theme.TextPrimary,
                Background = Theme.ElevatedBg,
                BorderBrush = Theme.BorderStrong,
                BorderThickness = new Thickness(1),
                Cursor = Cursors.Hand
            };
            btn.Template = BuildRoundedButtonTemplate(new CornerRadius(8));
            return btn;
        }

        private Button CreateDemoButton(string text, Action onClick)
        {
            var btn = new Button
            {
                Content = text,
                Margin = new Thickness(0, 0, 6, 6),
                Padding = new Thickness(10, 5, 10, 5),
                FontSize = 11.5,
                Foreground = Theme.TextPrimary,
                Background = Theme.ElevatedBg,
                BorderBrush = Theme.BorderStrong,
                BorderThickness = new Thickness(1),
                Cursor = Cursors.Hand
            };
            btn.Template = BuildRoundedButtonTemplate(new CornerRadius(6));
            btn.Click += delegate { onClick(); };
            return btn;
        }

        private Button CreateModeButton(string title, string subtitle)
        {
            var stack = new StackPanel { HorizontalAlignment = HorizontalAlignment.Left };
            stack.Children.Add(new TextBlock
            {
                Text = title,
                FontSize = 15,
                FontWeight = FontWeights.Bold,
                Foreground = Theme.TextPrimary
            });
            stack.Children.Add(new TextBlock
            {
                Text = subtitle,
                FontSize = 11,
                Foreground = Theme.TextSecondary,
                Margin = new Thickness(0, 2, 0, 0)
            });

            var btn = new Button
            {
                Content = stack,
                Padding = new Thickness(14, 11, 14, 11),
                HorizontalContentAlignment = HorizontalAlignment.Left,
                Background = Theme.ElevatedBg,
                BorderBrush = Theme.BorderSubtle,
                BorderThickness = new Thickness(1.5),
                Cursor = Cursors.Hand
            };
            btn.Template = BuildRoundedButtonTemplate(new CornerRadius(10));
            return btn;
        }

        private void StyleModeButton(Button btn, bool active, Brush accent, Brush tint)
        {
            btn.Background = active ? tint : Theme.ElevatedBg;
            btn.BorderBrush = active ? accent : Theme.BorderSubtle;
            btn.Opacity = btn.IsEnabled ? 1.0 : 0.55;
        }

        private ToggleButton CreateSwitchButton(string label, bool initial)
        {
            var tb = new ToggleButton
            {
                Content = label,
                IsChecked = initial,
                Cursor = Cursors.Hand,
                VerticalAlignment = VerticalAlignment.Center
            };

            var template = new ControlTemplate(typeof(ToggleButton));
            var root = new FrameworkElementFactory(typeof(Border));
            root.Name = "Track";
            root.SetValue(Border.WidthProperty, 46.0);
            root.SetValue(Border.HeightProperty, 24.0);
            root.SetValue(Border.CornerRadiusProperty, new CornerRadius(12));
            root.SetValue(Border.BackgroundProperty, Theme.ElevatedBg);
            root.SetValue(Border.BorderBrushProperty, Theme.BorderStrong);
            root.SetValue(Border.BorderThicknessProperty, new Thickness(1));

            var thumb = new FrameworkElementFactory(typeof(Ellipse));
            thumb.Name = "Thumb";
            thumb.SetValue(Ellipse.WidthProperty, 16.0);
            thumb.SetValue(Ellipse.HeightProperty, 16.0);
            thumb.SetValue(Ellipse.FillProperty, Theme.TextSecondary);
            thumb.SetValue(Ellipse.HorizontalAlignmentProperty, HorizontalAlignment.Left);
            thumb.SetValue(Ellipse.VerticalAlignmentProperty, VerticalAlignment.Center);
            thumb.SetValue(Ellipse.MarginProperty, new Thickness(3, 0, 3, 0));

            root.AppendChild(thumb);
            template.VisualTree = root;

            var checkedTrigger = new Trigger { Property = ToggleButton.IsCheckedProperty, Value = true };
            checkedTrigger.Setters.Add(new Setter(Border.BackgroundProperty, Theme.AccentBalancedTint, "Track"));
            checkedTrigger.Setters.Add(new Setter(Border.BorderBrushProperty, Theme.AccentBalanced, "Track"));
            checkedTrigger.Setters.Add(new Setter(Ellipse.HorizontalAlignmentProperty, HorizontalAlignment.Right, "Thumb"));
            checkedTrigger.Setters.Add(new Setter(Ellipse.FillProperty, Theme.AccentBalanced, "Thumb"));
            template.Triggers.Add(checkedTrigger);

            tb.Template = template;
            return tb;
        }

        private ControlTemplate BuildRoundedButtonTemplate(CornerRadius radius)
        {
            var template = new ControlTemplate(typeof(Button));
            var border = new FrameworkElementFactory(typeof(Border));
            border.Name = "Bg";
            border.SetValue(Border.CornerRadiusProperty, radius);
            border.SetValue(Border.BackgroundProperty, new TemplateBindingExtension(Button.BackgroundProperty));
            border.SetValue(Border.BorderBrushProperty, new TemplateBindingExtension(Button.BorderBrushProperty));
            border.SetValue(Border.BorderThicknessProperty, new TemplateBindingExtension(Button.BorderThicknessProperty));
            border.SetValue(Border.PaddingProperty, new TemplateBindingExtension(Button.PaddingProperty));

            var presenter = new FrameworkElementFactory(typeof(ContentPresenter));
            presenter.SetValue(ContentPresenter.HorizontalAlignmentProperty, new TemplateBindingExtension(Button.HorizontalContentAlignmentProperty));
            presenter.SetValue(ContentPresenter.VerticalAlignmentProperty, VerticalAlignment.Center);

            border.AppendChild(presenter);
            template.VisualTree = border;

            var hover = new Trigger { Property = UIElement.IsMouseOverProperty, Value = true };
            hover.Setters.Add(new Setter(Border.BackgroundProperty, Theme.HoverBg, "Bg"));
            template.Triggers.Add(hover);

            return template;
        }
    }
}
