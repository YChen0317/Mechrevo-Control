using System;
using System.Drawing;
using System.Windows.Forms;

namespace MechrevoControl.Frontend
{
    public sealed class TrayManager : IDisposable
    {
        private readonly NotifyIcon _notifyIcon;
        private readonly ContextMenuStrip _menu;
        private readonly ToolStripMenuItem _openItem;
        private readonly ToolStripMenuItem _statusItem;
        private readonly ToolStripMenuItem _balancedItem;
        private readonly ToolStripMenuItem _performanceItem;
        private readonly ToolStripMenuItem _osdItem;
        private readonly ToolStripMenuItem _exitItem;
        private readonly ToolStripMenuItem _winKeyItem;

        private readonly ToolStripMenuItem _smartItem, _dailyItem, _refreshItem, _micItem;
        private readonly Font _openFont;
        private readonly bool _isDemo;
        private bool _hasRates;
        private bool? _displayedMic;
        private readonly MenuOpeningSequence _opening = new MenuOpeningSequence();

        public event EventHandler<bool> SmartRequested;
        public event EventHandler<bool> DailyRequested;
        public event EventHandler<int> RefreshRateRequested;
        public event EventHandler<bool> MicToggleRequested;
        public event EventHandler MenuOpening;

        private Icon _currentIcon;
        private string _lastIconKey;
        private bool _disposed;

        public event EventHandler OpenRequested;
        public event EventHandler<string> SwitchModeRequested;
        public event EventHandler<bool> OsdToggleRequested;
        public event EventHandler ExitRequested;
        public event EventHandler WinKeyToggleRequested;
        public void SetWinKeyLocked(bool active) { _winKeyItem.Checked = active; }

        public TrayManager(bool isDemo, bool osdEnabled)
        {
            _isDemo = isDemo;
            _menu = new ContextMenuStrip();
            _openItem = new ToolStripMenuItem("打开主窗口");
            _openFont = new Font(_menu.Font, FontStyle.Bold);
            _openItem.Font = _openFont;
            _openItem.Click += delegate { Raise(OpenRequested); };

            _statusItem = new ToolStripMenuItem("当前档位：连接中...");
            _statusItem.Enabled = false;

            _balancedItem = new ToolStripMenuItem("平衡模式");
            _balancedItem.Click += delegate { RaiseSwitch("balanced"); };

            _performanceItem = new ToolStripMenuItem("性能模式");
            _performanceItem.Click += delegate { RaiseSwitch("performance"); };

            _smartItem = new ToolStripMenuItem("智能选档（Smart）");
            _smartItem.Click += delegate { if (SmartRequested != null) SmartRequested(this, !_smartItem.Checked); };
            _dailyItem = new ToolStripMenuItem("日用流畅（Daily Smooth）");
            _dailyItem.Click += delegate { if (DailyRequested != null) DailyRequested(this, !_dailyItem.Checked); };
            _refreshItem = new ToolStripMenuItem("屏幕刷新率");
            _micItem = new ToolStripMenuItem("麦克风静音");
            _micItem.Click += delegate
            {
                if (_displayedMic.HasValue && MicToggleRequested != null)
                    MicToggleRequested(this, !_displayedMic.Value);
            };
            _menu.Opening += delegate
            {
                _opening.Open();
                _displayedMic = null;
                _hasRates = false;
                _micItem.CheckState = CheckState.Indeterminate;
                ClearRates();
                UpdateSessionItems();
                Raise(MenuOpening);
            };
            _menu.Opened += async delegate
            {
                if (!_isDemo) await _opening.ReadAsync(
                    () => new { Display = SessionHardware.ReadDisplayRefreshInfo(), Mic = SessionHardware.ReadMicMuted() },
                    reading => ApplyMenuHardware(reading.Display, reading.Mic));
            };
            _menu.Closed += delegate { _opening.Close(); };

            _osdItem = new ToolStripMenuItem("启用本应用 OSD 提示");
            _osdItem.CheckOnClick = false;
            _osdItem.Checked = osdEnabled;
            _osdItem.Click += delegate
            {
                EventHandler<bool> handler = OsdToggleRequested;
                if (handler != null)
                {
                    handler(this, !_osdItem.Checked);
                }
            };

            _winKeyItem = new ToolStripMenuItem("Win 键锁");
            _winKeyItem.Click += delegate { Raise(WinKeyToggleRequested); };
            _exitItem = new ToolStripMenuItem("退出");
            _exitItem.Click += delegate { Raise(ExitRequested); };

            _menu.Items.Add(_openItem);
            _menu.Items.Add(_statusItem);
            _menu.Items.Add(new ToolStripSeparator());
            _menu.Items.Add(_balancedItem);
            _menu.Items.Add(_performanceItem);
            _menu.Items.Add(new ToolStripSeparator());
            _menu.Items.Add(_smartItem);
            _menu.Items.Add(_dailyItem);
            _menu.Items.Add(new ToolStripSeparator());
            _menu.Items.Add(_refreshItem);
            _menu.Items.Add(_micItem);
            _menu.Items.Add(_winKeyItem);
            _menu.Items.Add(new ToolStripSeparator());
            _menu.Items.Add(_osdItem);
            _menu.Items.Add(new ToolStripSeparator());
            _menu.Items.Add(_exitItem);

            _currentIcon = Theme.CreateStatusTrayIcon(null, false, isDemo);
            _lastIconKey = "init:" + isDemo;

            _notifyIcon = new NotifyIcon();
            _notifyIcon.Icon = _currentIcon;
            _notifyIcon.ContextMenuStrip = _menu;
            _notifyIcon.Text = isDemo ? "机械革命控制台 (演示数据)" : "机械革命控制台";
            _notifyIcon.Visible = true;
            _notifyIcon.DoubleClick += delegate { Raise(OpenRequested); };
            _notifyIcon.MouseUp += delegate(object s, MouseEventArgs args)
            {
                if (args.Button == MouseButtons.Left)
                {
                    Raise(OpenRequested);
                }
            };
        }

        private void ClearRates()
        {
            while (_refreshItem.DropDownItems.Count > 0)
            {
                ToolStripItem item = _refreshItem.DropDownItems[0];
                _refreshItem.DropDownItems.RemoveAt(0);
                item.Dispose();
            }
        }

        internal void ApplyMenuHardware(DisplayRefreshInfo display, bool? muted)
        {
            foreach (int hz in display.SupportedHz)
            {
                var item = new ToolStripMenuItem(hz + " Hz") { Checked = hz == display.CurrentHz, Enabled = hz != display.CurrentHz };
                int target = hz;
                item.Click += delegate { if (RefreshRateRequested != null) RefreshRateRequested(this, target); };
                _refreshItem.DropDownItems.Add(item);
            }
            _hasRates = display.SupportedHz.Length > 0;
            _displayedMic = muted;
            _micItem.CheckState = !muted.HasValue ? CheckState.Indeterminate : muted.Value ? CheckState.Checked : CheckState.Unchecked;
            UpdateSessionItems();
        }

        private void UpdateSessionItems()
        {
            _refreshItem.Enabled = !_isDemo && _hasRates;
            _micItem.Enabled = !_isDemo && _displayedMic.HasValue;
            _winKeyItem.Enabled = !_isDemo;
        }

        public void UpdateState(DeviceClientState state, bool osdEnabled, bool modeSwitchBusy)
        {
            if (_disposed || state == null)
            {
                return;
            }

            _osdItem.Checked = osdEnabled;
            UpdateSessionItems();

            DeviceSnapshot snap = state.Snapshot;
            string mode = snap != null ? snap.Mode : null;
            string modeText = Formatting.FormatMode(mode);
            bool connected = state.Phase == ConnectionPhase.Connected;
            FeatureCapability modeCap = state.Capabilities != null ? state.Capabilities.Mode : null;
            bool canWrite = connected && !state.IsSnapshotStale && !modeSwitchBusy;
            bool canWriteMode = canWrite && modeCap != null && modeCap.Writable;

            string statusSuffix = state.WriteConfirmedSnapshotPending ? "（写入已确认，快照待核对）" : state.IsSnapshotStale ? " (旧快照)" : (!connected ? " (" + Formatting.FormatConnectionPhase(state.Phase, state.IsDemo) + ")" : "");
            string policyText = snap != null && snap.Policy == "smart" ? "智能" : snap != null && snap.Policy == "manual" ? "手动" : null;
            _statusItem.Text = "当前档位：" + modeText + (policyText != null ? " · " + policyText : "") + statusSuffix;

            _smartItem.CheckState = snap == null || (snap.Policy != "smart" && snap.Policy != "manual")
                ? CheckState.Indeterminate : snap.Policy == "smart" ? CheckState.Checked : CheckState.Unchecked;
            _dailyItem.CheckState = snap == null || !snap.DailySmooth.HasValue
                ? CheckState.Indeterminate : snap.DailySmooth.Value ? CheckState.Checked : CheckState.Unchecked;
            _smartItem.Enabled = canWrite && snap != null && (snap.Policy == "manual" || snap.Policy == "smart") &&
                state.Capabilities != null && state.Capabilities.Policy != null && state.Capabilities.Policy.Writable;
            _dailyItem.Enabled = canWrite && snap != null && snap.DailySmooth.HasValue && state.Capabilities != null &&
                state.Capabilities.DailySmooth != null && state.Capabilities.DailySmooth.Writable;
            _balancedItem.Enabled = canWriteMode;
            _performanceItem.Enabled = canWriteMode;
            _balancedItem.Checked = string.Equals(mode, "balanced", StringComparison.Ordinal);
            _performanceItem.Checked = string.Equals(mode, "performance", StringComparison.Ordinal);

            string wattsText = snap != null ? Formatting.FormatPackageW(snap.PackageW) : "不可用";
            string tip = string.Format("机械革命控制台{0}\n档位：{1}{2}\n封装功耗：{3}",
                state.IsDemo ? " [演示]" : "",
                modeText + (policyText != null ? " · " + policyText : ""),
                state.IsSnapshotStale ? " [旧]" : "",
                wattsText);
            if (tip.Length > 63)
            {
                tip = tip.Substring(0, 63);
            }
            _notifyIcon.Text = tip;

            string iconKey = (mode ?? "null") + ":" + connected + ":" + state.IsDemo;
            if (!string.Equals(iconKey, _lastIconKey, StringComparison.Ordinal))
            {
                Icon nextIcon = Theme.CreateStatusTrayIcon(mode, connected, state.IsDemo);
                Icon prev = _currentIcon;
                _currentIcon = nextIcon;
                _notifyIcon.Icon = nextIcon;
                _lastIconKey = iconKey;
                if (prev != null)
                {
                    prev.Dispose();
                }
            }
        }

        public void ShowTrayBalloon(string title, string message)
        {
            if (_disposed)
            {
                return;
            }
            try
            {
                _notifyIcon.ShowBalloonTip(2500, title, message, ToolTipIcon.Info);
            }
            catch
            {
            }
        }

        public Icon GetCurrentIcon()
        {
            return _currentIcon;
        }

        private void Raise(EventHandler handler)
        {
            if (handler != null)
            {
                handler(this, EventArgs.Empty);
            }
        }

        private void RaiseSwitch(string mode)
        {
            EventHandler<string> handler = SwitchModeRequested;
            if (handler != null)
            {
                handler(this, mode);
            }
        }

        public void Dispose()
        {
            if (_disposed)
            {
                return;
            }
            _disposed = true;
            _opening.Close();
            _notifyIcon.Visible = false;
            _notifyIcon.Dispose();
            ClearRates();
            _menu.Dispose();
            _openFont.Dispose();
            if (_currentIcon != null)
            {
                _currentIcon.Dispose();
                _currentIcon = null;
            }
        }
    }
}
