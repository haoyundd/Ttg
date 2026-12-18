using System.Globalization;
using System.Security.Principal;
using System.Windows;
using Ttg.Core;
using Ttg.Data;
using Ttg.Desktop.Presentation;
using Ttg.Windows;

namespace Ttg.Desktop;

public partial class App : Application
{
    private Mutex? _instance;
    private EventWaitHandle? _activate;
    private RegisteredWaitHandle? _listener;
    private UsageStore? _store;

    protected override void OnStartup(StartupEventArgs e)
    {
        base.OnStartup(e);
        if (e.Args.Length > 0 && e.Args[0] == CaptureWorker.Argument)
        {
            // 采集子进程必须在单实例锁、数据库和任何主窗口初始化之前分流。
            Shutdown(CaptureWorker.Run(e.Args));
            return;
        }

        CultureInfo.CurrentCulture = CultureInfo.GetCultureInfo("zh-CN");
        CultureInfo.CurrentUICulture = CultureInfo.CurrentCulture;
        try
        {
            if (!OwnsInstance())
            {
                Shutdown();
                return;
            }

            var folder = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "Ttg");
            Directory.CreateDirectory(folder);
            _store = new UsageStore(Path.Combine(folder, "usage.db"));
            var preferences = _store.LoadPreferences();
            var today = ReportPeriod.Today(DateTimeOffset.Now, preferences.DayStart, TimeZoneInfo.Local);
            var period = new ReportPeriod(today, 1, preferences.DayStart, TimeZoneInfo.Local);
            var data = new DashboardData(new(period, Measurements.Empty, preferences), null, preferences);
            var window = new MainWindow(new Dashboard(preferences, data), _store);
            MainWindow = window;
            SessionEnding += (_, _) => window.AllowExit();
            _listener = ThreadPool.RegisterWaitForSingleObject(_activate!, (_, _) =>
                Dispatcher.InvokeAsync(window.BringBack), null, Timeout.Infinite, false);
            window.Show();
        }
        catch (Exception ex)
        {
            MessageBox.Show($"Ttg 启动失败，未重置已有数据。\n{ex.GetBaseException().Message}", "Ttg",
                MessageBoxButton.OK, MessageBoxImage.Error);
            Shutdown(1);
        }
    }

    /// <summary>同一用户重复启动只唤回窗口。不同用户的数据目录和通知句柄分别隔离。</summary>
    private bool OwnsInstance()
    {
        using var identity = WindowsIdentity.GetCurrent();
        var key = @"Local\Ttg." + identity.User?.Value;
        _instance = new Mutex(false, key, out var created);
        _activate = new EventWaitHandle(false, EventResetMode.AutoReset, key + ".Show");
        if (!created)
        {
            _activate.Set();
        }

        return created;
    }

    protected override void OnExit(ExitEventArgs e)
    {
        _listener?.Unregister(null);
        _activate?.Dispose();
        _instance?.Dispose();
        _store?.Dispose();
        base.OnExit(e);
    }
}
