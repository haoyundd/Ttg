using System.Diagnostics;
using System.Runtime.ExceptionServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using Ttg.Desktop;
using Ttg.Desktop.Presentation;
using Ttg.Desktop.Views;
using Ttg.Windows;

namespace Ttg.Windows.Tests;

public sealed class WindowTests
{
    [Fact]
    public void RenderAllPagesAndCheckBindingsOnSta()
    {
        Exception? failure = null;
        var thread = new Thread(() =>
        {
            try
            {
                RenderWindows();
            }
            catch (Exception ex)
            {
                failure = ex;
            }
        });
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        Assert.True(thread.Join(TimeSpan.FromSeconds(45)), "界面测试线程超时。");
        if (failure != null)
        {
            ExceptionDispatchInfo.Capture(failure).Throw();
        }
    }

    private static void RenderWindows()
    {
        var app = new Application { ShutdownMode = ShutdownMode.OnExplicitShutdown };
        app.Resources = new ResourceDictionary { Source = new Uri("/Ttg;component/Views/Pages.xaml", UriKind.Relative) };
        using var output = new StringWriter();
        using var listener = new TextWriterTraceListener(output);
        var errors = PresentationTraceSources.DataBindingSource;
        errors.Listeners.Add(listener);
        errors.Switch.Level = SourceLevels.Error;
        try
        {
            var prefs = new Preferences();
            var data = Fixture.Create(prefs);
            var empty = new DashboardData(new(data.Period, Measurements.Empty, prefs), null, prefs);
            var model = new Dashboard(prefs, empty);
            var window = new MainWindow(model);
            Draw(window, "intro", 1120, 775, "开始记录");
            var skip = Descendants((FrameworkElement)window.Content).OfType<Button>()
                .Single(button => button.Content as string == "先看看");
            skip.RaiseEvent(new RoutedEventArgs(Button.ClickEvent));
            Assert.False(model.ShowIntro);
            Assert.False(model.Running);
            Draw(window, "empty", 1120, 775, "未采集分应用流量");
            model.Apply(data);
            model.Update(prefs with { HasStarted = true, Paused = false }, new(), CaptureStatus.Live);
            string[] titles = ["前台时间排行", "分类", "应用流量明细", "持续时间", "采集覆盖", "隐藏应用"];
            for (var index = 0; index < titles.Length; index++)
            {
                window.Navigate(index);
                Draw(window, "page-" + index, 1120, 775, titles[index]);
                Draw(window, "compact-" + index, 920, 550, titles[index]);
            }

            // 预览仅替换测试用的超长名称，不写用户数据，也不进入正式程序。
            var preview = prefs.WithRule("超长名称测试应用程序需要截断且不能挤压邻近指标", new("文献阅读器", "学习"));
            model.Apply(Fixture.Create(preview));
            window.Navigate(0);
            model.Notice = "界面预览    ·    下方为合成示例数据";
            Draw(window, "preview", 1120, 805, "文献阅读器");
            model.Notice = "";
            var proxySwitch = Descendants((FrameworkElement)window.Content).OfType<CheckBox>()
                .Single(box => box.Content as string == "本机代理");
            proxySwitch.SetCurrentValue(System.Windows.Controls.Primitives.ToggleButton.IsCheckedProperty, true);
            Draw(window, "proxy", 1120, 775, "79.15 MiB");
            Assert.True(model.ProxyRanking);

            var detail = new DetailsWindow(data.Apps[0], null);
            Draw(detail, "detail", 500, 614, "前台时间");
            detail.Close();
            window.Close();
            listener.Flush();
            Assert.True(output.ToString().Length == 0, output.ToString());
        }
        finally
        {
            errors.Listeners.Remove(listener);
            app.Shutdown();
        }
    }

    private static void Draw(Window window, string name, int width, int height, string expected)
    {
        var root = (FrameworkElement)window.Content;
        root.Width = width;
        root.Height = height;
        root.Measure(new Size(width, height));
        root.Arrange(new Rect(0, 0, width, height));
        root.UpdateLayout();
        root.Dispatcher.Invoke(() => { }, DispatcherPriority.ApplicationIdle);
        root.UpdateLayout();
        var labels = Descendants(root).OfType<TextBlock>().Where(t => t.ActualWidth > 0)
            .Select(t => t.Text).ToList();
        if (window is MainWindow shell && name == "page-0")
        {
            Assert.Equal(0, shell.Scroller.ScrollableHeight);
        }

        if (window is MainWindow grid && name is "compact-1" or "compact-3")
        {
            Assert.Equal(0, grid.Scroller.ScrollableHeight);
            var table = Descendants(grid.PageContent).OfType<ListBox>().Single(list => list.Name is "TimelineTable" or "AppTable");
            Assert.True(table.ActualHeight > 120 && table.ActualHeight < height);
        }
        Assert.True(labels.Any(t => t.Contains(expected, StringComparison.Ordinal)),
            $"{name} 没有找到 {expected}，实际 {string.Join("|", labels.Take(40))}");

        var image = new RenderTargetBitmap(width, height, 96, 96, PixelFormats.Pbgra32);
        var surface = new DrawingVisual();
        using (var drawing = surface.RenderOpen())
        {
            drawing.DrawRectangle(window.Background, null, new Rect(0, 0, width, height));
            var brush = new VisualBrush(root)
            {
                AutoLayoutContent = false,
                ViewboxUnits = BrushMappingMode.Absolute,
                Viewbox = new Rect(0, 0, width, height),
                Stretch = Stretch.None
            };
            drawing.DrawRectangle(brush, null, new Rect(0, 0, width, height));
        }

        image.Render(surface);
        var path = Environment.GetEnvironmentVariable("TTG_TEST_SCREENSHOTS");
        if (!string.IsNullOrWhiteSpace(path))
        {
            Directory.CreateDirectory(path);
            var encoder = new PngBitmapEncoder();
            encoder.Frames.Add(BitmapFrame.Create(image));
            using var file = File.Create(Path.Combine(path, name + ".png"));
            encoder.Save(file);
        }
    }

    private static IEnumerable<DependencyObject> Descendants(DependencyObject parent)
    {
        for (var index = 0; index < VisualTreeHelper.GetChildrenCount(parent); index++)
        {
            var child = VisualTreeHelper.GetChild(parent, index);
            yield return child;
            foreach (var item in Descendants(child))
            {
                yield return item;
            }
        }
    }
}
