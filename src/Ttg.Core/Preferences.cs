namespace Ttg.Core;

public sealed record AppRule(string Label = "", string Category = "", bool Hidden = false);

/// <summary>只有主动开始才建立采集基线。分应用流量的临时授权不写入设置。</summary>
public sealed record Preferences
{
    public bool HasStarted { get; init; }
    public bool Paused { get; init; } = true;
    public bool CloseToTray { get; init; } = true;
    public int IdleMinutes { get; init; } = 5;
    public int DayStart { get; init; }
    public int DailyMinutes { get; init; }
    public int DailyMegabytes { get; init; }
    public Dictionary<string, AppRule> Rules { get; init; } = [];

    public bool Recording => HasStarted && !Paused;

    /// <summary>持久化和绘图前各执行一次，隐藏规则也能立即遮盖既有历史。</summary>
    public string Mask(string key) =>
        Rules.TryGetValue(key, out var rule) && rule.Hidden ? AppKey.Private : key;

    public Preferences WithRule(string key, AppRule rule) =>
        this with { Rules = new Dictionary<string, AppRule>(Rules) { [key] = rule } };

    public bool IsValid() => IdleMinutes is >= 1 and <= 120 && DayStart is >= 0 and < 24 &&
        DailyMinutes is >= 0 and <= 1440 && DailyMegabytes is >= 0 and <= 10_000_000 &&
        Rules != null && Rules.All(pair => pair.Key.Length is > 0 and <= 260 &&
            pair.Value is { Label.Length: <= 60, Category.Length: <= 24 });
}
