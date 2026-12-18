using System.ComponentModel;
using System.Runtime.CompilerServices;
using Ttg.Core;
using Ttg.Desktop.Services;
using Ttg.Windows;

namespace Ttg.Desktop.Presentation;

/// <summary>仅维护交互状态和格式化文本。筛选与排序不会影响原始采样。</summary>
internal sealed class Dashboard : INotifyPropertyChanged
{
    private string _search = "";
    private int _sort;
    private int _timelineFilter;
    private string _timelineSearch = "";
    private CaptureStatus _capture;
    private RecorderState _state = new();
    private string _notice = "";
    private bool _loading;
    private bool _proxyRanking;
    private int _page;
    private Preferences _preferences;

    public event PropertyChangedEventHandler? PropertyChanged;
    public DashboardData Data { get; private set; }
    public Preferences Preferences => _preferences;
    public bool Running => _preferences.Recording && _state.Error == null;
    public bool ShowIntro { get; private set; }
    public string ActionLabel => _state.Error != null ? "重试" : Running ? "暂停记录" : _preferences.HasStarted ? "继续记录" : "开始记录";
    public string StateLabel => _state.Error != null ? "采集已停" : Running ? "正在记录" : _preferences.HasStarted ? "已暂停" : "尚未开始";
    public string StateColor => _state.Error != null ? "#B23A2D" : Running ? "#087560" : "#626C86";
    public string StateDot => Running ? "#18B08C" : _state.Error == null ? "#979EAD" : "#D96344";
    public string ActionIcon => Running ? "\uE769" : "\uE768";
    public string IdleNotice => $"连续 {_preferences.IdleMinutes} 分钟无输入后归为空闲，仍计入屏幕和前台时间。";
    public bool FlowEnabled => _capture is CaptureStatus.Connecting or CaptureStatus.Live;
    public string FlowButton => FlowEnabled ? "停止分应用采集" : "开启分应用采集";
    public string FlowStatus => _capture switch
    {
        CaptureStatus.Connecting => "正在等待 Windows 授权和采集进程连接…",
        CaptureStatus.Live => "分应用采集运行中，暂停或退出后自动关闭。",
        CaptureStatus.Cancelled => "已取消授权，整机流量仍会记录。",
        CaptureStatus.Unavailable => "无法建立跟踪会话。请检查权限或其他跟踪工具，然后重试。",
        CaptureStatus.Interrupted => "采集连接中断，整机计数不受影响。可重新开启。",
        _ when Running => "分应用采集需本次 Windows 管理员授权。仅统计字节数，不保存网络内容。",
        _ => "先开始记录，再单独授权分应用统计。"
    };
    public string Warning => _state.Error ?? (_state.DisplayUnknown ? "屏幕状态暂时不可用，已跳过相关时长。" :
        _state.NoAdapter ? "未发现可用的硬件网卡，整机流量将保留为空。" :
        _capture is CaptureStatus.Interrupted or CaptureStatus.Unavailable ? FlowStatus : Data.QualityNote);

    public bool ProxyRanking
    {
        get => _proxyRanking && Data.HasProxy;
        set
        {
            if (Set(ref _proxyRanking, value))
            {
                Raise(nameof(FlowRows), nameof(HasRows));
            }
        }
    }
    public bool HasRows => ProxyRanking ? Data.HasProxy : Data.HasFlows;
    public IEnumerable<AppRow> FlowRows => ProxyRanking ?
        Data.ProxyApps.Take(5).Select(row => row with { ShowProxy = true }) : Data.FlowLeaders;

    public string Notice { get => _notice; set => Set(ref _notice, value); }
    public bool Loading { get => _loading; set => Set(ref _loading, value); }
    public int Page
    {
        get => _page;
        set
        {
            if (Set(ref _page, value))
            {
                Raise(nameof(Title), nameof(IsSettings));
            }
        }
    }
    public string Title => Page switch
    {
        1 => "应用统计",
        2 => "网络流量",
        3 => "时间轴",
        4 => "使用报告",
        5 => "设置",
        _ => "使用概览"
    };
    public bool IsSettings => Page == 5;
    public string Search
    {
        get => _search;
        set { if (Set(ref _search, value)) { Raise(nameof(AppRows)); } }
    }
    public int Sort
    {
        get => _sort;
        set { if (Set(ref _sort, value)) { Raise(nameof(AppRows)); } }
    }
    public int TimelineFilter
    {
        get => _timelineFilter;
        set { if (Set(ref _timelineFilter, value)) { Raise(nameof(TimelineRows)); } }
    }
    public string TimelineSearch
    {
        get => _timelineSearch;
        set { if (Set(ref _timelineSearch, value)) { Raise(nameof(TimelineRows)); } }
    }

    public IEnumerable<AppRow> AppRows
    {
        get
        {
            var rows = Data.Apps.Where(row => string.IsNullOrWhiteSpace(Search) ||
                $"{row.Name} {row.File} {row.Category}".Contains(Search.Trim(), StringComparison.OrdinalIgnoreCase));
            return Sort switch
            {
                1 => rows.OrderByDescending(r => r.Values.Active),
                2 => rows.OrderByDescending(r => r.Values.PerApp.Total),
                3 => rows.OrderByDescending(r => r.Values.PerApp.Received),
                4 => rows.OrderByDescending(r => r.Values.PerApp.Sent),
                5 => rows.OrderByDescending(r => r.Values.ViaProxy.Total),
                _ => rows
            };
        }
    }

    public IEnumerable<TimelineRow> TimelineRows => Data.Timeline.Where(row =>
        (string.IsNullOrWhiteSpace(TimelineSearch) || $"{row.Name} {row.Key}".Contains(TimelineSearch.Trim(), StringComparison.OrdinalIgnoreCase)) &&
        (TimelineFilter switch
        {
            1 => row.State == "活跃",
            2 => row.State == "空闲",
            3 => row.Key.Length == 0,
            _ => true
        }));

    public string IdleText { get; set; } = "";
    public string DayText { get; set; } = "";
    public string TimeLimitText { get; set; } = "";
    public string FlowLimitText { get; set; } = "";
    public bool Minimize { get; set; }
    public string HideName { get; set; } = "";
    public IEnumerable<HiddenRow> Hidden => _preferences.Rules.Where(p => p.Value.Hidden)
        .Select(p => new HiddenRow(p.Key)).OrderBy(p => p.Key);

    public Dashboard(Preferences preferences, DashboardData data)
    {
        _preferences = preferences;
        Data = data;
        ShowIntro = !preferences.HasStarted;
        LoadFields();
    }

    public void LoadFields()
    {
        IdleText = _preferences.IdleMinutes.ToString();
        DayText = _preferences.DayStart.ToString();
        TimeLimitText = _preferences.DailyMinutes.ToString();
        FlowLimitText = _preferences.DailyMegabytes.ToString();
        Minimize = _preferences.CloseToTray;
        HideName = "";
        Raise(nameof(IdleText), nameof(DayText), nameof(TimeLimitText), nameof(FlowLimitText), nameof(Minimize), nameof(HideName));
    }

    public Preferences? ReadFields()
    {
        if (!int.TryParse(IdleText, out var idle) || !int.TryParse(DayText, out var day) ||
            !int.TryParse(TimeLimitText, out var time) || !int.TryParse(FlowLimitText, out var flow))
        {
            return null;
        }

        var value = _preferences with
        {
            IdleMinutes = idle,
            DayStart = day,
            DailyMinutes = time,
            DailyMegabytes = flow,
            CloseToTray = Minimize
        };
        return value.IsValid() ? value : null;
    }

    public void ResetHideName()
    {
        HideName = "";
        Raise(nameof(HideName));
    }

    public void CloseIntro()
    {
        ShowIntro = false;
        Raise(nameof(ShowIntro));
    }

    public void Apply(DashboardData data)
    {
        Data = data;
        Raise(nameof(Data), nameof(AppRows), nameof(TimelineRows), nameof(Warning),
            nameof(FlowRows), nameof(HasRows), nameof(ProxyRanking));
    }

    public void Update(Preferences preferences, RecorderState state, CaptureStatus capture)
    {
        if (preferences == _preferences && state == _state && capture == _capture)
        {
            return;
        }

        _preferences = preferences;
        _state = state;
        _capture = capture;
        Raise(nameof(Preferences), nameof(Running), nameof(ActionLabel), nameof(StateLabel), nameof(StateColor),
            nameof(StateDot), nameof(ActionIcon), nameof(IdleNotice), nameof(FlowEnabled), nameof(FlowButton),
            nameof(FlowStatus), nameof(Warning), nameof(Hidden));
    }

    private void Raise(params string[] names)
    {
        foreach (var name in names)
        {
            PropertyChanged?.Invoke(this, new(name));
        }
    }

    private bool Set<T>(ref T field, T value, [CallerMemberName] string? name = null)
    {
        if (EqualityComparer<T>.Default.Equals(field, value))
        {
            return false;
        }

        field = value;
        PropertyChanged?.Invoke(this, new(name));
        return true;
    }
}
