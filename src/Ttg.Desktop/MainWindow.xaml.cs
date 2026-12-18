using System.ComponentModel;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Threading;
using Ttg.Core;
using Ttg.Data;
using Ttg.Desktop.Controls;
using Ttg.Desktop.Presentation;
using Ttg.Desktop.Services;
using Ttg.Windows;

namespace Ttg.Desktop;

public partial class MainWindow : Window
{
    private static readonly string[] Pages =
        ["OverviewPage", "AppsPage", "NetworkPage", "TimelinePage", "ReportPage", "SettingsPage"];
    private readonly Dashboard _model;
    private readonly UsageStore? _store;
    private readonly TrafficClient _network = new();
    private readonly DispatcherTimer _clock = new() { Interval = TimeSpan.FromSeconds(1) };
    private readonly DispatcherTimer _toast = new() { Interval = TimeSpan.FromSeconds(5) };
    private ScreenReader? _screen;
    private RecordingService? _service;
    private HwndSource? _source;
    private Tray? _tray;
    private long _generation;
    private long _seenRevision = -1;
    private DateOnly _lastDay;
    private DateOnly _today;
    private int _days = 1;
    private bool _ready;
    private bool _allowExit;
    private bool _trayHint;
    private bool _closing;
    private bool _calendarSync;
    private int _alertCountdown;
    private bool _checkingAlerts;

    /// <summary>测试只注入只读的报表模型，不启动托盘、采样或权限请求。</summary>
    internal MainWindow(Dashboard model, UsageStore? store = null)
    {
        _model = model;
        _store = store;
        _today = Today();
        _lastDay = model.Data.Period.LastDay;
        _days = model.Data.Period.Days;
        InitializeComponent();
        DataContext = model;
        RegisterCommands();
        _ready = true;
        Navigation.SelectedIndex = model.Page;
        UpdateCalendar();
        _clock.Tick += OnTick;
        _toast.Tick += (_, _) =>
        {
            _toast.Stop();
            _model.Notice = "";
        };
    }

    protected override void OnSourceInitialized(EventArgs e)
    {
        base.OnSourceInitialized(e);
        if (_store == null)
        {
            return;
        }

        _source = (HwndSource)PresentationSource.FromVisual(this)!;
        _source.AddHook(ReceiveMessage);
        _screen = new(_source.Handle);
        _service = new(_store, _model.Preferences,
            preferences => RecordingService.ReadNative(_screen, _network, preferences), _network.Stop);
        _tray = new(Dispatcher, BringBack, Toggle, () => { AllowExit(); Close(); });
        _clock.Start();
        RefreshStatus();
        Refresh();
    }

    private nint ReceiveMessage(nint window, int message, nint wParam, nint lParam, ref bool handled)
    {
        if (_screen?.HandleMessage(message, wParam, lParam) == true)
        {
            _service?.BreakContinuity();
        }

        return 0;
    }

    private void RegisterCommands()
    {
        CommandBindings.Add(new(Actions.Page, (_, e) => Navigation.SelectedIndex = int.Parse((string)e.Parameter)));
        CommandBindings.Add(new(Actions.AppDetails, (_, e) => ShowDetails((AppRow)e.Parameter)));
        CommandBindings.Add(new(Actions.Network, (_, _) => ToggleNetwork()));
        CommandBindings.Add(new(Actions.Save, (_, _) => SaveSettings()));
        CommandBindings.Add(new(Actions.HideApp, (_, _) => HideProcess()));
        CommandBindings.Add(new(Actions.RevealApp, (_, e) => SetHidden((string)e.Parameter, false)));
        CommandBindings.Add(new(Actions.Export, (_, _) => Export()));
        CommandBindings.Add(new(Actions.Backup, (_, _) => Backup()));
        CommandBindings.Add(new(Actions.Clear, (_, _) => Clear()));
    }

    internal void Navigate(int index) => Navigation.SelectedIndex = index;

    private void SwitchPage(object sender, SelectionChangedEventArgs e)
    {
        if (!_ready || Navigation.SelectedIndex < 0)
        {
            return;
        }

        _model.Page = Navigation.SelectedIndex;
        if (_model.IsSettings)
        {
            _model.LoadFields();
        }

        // 大表只让行列表滚动，标题和筛选条件始终留在视口中。
        Scroller.VerticalScrollBarVisibility = _model.Page is 1 or 3
            ? ScrollBarVisibility.Disabled : ScrollBarVisibility.Auto;
        Scroller.ScrollToTop();
        PageContent.ContentTemplate = (DataTemplate)FindResource(Pages[_model.Page]);
        if (_model.Page == 4 || _seenRevision != _service?.Revision)
        {
            Refresh();
        }
    }

    protected override void OnPreviewKeyDown(KeyEventArgs e)
    {
        base.OnPreviewKeyDown(e);
        if (!_model.ShowIntro && Keyboard.Modifiers == ModifierKeys.Control && e.Key is >= Key.D1 and <= Key.D6)
        {
            Navigate(e.Key - Key.D1);
            e.Handled = true;
        }
        else if (e.Key == Key.F5)
        {
            Refresh();
            e.Handled = true;
        }
    }

    private void OnTick(object? sender, EventArgs args)
    {
        RefreshStatus();
        var today = Today();
        var rollover = today != _today;
        if (rollover)
        {
            if (_lastDay == _today || _lastDay > today)
            {
                _lastDay = today;
            }

            _today = today;
            UpdateCalendar();
        }

        // 多日报表只需约半分钟增量再读一次。单日保留五秒刷新，历史日期由用户导航或 F5 刷新。
        var revision = _service?.Revision ?? 0;
        var refreshDue = revision > _seenRevision && (_days == 1 || revision - _seenRevision >= 6);
        if (IsVisible && WindowState != WindowState.Minimized && !_model.IsSettings &&
            !_model.Loading && (rollover || refreshDue && _lastDay == _today))
        {
            Refresh(false);
        }

        if (_model.Running && --_alertCountdown <= 0)
        {
            _alertCountdown = 30;
            CheckAlerts();
        }
    }

    private void RefreshStatus()
    {
        if (_service == null)
        {
            return;
        }

        var wasRunning = _model.Running;
        _model.Update(_model.Preferences, _service.State, _network.Status);
        _tray?.Update(_model.StateLabel, _model.ActionLabel);
        if (wasRunning && _service.State.Error is { } error)
        {
            _tray?.Notify(error);
        }
    }

    /// <summary>历史查询移出 UI 线程。只有最近一次请求能更新界面，避免切换日期时旧查询覆盖新选择。</summary>
    private async void Refresh(bool showProgress = true)
    {
        if (_store == null || _closing)
        {
            return;
        }

        var generation = ++_generation;
        var revision = _service?.Revision ?? 0;
        var preferences = _model.Preferences;
        var period = new ReportPeriod(_lastDay, _days, preferences.DayStart, TimeZoneInfo.Local);
        var comparison = _model.Page == 4;
        _model.Loading = showProgress;
        try
        {
            var data = await Task.Run(() =>
            {
                var report = new UsageReport(period, _store.Read(period), preferences);
                var previous = comparison ? period.Previous() : null;
                var prior = previous == null ? null : new UsageReport(previous, _store.Read(previous), preferences);
                return new DashboardData(report, prior, preferences);
            });
            if (generation == _generation && !_closing)
            {
                _seenRevision = revision;
                _model.Apply(data);
            }
        }
        catch (Exception ex) when (RecordingService.IsStorageError(ex) || ex is ObjectDisposedException or InvalidOperationException)
        {
            if (!_closing && generation == _generation)
            {
                Notify("未能读取统计数据，当前保留上次结果。请按 F5 重试。");
            }
        }
        finally
        {
            if (!_closing && generation == _generation)
            {
                _model.Loading = false;
            }
        }
    }

    private DateOnly Today() => ReportPeriod.Today(DateTimeOffset.Now, _model.Preferences.DayStart, TimeZoneInfo.Local);

    private void ChangePeriod(object sender, RoutedEventArgs e)
    {
        if (_ready && sender is RadioButton { Tag: string text })
        {
            _days = int.Parse(text);
            UpdateCalendar();
            Refresh();
        }
    }

    private void UpdateCalendar()
    {
        _calendarSync = true;
        try
        {
            CalendarButton.Content = _lastDay.ToString("yyyy.MM.dd");
            NextButton.IsEnabled = _lastDay < _today;
            DateCalendar.DisplayDateStart = new DateTime(1971, 1, 1);
            DateCalendar.DisplayDateEnd = _today.ToDateTime(TimeOnly.MinValue);
            DateCalendar.SelectedDate = _lastDay.ToDateTime(TimeOnly.MinValue);
            DateCalendar.DisplayDate = DateCalendar.SelectedDate.Value;
        }
        finally
        {
            _calendarSync = false;
        }
    }

    private void OpenCalendar(object sender, RoutedEventArgs e) => CalendarPopup.IsOpen = true;
    private void PreviousPeriod(object sender, RoutedEventArgs e) => SetDate(_lastDay.AddDays(-_days));
    private void NextPeriod(object sender, RoutedEventArgs e) => SetDate(_lastDay.AddDays(_days));
    private void BackToToday(object sender, RoutedEventArgs e) => SetDate(_today);

    private void ChooseDate(object sender, SelectionChangedEventArgs e)
    {
        if (!_calendarSync && DateCalendar.SelectedDate is { } date)
        {
            CalendarPopup.IsOpen = false;
            SetDate(DateOnly.FromDateTime(date));
        }
    }

    private void SetDate(DateOnly date)
    {
        _lastDay = DateOnly.FromDayNumber(Math.Clamp(date.DayNumber, new DateOnly(1971, 1, 1).DayNumber, _today.DayNumber));
        UpdateCalendar();
        Refresh();
    }

    private void Notify(string message)
    {
        _model.Notice = message;
        _toast.Stop();
        _toast.Start();
    }

    internal void BringBack()
    {
        if (!_closing)
        {
            Show();
            if (WindowState == WindowState.Minimized)
            {
                WindowState = WindowState.Normal;
            }

            Activate();
            Refresh();
        }
    }

    internal void AllowExit() => _allowExit = true;

    protected override void OnClosing(CancelEventArgs e)
    {
        if (!_allowExit && _tray != null && _model.Running && _model.Preferences.CloseToTray)
        {
            e.Cancel = true;
            Hide();
            if (!_trayHint)
            {
                _trayHint = true;
                _tray.Notify("Ttg 正在托盘记录。单击可打开，右键可暂停或退出。");
            }
        }

        base.OnClosing(e);
    }

    protected override void OnClosed(EventArgs e)
    {
        _closing = true;
        _clock.Stop();
        _toast.Stop();
        _source?.RemoveHook(ReceiveMessage);
        try
        {
            _service?.Dispose();
        }
        catch (Exception ex) when (RecordingService.IsStorageError(ex))
        {
            MessageBox.Show("最近一批记录未能写入。请检查磁盘空间。", "Ttg", MessageBoxButton.OK, MessageBoxImage.Warning);
        }
        finally
        {
            _network.Dispose();
            _screen?.Dispose();
            _tray?.Dispose();
        }

        base.OnClosed(e);
        if (_store != null)
        {
            Application.Current.Shutdown();
        }
    }
}
