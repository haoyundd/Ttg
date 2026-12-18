namespace Ttg.Core;

/// <summary>各维度都遵循同一套前台与流量口径，避免概览和详情分别计算。</summary>
public sealed class Totals
{
    public long Screen { get; private set; }
    public long Active { get; private set; }
    public long Idle { get; private set; }
    public long InputUnknown => Screen - Active - Idle;
    public long Uncertain { get; private set; }
    public Traffic Device { get; private set; }
    public Coverage Coverage { get; private set; }
    public Traffic PerApp { get; private set; }
    public Traffic ViaProxy { get; private set; }
    public Traffic Background { get; private set; }
    public Traffic Away { get; private set; }
    public Traffic Foreground { get; private set; }
    public Traffic Unclassified { get; private set; }

    internal void Add(Observation window, long seconds)
    {
        Screen += window.ScreenOn ? seconds : 0;
        Active += window.State == Presence.Active ? seconds : 0;
        Idle += window.State == Presence.Idle ? seconds : 0;
        Uncertain += window.State == Presence.DisplayUnknown ? seconds : 0;
    }

    internal void Add(NetworkMinute row)
    {
        Device += row.Device;
        Coverage += row.Coverage;
    }

    internal void Add(AppTraffic row)
    {
        // 同一份数据可能在客户端回环和代理出口各出现一次，绝不能相加。
        PerApp += row.Bytes;
        ViaProxy += row.ViaProxy;
        switch (row.Context)
        {
            case FlowContext.Foreground:
                Foreground += row.Bytes;
                break;
            case FlowContext.Background:
                Background += row.Bytes;
                break;
            case FlowContext.Away:
                Away += row.Bytes;
                break;
            default:
                Unclassified += row.Bytes;
                break;
        }
    }
}

public sealed record PeriodTotals(Slot Slot, Totals Values);

/// <summary>报表在读时裁剪；改起算点、时区、隐藏规则都无需重写原始历史。</summary>
public sealed class UsageReport
{
    private readonly Dictionary<string, Totals> _apps = [];
    private readonly List<Activity> _timeline = [];

    public ReportPeriod Period { get; }
    public Totals Total { get; } = new();
    public IReadOnlyDictionary<string, Totals> Apps => _apps;
    public IReadOnlyList<PeriodTotals> Slots { get; }
    public IReadOnlyList<Activity> Timeline => _timeline;
    public bool HasAppData => Total.Coverage.PerApp > 0 || Total.PerApp.Total > 0 || Total.ViaProxy.Total > 0;

    public UsageReport(ReportPeriod period, Measurements data, Preferences settings)
    {
        Period = period;
        Slots = period.Slots.Select(s => new PeriodTotals(s, new())).ToArray();
        foreach (var item in data.Activities)
        {
            AddActivity(item, settings);
        }

        foreach (var row in data.Network)
        {
            if (FindSlot(row.At) is { } slot)
            {
                slot.Values.Add(row);
                Total.Add(row);
            }
        }

        foreach (var row in data.Flows)
        {
            if (FindSlot(row.At) is { } slot)
            {
                slot.Values.Add(row);
                Total.Add(row);
                GetApp(settings.Mask(row.App)).Add(row);
            }
        }
    }

    private Totals GetApp(string app)
    {
        if (!_apps.TryGetValue(app, out var result))
        {
            result = new Totals();
            _apps.Add(app, result);
        }

        return result;
    }

    private void AddActivity(Activity item, Preferences settings)
    {
        var start = Math.Max(Period.Start, item.Start);
        var end = Math.Min(Period.End, item.End);
        if (end <= start)
        {
            return;
        }

        var window = item.Window with { App = settings.Mask(item.Window.App) };
        Total.Add(window, end - start);
        if (window.ScreenOn)
        {
            GetApp(window.App).Add(window, end - start);
        }

        if (_timeline.Count > 0 && _timeline[^1].End == start && _timeline[^1].Window == window)
        {
            _timeline[^1] = _timeline[^1] with { End = end };
        }
        else
        {
            _timeline.Add(new(start, end, window));
        }

        while (start < end && FindSlot(start) is { } slot)
        {
            var next = Math.Min(slot.Slot.End, end);
            slot.Values.Add(window, next - start);
            start = next;
        }
    }

    /// <summary>按真实 UTC 边界查找，适用于跨午夜和夏令时的重复小时。</summary>
    private PeriodTotals? FindSlot(long at)
    {
        var lo = 0;
        var hi = Slots.Count - 1;
        while (lo <= hi)
        {
            var mid = lo + (hi - lo) / 2;
            var slot = Slots[mid];
            if (at < slot.Slot.Start)
            {
                hi = mid - 1;
            }
            else if (at >= slot.Slot.End)
            {
                lo = mid + 1;
            }
            else
            {
                return slot;
            }
        }

        return null;
    }
}
