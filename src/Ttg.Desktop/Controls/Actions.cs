using System.Windows.Input;

namespace Ttg.Desktop.Controls;

/// <summary>页面模板通过路由命令交给窗口处理，模板本身不持有文件或采集进程。</summary>
public static class Actions
{
    public static RoutedUICommand Page { get; } = new();
    public static RoutedUICommand AppDetails { get; } = new();
    public static RoutedUICommand Network { get; } = new();
    public static RoutedUICommand Export { get; } = new();
    public static RoutedUICommand Backup { get; } = new();
    public static RoutedUICommand Clear { get; } = new();
    public static RoutedUICommand Save { get; } = new();
    public static RoutedUICommand HideApp { get; } = new();
    public static RoutedUICommand RevealApp { get; } = new();
}
