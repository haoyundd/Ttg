namespace Ttg.Core;

/// <summary>只把亮屏且解锁的时间归给前台应用。长时间无输入仍可能在阅读或看视频。</summary>
public enum Presence
{
    LockedOrOff,
    Active,
    Idle,
    InputUnknown,
    DisplayUnknown
}

public enum FlowContext
{
    Foreground,
    Background,
    Away,
    Unknown
}

/// <summary>上下行一直分开累计，设备计数和按进程计数是两个独立口径。</summary>
public readonly record struct Traffic(long Received, long Sent)
{
    public long Total => checked(Received + Sent);
    public static Traffic operator +(Traffic a, Traffic b) =>
        new(checked(a.Received + b.Received), checked(a.Sent + b.Sent));
}

public readonly record struct AdapterReading(ulong Id, Traffic Cumulative);

/// <summary>仅保留进程短名。无法解析的进程与主动隐藏的进程分别汇总。</summary>
public static class AppKey
{
    public const string Unknown = ":unknown";
    public const string Private = ":private";
    public const string System = ":system";

    public static string Normalize(string? name)
    {
        var value = name?.Trim();
        if (string.IsNullOrEmpty(value) || value.Length > 260 ||
            value.IndexOfAny(['/', '\\', ':', '\0']) >= 0 || value.Any(char.IsControl))
        {
            return Unknown;
        }

        if (value.EndsWith(".exe", StringComparison.OrdinalIgnoreCase))
        {
            value = value[..^4].Trim();
        }

        return string.IsNullOrEmpty(value) ? Unknown : value.ToLowerInvariant();
    }
}

public readonly record struct Observation(Presence State, string App)
{
    public bool ScreenOn => State is Presence.Active or Presence.Idle or Presence.InputUnknown;

    /// <summary>关屏和锁屏不探测应用名；无法获取输入状态时保留屏幕使用时间。</summary>
    public static Observation Create(bool? unlockedAndLit, TimeSpan? idle, int idleMinutes, string app) =>
        unlockedAndLit switch
        {
            false => new(Presence.LockedOrOff, ""),
            null => new(Presence.DisplayUnknown, ""),
            _ when !idle.HasValue => new(Presence.InputUnknown, app),
            _ when idle.Value.TotalMinutes >= idleMinutes => new(Presence.Idle, app),
            _ => new(Presence.Active, app)
        };

    public FlowContext Classify(string source) => State switch
    {
        Presence.Idle or Presence.LockedOrOff => FlowContext.Away,
        Presence.Active when App is not AppKey.Unknown && source is not AppKey.Unknown =>
            source == App ? FlowContext.Foreground : FlowContext.Background,
        _ => FlowContext.Unknown
    };
}

/// <summary>时间统一用 UTC Unix 秒，所有区间左闭右开，展示时再转换为本地时间。</summary>
public readonly record struct Activity(long Start, long End, Observation Window)
{
    public long Seconds => End - Start;
}

public readonly record struct Coverage(long Observed, long Device, long PerApp, long LostEvents)
{
    public static Coverage operator +(Coverage a, Coverage b) => new(
        a.Observed + b.Observed, a.Device + b.Device, a.PerApp + b.PerApp, a.LostEvents + b.LostEvents);
}

public readonly record struct NetworkMinute(long At, Traffic Device, Coverage Coverage);
public readonly record struct AppTraffic(long At, string App, FlowContext Context, Traffic Bytes, Traffic ViaProxy = default);
public readonly record struct ProcessTraffic(long At, string App, Traffic Bytes, Traffic ViaProxy = default);

public sealed record Measurements(
    IReadOnlyList<Activity> Activities, IReadOnlyList<NetworkMinute> Network, IReadOnlyList<AppTraffic> Flows)
{
    public static Measurements Empty { get; } = new([], [], []);
}

public sealed record Sample(
    long Second, long MonotonicMs, Observation Window,
    IReadOnlyList<AdapterReading> Adapters, bool PerAppLive);
