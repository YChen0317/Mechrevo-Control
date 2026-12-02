using System;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;
using Brush = System.Windows.Media.Brush;
using Color = System.Windows.Media.Color;

namespace MechrevoControl.Frontend
{
    public static class Theme
    {
        public static readonly Brush CanvasBg = FreezeBrush(Color.FromRgb(17, 21, 28));
        public static readonly Brush CardBg = FreezeBrush(Color.FromRgb(24, 30, 40));
        public static readonly Brush ElevatedBg = FreezeBrush(Color.FromRgb(32, 40, 54));
        public static readonly Brush HoverBg = FreezeBrush(Color.FromRgb(42, 52, 70));
        public static readonly Brush BorderSubtle = FreezeBrush(Color.FromRgb(43, 53, 71));
        public static readonly Brush BorderStrong = FreezeBrush(Color.FromRgb(64, 79, 104));

        public static readonly Brush TextPrimary = FreezeBrush(Color.FromRgb(241, 245, 249));
        public static readonly Brush TextSecondary = FreezeBrush(Color.FromRgb(148, 163, 184));
        public static readonly Brush TextMuted = FreezeBrush(Color.FromRgb(100, 116, 139));

        public static readonly Brush AccentBalanced = FreezeBrush(Color.FromRgb(56, 189, 248));
        public static readonly Brush AccentBalancedTint = FreezeBrush(Color.FromArgb(38, 56, 189, 248));
        public static readonly Brush AccentPerformance = FreezeBrush(Color.FromRgb(245, 158, 11));
        public static readonly Brush AccentPerformanceTint = FreezeBrush(Color.FromArgb(40, 245, 158, 11));
        public static readonly Brush AccentSuccess = FreezeBrush(Color.FromRgb(34, 197, 94));
        public static readonly Brush AccentSuccessTint = FreezeBrush(Color.FromArgb(36, 34, 197, 94));
        public static readonly Brush AccentDanger = FreezeBrush(Color.FromRgb(239, 68, 68));
        public static readonly Brush AccentDangerTint = FreezeBrush(Color.FromArgb(38, 239, 68, 68));
        public static readonly Brush AccentDemo = FreezeBrush(Color.FromRgb(168, 85, 247));
        public static readonly Brush AccentDemoTint = FreezeBrush(Color.FromArgb(42, 168, 85, 247));

        public static readonly System.Windows.Media.FontFamily UiFont =
            new System.Windows.Media.FontFamily("Microsoft YaHei UI, Segoe UI");

        private static Brush FreezeBrush(Color c)
        {
            var b = new SolidColorBrush(c);
            b.Freeze();
            return b;
        }

        public static Geometry GetIconGeometry(string kind)
        {
            string data;
            if (string.Equals(kind, "touchpad", StringComparison.Ordinal))
            {
                data = "M3,5 C3,3.9 3.9,3 5,3 L19,3 C20.1,3 21,3.9 21,5 L21,19 C21,20.1 20.1,21 19,21 L5,21 C3.9,21 3,20.1 3,19 Z M5,5 L5,14 L19,14 L19,5 Z M5,16 L5,19 L11.5,19 L11.5,16 Z M12.5,16 L12.5,19 L19,19 L19,16 Z";
            }
            else if (kind == "wifi")
            {
                data = "M1,8 Q12,-1 23,8 L21,10 Q12,3 3,10 Z M5,13 Q12,7 19,13 L17,15 Q12,11 7,15 Z M9,17 Q12,14 15,17 L12,21 Z";
            }
            else if (kind == "bluetooth")
            {
                data = "M11,1 L19,8 L14,12 L19,16 L11,23 L11,15 L6,19 L4.5,17.5 L10.5,12 L4.5,6.5 L6,5 L11,9 Z M13,5.5 L13,10 L16,8 Z M13,14 L13,18.5 L16,16 Z";
            }
            else if (string.Equals(kind, "keyboard", StringComparison.Ordinal))
            {
                data = "M4,7 C2.9,7 2,7.9 2,9 L2,17 C2,18.1 2.9,19 4,19 L20,19 C21.1,19 22,18.1 22,17 L22,9 C22,7.9 21.1,7 20,7 Z M5,10 L7,10 L7,12 L5,12 Z M8.5,10 L10.5,10 L10.5,12 L8.5,12 Z M12,10 L14,10 L14,12 L12,12 Z M15.5,10 L17.5,10 L17.5,12 L15.5,12 Z M7,14 L17,14 L17,16 L7,16 Z M12,2 L13.5,5 L10.5,5 Z";
            }
            else if (string.Equals(kind, "mode", StringComparison.Ordinal))
            {
                data = "M13,2 L4,14 L11,14 L10,22 L20,10 L13,10 Z";
            }
            else if (string.Equals(kind, "fnlock", StringComparison.Ordinal))
            {
                data = "M17,9 L16,9 L16,7 C16,4.8 14.2,3 12,3 C9.8,3 8,4.8 8,7 L8,9 L7,9 C5.9,9 5,9.9 5,11 L5,19 C5,20.1 5.9,21 7,21 L17,21 C18.1,21 19,20.1 19,19 L19,11 C19,9.9 18.1,9 17,9 Z M10,7 C10,5.9 10.9,5 12,5 C13.1,5 14,5.9 14,7 L14,9 L10,9 Z";
            }
            else if (string.Equals(kind, "mic", StringComparison.Ordinal))
            {
                data = "M12,14 C13.7,14 15,12.7 15,11 L15,5 C15,3.3 13.7,2 12,2 C10.3,2 9,3.3 9,5 L9,11 C9,12.7 10.3,14 12,14 Z M17,11 C17,13.8 14.8,16 12,16 C9.2,16 7,13.8 7,11 L5,11 C5,14.5 7.6,17.4 11,17.9 L11,21 L13,21 L13,17.9 C16.4,17.4 19,14.5 19,11 Z";
            }
            else if (string.Equals(kind, "refresh", StringComparison.Ordinal))
            {
                data = "M17.6,6.4 C16.2,4.9 14.2,4 12,4 C7.6,4 4,7.6 4,12 C4,16.4 7.6,20 12,20 C15.7,20 18.8,17.4 19.7,14 L17.6,14 C16.8,16.3 14.6,18 12,18 C8.7,18 6,15.3 6,12 C6,8.7 8.7,6 12,6 C13.7,6 15.1,6.7 16.2,7.8 L13,11 L20,11 L20,4 Z";
            }
            else if (string.Equals(kind, "warning", StringComparison.Ordinal))
            {
                data = "M12,3 L2,20 L22,20 Z M11,10 L13,10 L13,14.5 L11,14.5 Z M11,16 L13,16 L13,18 L11,18 Z";
            }
            else
            {
                data = "M12,2 C6.5,2 2,6.5 2,12 C2,17.5 6.5,22 12,22 C17.5,22 22,17.5 22,12 C22,6.5 17.5,2 12,2 Z M11,10 L13,10 L13,17 L11,17 Z M11,7 L13,7 L13,9 L11,9 Z";
            }
            Geometry g = Geometry.Parse(data);
            g.Freeze();
            return g;
        }

        public static void ApplyDarkWindowChrome(Window window)
        {
            if (window == null)
            {
                return;
            }
            var helper = new WindowInteropHelper(window);
            IntPtr hwnd = helper.Handle;
            if (hwnd == IntPtr.Zero)
            {
                return;
            }
            try
            {
                int dark = 1;
                DwmSetWindowAttribute(hwnd, 20, ref dark, sizeof(int));
                int corner = 2; // DWMWCP_ROUND
                DwmSetWindowAttribute(hwnd, 33, ref corner, sizeof(int));
            }
            catch
            {
            }
        }

        [DllImport("dwmapi.dll", PreserveSig = true)]
        private static extern int DwmSetWindowAttribute(IntPtr hwnd, int attr, ref int attrValue, int attrSize);

        [DllImport("user32.dll", CharSet = CharSet.Auto)]
        private static extern bool DestroyIcon(IntPtr handle);

        [DllImport("kernel32.dll", SetLastError = true)]
        private static extern bool SetProcessWorkingSetSize(IntPtr procHandle, IntPtr min, IntPtr max);

        public static void TrimWorkingSet()
        {
            try
            {
                GC.Collect();
                GC.WaitForPendingFinalizers();
                GC.Collect();
                SetProcessWorkingSetSize(System.Diagnostics.Process.GetCurrentProcess().Handle, (IntPtr)(-1), (IntPtr)(-1));
            }
            catch
            {
            }
        }

        public static Icon CreateStatusTrayIcon(string mode, bool connected, bool isDemo)
        {
            System.Drawing.Color bgColor;
            if (isDemo)
            {
                bgColor = System.Drawing.Color.FromArgb(147, 51, 234);
            }
            else if (!connected)
            {
                bgColor = System.Drawing.Color.FromArgb(100, 116, 139);
            }
            else if (string.Equals(mode, "performance", StringComparison.Ordinal))
            {
                bgColor = System.Drawing.Color.FromArgb(245, 158, 11);
            }
            else if (string.Equals(mode, "balanced", StringComparison.Ordinal))
            {
                bgColor = System.Drawing.Color.FromArgb(14, 165, 233);
            }
            else
            {
                bgColor = System.Drawing.Color.FromArgb(51, 65, 85);
            }

            using (var bmp = new Bitmap(32, 32))
            using (var g = Graphics.FromImage(bmp))
            {
                g.SmoothingMode = SmoothingMode.AntiAlias;
                g.Clear(System.Drawing.Color.Transparent);

                using (var bgBrush = new SolidBrush(bgColor))
                using (var borderPen = new System.Drawing.Pen(System.Drawing.Color.FromArgb(230, 241, 245, 249), 1.5f))
                {
                    g.FillEllipse(bgBrush, 2, 2, 28, 28);
                    g.DrawEllipse(borderPen, 2, 2, 28, 28);
                }

                // Stylized "M" / lightning emblem
                PointF[] glyph = new PointF[]
                {
                    new PointF(8.5f, 22f),
                    new PointF(10.5f, 10f),
                    new PointF(16f, 16.5f),
                    new PointF(21.5f, 10f),
                    new PointF(23.5f, 22f)
                };
                using (var glyphPen = new System.Drawing.Pen(System.Drawing.Color.White, 2.5f))
                {
                    glyphPen.StartCap = LineCap.Round;
                    glyphPen.EndCap = LineCap.Round;
                    glyphPen.LineJoin = LineJoin.Round;
                    g.DrawLines(glyphPen, glyph);
                }

                IntPtr hIcon = bmp.GetHicon();
                try
                {
                    using (Icon temp = Icon.FromHandle(hIcon))
                    {
                        return (Icon)temp.Clone();
                    }
                }
                finally
                {
                    DestroyIcon(hIcon);
                }
            }
        }
    }
}
