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
            _menu = new ContextMenuStrip();
            _openItem = new ToolStripMenuItem("打开主窗口");
            _openItem.Font = new Font(_menu.Font, FontStyle.Bold);
            _openItem.Click += delegate { Raise(OpenRequested); };

            _statusItem = new ToolStripMenuItem("当前档位：连接中...");
            _statusItem.Enabled = false;

            _balancedItem = new ToolStripMenuItem("切换到平衡档");
            _balancedItem.Click += delegate { RaiseSwitch("balanced"); };

            _performanceItem = new ToolStripMenuItem("切换到性能档");
            _performanceItem.Click += delegate { RaiseSwitch("performance"); };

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
            _menu.Items.Add(_osdItem);
            _menu.Items.Add(_winKeyItem);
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

        public void UpdateState(DeviceClientState state, bool osdEnabled, bool modeSwitchBusy)
        {
            if (_disposed || state == null)
            {
                return;
            }

            _osdItem.Checked = osdEnabled;

            DeviceSnapshot snap = state.Snapshot;
            string mode = snap != null ? snap.Mode : null;
            string modeText = Formatting.FormatMode(mode);
            bool connected = state.Phase == ConnectionPhase.Connected;
            FeatureCapability modeCap = state.Capabilities != null ? state.Capabilities.Mode : null;
            bool canWriteMode = connected && !modeSwitchBusy && modeCap != null && modeCap.Writable;

            string statusSuffix = state.IsSnapshotStale ? " (旧快照)" : (!connected ? " (" + Formatting.FormatConnectionPhase(state.Phase, state.IsDemo) + ")" : "");
            string policyText = snap != null && snap.Policy == "smart" ? "智能" : snap != null && snap.Policy == "manual" ? "手动" : null;
            _statusItem.Text = "当前档位：" + modeText + (policyText != null ? " · " + policyText : "") + statusSuffix;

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
            _notifyIcon.Visible = false;
            _notifyIcon.Dispose();
            _menu.Dispose();
            if (_currentIcon != null)
            {
                _currentIcon.Dispose();
                _currentIcon = null;
            }
        }
    }
}
