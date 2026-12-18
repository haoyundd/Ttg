using System.Globalization;
using System.Windows;
using System.Windows.Input;
using System.Windows.Media;
using Ttg.Core;
using Ttg.Desktop.Presentation;

namespace Ttg.Desktop.Controls;

/// <summary>按小时或日绘制堆叠柱状图。空档、实测零值和非零值使用不同图形，键盘也可逐项读取。</summary>
public sealed class TrendChart : FrameworkElement
{
    public static readonly DependencyProperty SeriesProperty = DependencyProperty.Register(
        nameof(Series), typeof(IReadOnlyList<PeriodTotals>), typeof(TrendChart),
        new FrameworkPropertyMetadata(null, FrameworkPropertyMetadataOptions.AffectsRender));

    public static readonly DependencyProperty NetworkProperty = DependencyProperty.Register(
        nameof(Network), typeof(bool), typeof(TrendChart),
        new FrameworkPropertyMetadata(false, FrameworkPropertyMetadataOptions.AffectsRender));

    private static readonly Typeface Typeface = new("Microsoft YaHei UI");
    private static readonly SolidColorBrush GridInk = ColorBrush(230, 234, 243);
    private static readonly SolidColorBrush Muted = ColorBrush(91, 105, 131);
    private static readonly SolidColorBrush Ink = ColorBrush(35, 46, 73);
    private static readonly SolidColorBrush Primary = ColorBrush(82, 86, 213);
    private static readonly SolidColorBrush Secondary = ColorBrush(177, 185, 253);
    private static readonly SolidColorBrush Download = ColorBrush(11, 155, 134);
    private static readonly SolidColorBrush Upload = ColorBrush(119, 221, 202);
    private int _index = -1;
    private const double Left = 78;
    private const double Right = 10;

    public TrendChart()
    {
        Focusable = true;
        SnapsToDevicePixels = true;
    }

    public IReadOnlyList<PeriodTotals>? Series
    {
        get => (IReadOnlyList<PeriodTotals>?)GetValue(SeriesProperty);
        set => SetValue(SeriesProperty, value);
    }

    public bool Network
    {
        get => (bool)GetValue(NetworkProperty);
        set => SetValue(NetworkProperty, value);
    }

    private static SolidColorBrush ColorBrush(byte r, byte g, byte b)
    {
        var brush = new SolidColorBrush(Color.FromRgb(r, g, b));
        brush.Freeze();
        return brush;
    }

    private FormattedText Text(string label, Brush ink, double size = 12) =>
        new(label, CultureInfo.CurrentUICulture, FlowDirection.LeftToRight, Typeface, size, ink,
            VisualTreeHelper.GetDpi(this).PixelsPerDip);

    private bool HasValue(Totals values) => Network ? values.Coverage.Device > 0 : values.Coverage.Observed > values.Uncertain;
    private long Total(Totals values) => Network ? values.Device.Total : values.Screen;

    protected override void OnRender(DrawingContext dc)
    {
        base.OnRender(dc);
        dc.DrawRectangle(Brushes.Transparent, null, new Rect(RenderSize));
        if (Series == null || Series.Count == 0 || ActualWidth < 180 || ActualHeight < 90)
        {
            return;
        }

        const double top = 13;
        var bottom = ActualHeight - 28;
        var chartHeight = bottom - top;
        var step = (ActualWidth - Left - Right) / Series.Count;
        var max = Series.Max(s => Total(s.Values));
        var hasData = Series.Any(s => HasValue(s.Values));
        var ceiling = Scale(max);
        var grid = new Pen(GridInk, 1);
        for (var i = 0; i <= 3; i++)
        {
            var y = bottom - i * chartHeight / 3;
            dc.DrawLine(grid, new(Left, y), new(ActualWidth - Right, y));
            if (hasData)
            {
                var label = Text(Axis(ceiling * i / 3), Muted);
                dc.DrawText(label, new(Left - label.Width - 12, y - label.Height / 2));
            }
        }

        var labelInterval = Math.Max(1, (int)Math.Ceiling(54 / step));
        for (var i = 0; i < Series.Count; i++)
        {
            var slot = Series[i];
            var center = Left + step * (i + 0.5);
            var width = Math.Min(36, step * 0.58);
            if (i % labelInterval == 0)
            {
                var label = Text(slot.Slot.Label, Muted);
                dc.DrawText(label, new(center - label.Width / 2, bottom + 9));
            }

            if (!HasValue(slot.Values))
            {
                continue;
            }

            var total = Total(slot.Values);
            if (total == 0)
            {
                dc.DrawEllipse(Muted, null, new(center, bottom - 2), 1.8, 1.8);
                continue;
            }

            var first = Network ? slot.Values.Device.Received : slot.Values.Active;
            var fullHeight = Math.Max(3, total * chartHeight / ceiling);
            var part = first == 0 ? 0 : Math.Min(fullHeight, Math.Max(2, first * chartHeight / ceiling));
            dc.DrawRoundedRectangle(Network ? Upload : Secondary, null,
                new(center - width / 2, bottom - fullHeight, width, fullHeight), 3, 3);
            if (part > 0)
            {
                dc.DrawRoundedRectangle(Network ? Download : Primary, null,
                    new(center - width / 2, bottom - part, width, part), 3, 3);
            }
        }

        if (!hasData)
        {
            var message = Text("这个时段还没有记录", Muted, 14);
            dc.DrawRoundedRectangle(Brushes.White, null,
                new((ActualWidth - message.Width) / 2 - 14, bottom / 2 - 15, message.Width + 28, 34), 6, 6);
            dc.DrawText(message, new((ActualWidth - message.Width) / 2, bottom / 2 - 8));
        }

        if (_index >= 0 && _index < Series.Count)
        {
            DrawDetail(dc, Series[_index], Left + step * (_index + 0.5), top, bottom);
        }
    }

    private void DrawDetail(DrawingContext dc, PeriodTotals slot, double x, double top, double bottom)
    {
        var values = slot.Values;
        var detail = !HasValue(values) ? "未记录" : Network
            ? $"下载 {Display.Bytes(values.Device.Received)}  ·  上传 {Display.Bytes(values.Device.Sent)}"
            : $"屏幕 {Display.Duration(values.Screen)}  ·  活跃 {Display.Duration(values.Active)}";
        var line = Text($"{slot.Slot.Label}    {detail}", Brushes.White);
        var width = line.Width + 22;
        var start = Math.Clamp(x - width / 2, 0, Math.Max(0, ActualWidth - width));
        dc.DrawLine(new Pen(Muted, 1) { DashStyle = DashStyles.Dot }, new(x, top), new(x, bottom));
        dc.DrawRoundedRectangle(Ink, null, new(start, top, width, 31), 6, 6);
        dc.DrawText(line, new(start + 11, top + 7));
        System.Windows.Automation.AutomationProperties.SetHelpText(this, line.Text);
    }

    private long Scale(long maximum)
    {
        if (Network)
        {
            return Math.Max(3, (maximum + 2) / 3 * 3);
        }

        var step = maximum switch { <= 120 => 30, <= 3600 => 300, <= 21600 => 1800, _ => 3600 };
        return Math.Max(step * 3, (maximum + step * 3 - 1) / (step * 3) * step * 3);
    }

    private string Axis(long value) => Network ? Display.Bytes(value) : value switch
    {
        >= 3600 => $"{value / 3600d:0.#} 小时",
        >= 60 => $"{value / 60d:0.#} 分",
        _ => $"{value} 秒"
    };

    protected override void OnMouseMove(MouseEventArgs e)
    {
        base.OnMouseMove(e);
        if (Series is { Count: > 0 } && ActualWidth > Left + Right)
        {
            var x = e.GetPosition(this).X - Left;
            Highlight(x < 0 ? -1 : (int)(x * Series.Count / (ActualWidth - Left - Right)));
        }
    }

    protected override void OnMouseLeave(MouseEventArgs e)
    {
        base.OnMouseLeave(e);
        if (!IsKeyboardFocused)
        { Highlight(-1); }
    }

    protected override void OnGotKeyboardFocus(KeyboardFocusChangedEventArgs e)
    {
        base.OnGotKeyboardFocus(e);
        Highlight(0);
    }

    protected override void OnLostKeyboardFocus(KeyboardFocusChangedEventArgs e)
    {
        base.OnLostKeyboardFocus(e);
        Highlight(-1);
    }

    protected override void OnKeyDown(KeyEventArgs e)
    {
        base.OnKeyDown(e);
        if (Series is { Count: > 0 } && e.Key is Key.Left or Key.Right)
        {
            Highlight(Math.Clamp(_index + (e.Key == Key.Left ? -1 : 1), 0, Series.Count - 1));
            e.Handled = true;
        }
    }

    private void Highlight(int index)
    {
        if (_index != index)
        {
            _index = index;
            InvalidateVisual();
        }
    }
}
