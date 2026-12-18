using Ttg.Core;

namespace Ttg.Desktop.Presentation;

/// <summary>在后台构建一次完整展示快照，一次切换数据源，避免页面读到不同时刻的总数和排行。</summary>
internal sealed class DashboardData
{
    public UsageReport Report { get; }
    public ReportPeriod Period => Report.Period;
    public Totals Total => Report.Total;
    public IReadOnlyList<AppRow> Apps { get; }
    public IReadOnlyList<AppRow> TimeLeaders { get; }
    public IReadOnlyList<AppRow> FlowLeaders { get; }
    public IReadOnlyList<AppRow> NetworkApps { get; }
    public IReadOnlyList<AppRow> ProxyApps { get; }
    public bool HasProxy => ProxyApps.Count != 0;
    public string ProxyTotal => Display.Bytes(Total.ViaProxy.Total);
    public IReadOnlyList<CategoryRow> Categories { get; }
    public IReadOnlyList<TimelineRow> Timeline { get; }
    public bool HasTime => TimeLeaders.Count > 0;
    public bool HasFlows => FlowLeaders.Count > 0;
    public bool HasTimeline => Timeline.Count > 0;
    public bool HasApps => Apps.Count > 0;
    public bool HasDevice => Total.Coverage.Device > 0;
    public bool HasObservation => Total.Coverage.Observed > 0;
    public bool HasScreen => Total.Coverage.Observed > Total.Uncertain;
    public string Screen => HasScreen ? Display.Duration(Total.Screen) : "—";
    public string Active => HasScreen && (Total.Screen == 0 || Total.Screen > Total.InputUnknown) ? Display.Duration(Total.Active) : "—";
    public string Idle => HasScreen ? Display.Duration(Total.Idle) : "—";
    public string Device => HasDevice ? Display.Bytes(Total.Device.Total) : "—";
    public string Download => HasDevice ? Display.Bytes(Total.Device.Received) : "—";
    public string Upload => HasDevice ? Display.Bytes(Total.Device.Sent) : "—";
    public string PerApp => Report.HasAppData ? Display.Bytes(Total.PerApp.Total) : "—";
    public string Away => Report.HasAppData ? Display.Bytes(Total.Away.Total) : "—";
    public string Background => Report.HasAppData ? Display.Bytes(Total.Background.Total) : "—";
    public string ScreenChange { get; }
    public string ActiveChange { get; }
    public string TrafficChange { get; }
    public string Range => Period.Days == 1 ? Period.LastDay.ToString("yyyy 年 M 月 d 日") :
        $"{Period.FirstDay:yyyy.M.d} — {Period.LastDay:yyyy.M.d}";
    public string Caption => $"{Range}    ·    每天 {Period.DayStart:00}:00 起算";
    public string CoverageText => HasObservation ? $"已记录 {Display.Duration(Total.Coverage.Observed)}" : "该时段暂无记录";
    public string ScreenNote => !HasScreen ? "亮屏且已解锁" : $"含空闲 {Idle}";
    public string ActiveNote => HasScreen && Total.Screen > 0
        ? $"占屏幕时间 {100.0 * Total.Active / Total.Screen:0.#}%" : "近期有键鼠输入";
    public string DeviceNote => HasDevice ? $"下载 {Download}" : "硬件网卡收发合计";
    public string FlowCoverage => !Report.HasAppData ? "所选时段未采集分应用流量" :
        $"应用采集覆盖 {Display.Duration(Total.Coverage.PerApp)}" +
        (Total.Coverage.LostEvents > 0 ? $"，有 {Total.Coverage.LostEvents} 条事件丢失" : "");
    public string DeviceCoverage => $"网卡计数覆盖 {Display.Duration(Total.Coverage.Device)}";
    public string EmptyFlow => Report.HasAppData ? "采集期间没有记录到非回环流量" : "未采集分应用流量";
    public string ChartHeading => Period.Days == 1 ? "分时使用" : "每日使用";
    public string LeaderCaption => HasTime ? $"{TimeLeaders[0].Name} 的前台时间最长" : "还没有前台时长";
    public string LeaderDetail => HasTime
        ? $"{TimeLeaders[0].Time}，占屏幕时间 {TimeLeaders[0].TimeShare:0.#}%。" : "有记录后，在这里查看使用最多的应用。";
    public string QualityNote
    {
        get
        {
            var notes = new List<string>();
            if (Total.Uncertain > 0)
            {
                notes.Add($"屏幕状态未知 {Display.Duration(Total.Uncertain)}");
            }

            if (Total.InputUnknown > 0)
            {
                notes.Add($"输入状态未知 {Display.Duration(Total.InputUnknown)}");
            }

            if (Total.Coverage.LostEvents > 0)
            {
                notes.Add($"丢失 {Total.Coverage.LostEvents} 条应用流量事件");
            }

            return string.Join("，", notes);
        }
    }

    public DashboardData(UsageReport report, UsageReport? previous, Preferences prefs)
    {
        Report = report;
        var old = previous?.Total;
        var compareTime = HasScreen && old != null && old.Coverage.Observed > old.Uncertain;
        ScreenChange = Display.Change(Total.Screen, old?.Screen ?? 0, compareTime);
        ActiveChange = Display.Change(Total.Active, old?.Active ?? 0, compareTime);
        TrafficChange = Display.Change(Total.Device.Total, old?.Device.Total ?? 0, HasDevice && old?.Coverage.Device > 0, true);
        Apps = report.Apps.Select(pair =>
        {
            var (name, category) = Display.Name(pair.Key, prefs);
            return new AppRow
            {
                Key = pair.Key,
                Values = pair.Value,
                Name = name,
                Category = category,
                HasTraffic = Report.HasAppData,
                TimeShare = pair.Value.Screen * 100d / Math.Max(1, Total.Screen),
                TrafficShare = pair.Value.PerApp.Total * 100d / Math.Max(1, Total.PerApp.Total),
                ProxyShare = pair.Value.ViaProxy.Total * 100d / Math.Max(1, Total.ViaProxy.Total)
            };
        }).OrderByDescending(row => row.Values.Screen).ThenBy(row => row.Name).ToArray();
        TimeLeaders = Apps.Where(row => row.Values.Screen > 0).Take(5).ToArray();
        NetworkApps = Apps.Where(row => row.Values.PerApp.Total > 0).OrderByDescending(row => row.Values.PerApp.Total).ToArray();
        ProxyApps = Apps.Where(row => row.Values.ViaProxy.Total > 0).OrderByDescending(row => row.Values.ViaProxy.Total).ToArray();
        FlowLeaders = NetworkApps.Take(5).ToArray();
        Categories = Apps.GroupBy(row => row.Category).Select(g => (g.Key, Seconds: g.Sum(r => r.Values.Screen)))
            .Where(row => row.Seconds > 0).OrderByDescending(row => row.Seconds)
            .Select(row => new CategoryRow(row.Key, Display.Duration(row.Seconds), row.Seconds * 100d / Math.Max(1, Total.Screen))).ToArray();
        Timeline = MakeTimeline(prefs);
    }

    /// <summary>只将两条观测之间的空白标为未记录，避免把未来时段和首次启动之前说成故障。</summary>
    private List<TimelineRow> MakeTimeline(Preferences prefs)
    {
        var rows = new List<TimelineRow>();
        var format = Period.Days > 1 ? "MM/dd HH:mm:ss" : "HH:mm:ss";
        string Clock(long at) => Period.Local(at).ToString(format);
        long? end = null;
        foreach (var activity in Report.Timeline)
        {
            if (end.HasValue && end < activity.Start)
            {
                rows.Add(new(Clock(end.Value), Clock(activity.Start), "未记录", "间隔",
                    Display.Duration(activity.Start - end.Value), "#8A5717", end.Value, activity.Start, ""));
            }

            var state = activity.Window.State;
            var label = activity.Window.ScreenOn ? Display.Name(activity.Window.App, prefs).Label : "—";
            var color = state switch
            {
                Presence.Active => "#414BC6",
                Presence.Idle => "#087D70",
                _ => "#616D82"
            };
            rows.Add(new(Clock(activity.Start), Clock(activity.End), label, Display.PresenceName(state),
                Display.Duration(activity.Seconds), color, activity.Start, activity.End, activity.Window.App));
            end = activity.End;
        }

        rows.Reverse();
        return rows;
    }
}
