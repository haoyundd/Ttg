namespace Ttg.Core;

/// <summary>
/// 把相邻快照转换为连续前台片段和分钟流量。单个采集线程持有，Flush 后保留计数基线。
/// </summary>
public sealed class SampleBuffer
{
    private readonly List<Activity> _activities = [];
    private readonly Dictionary<long, NetworkMinute> _minutes = [];
    private readonly Dictionary<(long At, string App, FlowContext Context), (Traffic Direct, Traffic Proxy)> _flows = [];
    private readonly Dictionary<long, Observation> _recent = [];
    private Sample? _last;
    private long _networkStart = long.MaxValue;

    /// <summary>只对同一块连续存在的网卡求差。接口重建、计数回退时不推算丢失字节。</summary>
    public static Traffic? Difference(IReadOnlyList<AdapterReading> before, IReadOnlyList<AdapterReading> after)
    {
        Traffic? result = null;
        foreach (var current in after)
        {
            foreach (var previous in before)
            {
                if (current.Id != previous.Id)
                {
                    continue;
                }

                var down = current.Cumulative.Received - previous.Cumulative.Received;
                var up = current.Cumulative.Sent - previous.Cumulative.Sent;
                if (down >= 0 && up >= 0)
                {
                    result = (result ?? default) + new Traffic(down, up);
                }

                break;
            }
        }

        return result;
    }

    /// <summary>长间隔、休眠和调时一律断开，避免凭上一次的活动填满整段空白。</summary>
    public void Observe(Sample current, IReadOnlyList<ProcessTraffic> events, long lost, Preferences settings)
    {
        var previous = _last;
        _last = current;
        var seconds = current.Second - (previous?.Second ?? current.Second);
        if (previous == null || seconds is < 0 or > 4 ||
            Math.Abs(current.MonotonicMs - previous.MonotonicMs - seconds * 1000) > 1500)
        {
            _recent.Clear();
            _networkStart = current.PerAppLive ? current.Second : long.MaxValue;
            return;
        }

        if (current.PerAppLive && !previous.PerAppLive)
        {
            _networkStart = current.Second;
        }

        if (seconds == 0)
        {
            // 定时器落入同一秒时只替换前台状态，不移动网卡基线。
            _last = previous with { Window = current.Window, PerAppLive = current.PerAppLive };
            _recent[current.Second] = current.Window;
            AddFlows(events, current.Second, settings, lost);
            return;
        }

        var window = previous.Window;
        var masked = window with { App = settings.Mask(window.App) };
        Append(new Activity(previous.Second, current.Second, masked));
        var delta = Difference(previous.Adapters, current.Adapters);
        var perApp = previous.PerAppLive && current.PerAppLive;
        for (var at = previous.Second; at < current.Second; at++)
        {
            _recent[at] = window;
            _recent.Remove(at - 30);
            var minute = at / 60 * 60;
            var counter = _minutes.GetValueOrDefault(minute);
            var index = at - previous.Second;
            var bytes = delta.GetValueOrDefault();
            var part = new Traffic(Share(bytes.Received, index, seconds), Share(bytes.Sent, index, seconds));
            _minutes[minute] = new NetworkMinute(minute, counter.Device + part,
                counter.Coverage + new Coverage(1, delta.HasValue ? 1 : 0, perApp ? 1 : 0, 0));
        }

        _recent[current.Second] = current.Window;
        AddFlows(events, current.Second, settings, lost);
        if (!current.PerAppLive)
        {
            _networkStart = long.MaxValue;
        }
    }

    /// <summary>把 ETW 延迟送达的事件对应到发生时的前台，超出短缓存的仍记录字节但不猜归属。</summary>
    private void AddFlows(IReadOnlyList<ProcessTraffic> events, long now, Preferences settings, long lost)
    {
        foreach (var item in events)
        {
            if (item.At < _networkStart || item.At > now || item.Bytes.Total == 0 && item.ViaProxy.Total == 0)
            {
                continue;
            }

            var context = _recent.TryGetValue(item.At, out var window)
                ? window.Classify(item.App) : FlowContext.Unknown;
            var key = (item.At / 60 * 60, settings.Mask(item.App), context);
            var prior = _flows.GetValueOrDefault(key);
            _flows[key] = (prior.Direct + item.Bytes, prior.Proxy + item.ViaProxy);
        }

        if (lost > 0)
        {
            var at = (now - 1) / 60 * 60;
            var minute = _minutes.GetValueOrDefault(at);
            _minutes[at] = new NetworkMinute(at, minute.Device, minute.Coverage + new Coverage(0, 0, 0, lost));
        }
    }

    // 在整秒边界拆分余数，让分钟两边加起来仍等于原始计数。
    private static long Share(long bytes, long index, long count) =>
        bytes / count + (index < bytes % count ? 1 : 0);

    private void Append(Activity activity)
    {
        if (_activities.Count > 0 && _activities[^1].End == activity.Start && _activities[^1].Window == activity.Window)
        {
            _activities[^1] = _activities[^1] with { End = activity.End };
            return;
        }

        _activities.Add(activity);
    }

    /// <summary>取出一笔可原子提交的数据；提交失败时由调用方保留并重试该笔。</summary>
    public Measurements Drain()
    {
        var result = new Measurements(_activities.ToArray(), _minutes.Values.ToArray(), _flows.Select(pair =>
            new AppTraffic(pair.Key.At, pair.Key.App, pair.Key.Context, pair.Value.Direct, pair.Value.Proxy)).ToArray());
        _activities.Clear();
        _minutes.Clear();
        _flows.Clear();
        return result;
    }

    /// <summary>暂停、隐私规则变更或会话切换后不能跨断点补算。</summary>
    public void Disconnect()
    {
        _last = null;
        _recent.Clear();
        _networkStart = long.MaxValue;
    }
}
