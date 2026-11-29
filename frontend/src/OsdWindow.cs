using System;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Animation;
using System.Windows.Shapes;
using System.Windows.Threading;

namespace MechrevoControl.Frontend
{
    public sealed class OsdWindow : Window
    {
        private const int GwlExStyle = -20;
        private const int WsExTransparent = 0x00000020;
        private const int WsExToolWindow = 0x00000080;
        private const int WsExNoActivate = 0x08000000;

        private readonly DispatcherTimer _hideTimer;
        private readonly Border _card;
        private readonly Path _iconPath;
        private readonly Border _iconCircle;
        private readonly TextBlock _titleText;
        private readonly TextBlock _statusText;
        private readonly Border _unknownBadge;
        private readonly Border _demoBadge;
        private readonly StackPanel _levelBar;
        private readonly Border[] _levelSteps = new Border[3];

        public OsdWindow()
        {
            WindowStyle = WindowStyle.None;
            AllowsTransparency = true;
            Background = Brushes.Transparent;
            Topmost = true;
            ShowInTaskbar = false;
            ShowActivated = false;
            Focusable = false;
            IsHitTestVisible = false;
            SizeToContent = SizeToContent.WidthAndHeight;
            ResizeMode = ResizeMode.NoResize;
            FontFamily = Theme.UiFont;
            Opacity = 0;

            _iconPath = new Path
            {
                Width = 22,
                Height = 22,
                Stretch = Stretch.Uniform,
                Fill = Theme.TextPrimary
            };

            _iconCircle = new Border
            {
                Width = 44,
                Height = 44,
                CornerRadius = new CornerRadius(12),
                Background = Theme.ElevatedBg,
                BorderBrush = Theme.BorderStrong,
                BorderThickness = new Thickness(1),
                Child = _iconPath,
                VerticalAlignment = VerticalAlignment.Center
            };

            _titleText = new TextBlock
            {
                FontSize = 14,
                FontWeight = FontWeights.SemiBold,
                Foreground = Theme.TextPrimary
            };

            _demoBadge = new Border
            {
                Margin = new Thickness(8, 0, 0, 0),
                Padding = new Thickness(6, 1, 6, 1),
                CornerRadius = new CornerRadius(4),
                Background = Theme.AccentDemoTint,
                BorderBrush = Theme.AccentDemo,
                BorderThickness = new Thickness(1),
                Visibility = Visibility.Collapsed,
                VerticalAlignment = VerticalAlignment.Center,
                Child = new TextBlock
                {
                    Text = "演示",
                    FontSize = 10,
                    FontWeight = FontWeights.SemiBold,
                    Foreground = Theme.AccentDemo
                }
            };

            _unknownBadge = new Border
            {
                Margin = new Thickness(8, 0, 0, 0),
                Padding = new Thickness(6, 1, 6, 1),
                CornerRadius = new CornerRadius(4),
                Background = Theme.AccentPerformanceTint,
                BorderBrush = Theme.AccentPerformance,
                BorderThickness = new Thickness(1),
                Visibility = Visibility.Collapsed,
                VerticalAlignment = VerticalAlignment.Center,
                Child = new TextBlock
                {
                    Text = "状态未知",
                    FontSize = 10,
                    FontWeight = FontWeights.SemiBold,
                    Foreground = Theme.AccentPerformance
                }
            };

            var titleRow = new StackPanel
            {
                Orientation = Orientation.Horizontal,
                VerticalAlignment = VerticalAlignment.Center
            };
            titleRow.Children.Add(_titleText);
            titleRow.Children.Add(_unknownBadge);
            titleRow.Children.Add(_demoBadge);

            _statusText = new TextBlock
            {
                Margin = new Thickness(0, 3, 0, 0),
                FontSize = 13,
                Foreground = Theme.TextSecondary
            };

            _levelBar = new StackPanel
            {
                Orientation = Orientation.Horizontal,
                Margin = new Thickness(0, 8, 0, 0),
                Visibility = Visibility.Collapsed
            };
            for (int i = 0; i < 3; i++)
            {
                var seg = new Border
                {
                    Width = 42,
                    Height = 5,
                    CornerRadius = new CornerRadius(2.5),
                    Margin = new Thickness(0, 0, i < 2 ? 6 : 0, 0),
                    Background = Theme.BorderSubtle
                };
                _levelSteps[i] = seg;
                _levelBar.Children.Add(seg);
            }

            var textCol = new StackPanel
            {
                Margin = new Thickness(14, 0, 4, 0),
                VerticalAlignment = VerticalAlignment.Center
            };
            textCol.Children.Add(titleRow);
            textCol.Children.Add(_statusText);
            textCol.Children.Add(_levelBar);

            var row = new StackPanel
            {
                Orientation = Orientation.Horizontal,
                VerticalAlignment = VerticalAlignment.Center
            };
            row.Children.Add(_iconCircle);
            row.Children.Add(textCol);

            _card = new Border
            {
                MinWidth = 260,
                MaxWidth = 380,
                Padding = new Thickness(16, 12, 18, 12),
                CornerRadius = new CornerRadius(14),
                Background = new SolidColorBrush(Color.FromArgb(242, 20, 26, 36)),
                BorderBrush = Theme.BorderStrong,
                BorderThickness = new Thickness(1),
                Child = row
            };

            Content = _card;

            _hideTimer = new DispatcherTimer(DispatcherPriority.Normal, Dispatcher);
            _hideTimer.Tick += OnHideTimerTick;
        }

        protected override void OnSourceInitialized(EventArgs e)
        {
            base.OnSourceInitialized(e);
            var helper = new WindowInteropHelper(this);
            IntPtr hwnd = helper.Handle;
            if (hwnd != IntPtr.Zero)
            {
                int style = GetWindowLong(hwnd, GwlExStyle);
                SetWindowLong(hwnd, GwlExStyle, style | WsExTransparent | WsExToolWindow | WsExNoActivate);
            }
        }

        public void ShowHotkey(HotkeyEventData evt, bool isDemo, int durationMs)
        {
            OsdPayload payload = Formatting.FormatHotkeyOsd(evt);
            _titleText.Text = payload.Title;
            _statusText.Text = payload.StatusText;
            _iconPath.Data = Theme.GetIconGeometry(payload.IconKind);
            _unknownBadge.Visibility = payload.IsStateUnknown ? Visibility.Visible : Visibility.Collapsed;
            _demoBadge.Visibility = isDemo ? Visibility.Visible : Visibility.Collapsed;

            Brush accent;
            Brush tint;
            switch (payload.Tone)
            {
                case OsdTone.Positive:
                    accent = Theme.AccentSuccess;
                    tint = Theme.AccentSuccessTint;
                    break;
                case OsdTone.Warning:
                    accent = Theme.AccentPerformance;
                    tint = Theme.AccentPerformanceTint;
                    break;
                case OsdTone.Info:
                    accent = Theme.AccentBalanced;
                    tint = Theme.AccentBalancedTint;
                    break;
                default:
                    accent = Theme.TextSecondary;
                    tint = Theme.ElevatedBg;
                    break;
            }
            _iconPath.Fill = accent;
            _iconCircle.Background = tint;
            _iconCircle.BorderBrush = accent;
            _card.BorderBrush = payload.IsStateUnknown ? Theme.AccentPerformance : Theme.BorderStrong;

            if (payload.LevelCount > 0)
            {
                _levelBar.Visibility = Visibility.Visible;
                for (int i = 0; i < 3; i++)
                {
                    _levelSteps[i].Background = (i < payload.LevelIndex) ? Theme.AccentBalanced : Theme.BorderSubtle;
                }
            }
            else
            {
                _levelBar.Visibility = Visibility.Collapsed;
            }

            _hideTimer.Stop();
            BeginAnimation(OpacityProperty, null);

            if (!IsVisible)
            {
                Opacity = 0;
                Show();
            }

            UpdateLayout();
            PositionNearBottomCenter();

            var fadeIn = new DoubleAnimation(Opacity, 1.0, TimeSpan.FromMilliseconds(130));
            BeginAnimation(OpacityProperty, fadeIn);

            _hideTimer.Interval = TimeSpan.FromMilliseconds(Math.Max(600, durationMs));
            _hideTimer.Start();
        }

        public void HideImmediately()
        {
            _hideTimer.Stop();
            BeginAnimation(OpacityProperty, null);
            Opacity = 0;
            if (IsVisible)
            {
                Hide();
            }
        }

        private void PositionNearBottomCenter()
        {
            Rect area = SystemParameters.WorkArea;
            double width = ActualWidth > 0 ? ActualWidth : 280;
            double height = ActualHeight > 0 ? ActualHeight : 72;
            Left = area.Left + (area.Width - width) / 2.0;
            Top = area.Bottom - height - 72.0;
        }

        private void OnHideTimerTick(object sender, EventArgs e)
        {
            _hideTimer.Stop();
            var fadeOut = new DoubleAnimation(Opacity, 0.0, TimeSpan.FromMilliseconds(220));
            fadeOut.Completed += delegate
            {
                if (!_hideTimer.IsEnabled)
                {
                    Hide();
                }
            };
            BeginAnimation(OpacityProperty, fadeOut);
        }

        [DllImport("user32.dll")]
        private static extern int GetWindowLong(IntPtr hwnd, int index);

        [DllImport("user32.dll")]
        private static extern int SetWindowLong(IntPtr hwnd, int index, int newStyle);
    }
}
