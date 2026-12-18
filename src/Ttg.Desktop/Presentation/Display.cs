using System.Globalization;
using Ttg.Core;

namespace Ttg.Desktop.Presentation;

/// <summary>全部页面共用的单位与名称规则，缺测显示破折号，真实的零保持为零。</summary>
internal static class Display
{
    private static readonly string[] Units = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];

    internal static string Duration(long seconds) => seconds switch
    {
        >= 3600 => $"{seconds / 3600} 小时 {seconds / 60 % 60} 分",
        >= 60 => $"{seconds / 60} 分 {seconds % 60} 秒",
        _ => $"{seconds} 秒"
    };

    internal static string Bytes(long bytes)
    {
        var amount = (double)bytes;
        var unit = 0;
        while (amount >= 1024 && unit < Units.Length - 1)
        {
            unit++;
            amount /= 1024;
        }

        return amount.ToString(unit == 0 ? "0" : "0.##", CultureInfo.InvariantCulture) + " " + Units[unit];
    }

    internal static string Change(long now, long previous, bool available, bool traffic = false)
    {
        if (!available)
        {
            return "暂无可比记录";
        }

        var diff = now - previous;
        var text = traffic ? Bytes(Math.Abs(diff)) : Duration(Math.Abs(diff));
        return diff == 0 ? "与上期相同" : $"比上期{(diff > 0 ? "多" : "少")} {text}";
    }

    internal static string PresenceName(Presence mode) => mode switch
    {
        Presence.Active => "活跃",
        Presence.Idle => "空闲",
        Presence.LockedOrOff => "锁屏或息屏",
        Presence.DisplayUnknown => "屏幕状态未知",
        _ => "输入状态未知"
    };

    public static (string Label, string Category) Name(string key, Preferences settings)
    {
        var (label, group) = key switch
        {
            AppKey.Private => ("已隐藏应用", "隐私"),
            AppKey.System => ("系统及其他会话", "系统"),
            AppKey.Unknown => ("未识别进程", "其他"),
            "chrome" => ("Google Chrome", "浏览器"),
            "msedge" => ("Microsoft Edge", "浏览器"),
            "firefox" => ("Firefox", "浏览器"),
            "brave" => ("Brave", "浏览器"),
            "explorer" => ("文件资源管理器", "系统"),
            "applicationframehost" => ("Windows 应用宿主", "系统"),
            "searchhost" => ("Windows 搜索", "系统"),
            "systemsettings" => ("Windows 设置", "系统"),
            "notepad" => ("记事本", "办公"),
            "winword" => ("Word", "办公"),
            "powerpnt" => ("PowerPoint", "办公"),
            "excel" => ("Excel", "办公"),
            "onenote" => ("OneNote", "办公"),
            "outlook" => ("Outlook", "办公"),
            "wps" or "et" or "wpp" => ("WPS · " + key.ToUpperInvariant(), "办公"),
            "wechat" or "weixin" => ("微信", "沟通"),
            "qq" => ("QQ", "沟通"),
            "dingtalk" => ("钉钉", "沟通"),
            "feishu" or "lark" => ("飞书", "沟通"),
            "obsidian" => ("Obsidian", "学习"),
            "zotero" => ("Zotero", "学习"),
            "code" => ("Visual Studio Code", "开发"),
            "devenv" => ("Visual Studio", "开发"),
            "idea64" => ("IntelliJ IDEA", "开发"),
            "pycharm64" => ("PyCharm", "开发"),
            "windowsterminal" => ("Windows 终端", "开发"),
            "figma" => ("Figma", "设计"),
            "photoshop" => ("Photoshop", "设计"),
            "steam" => ("Steam", "娱乐"),
            "bilibili" => ("哔哩哔哩", "娱乐"),
            "cloudmusic" => ("网易云音乐", "娱乐"),
            "ttg" => ("Ttg", "工具"),
            _ => (key, "未分类")
        };
        var rule = settings.Rules.GetValueOrDefault(key);
        return (string.IsNullOrWhiteSpace(rule?.Label) ? label : rule.Label,
            string.IsNullOrWhiteSpace(rule?.Category) ? group : rule.Category);
    }
}

internal sealed record AppRow
{
    public required string Key { get; init; }
    public required Totals Values { get; init; }
    public required string Name { get; init; }
    public required string Category { get; init; }
    public required bool HasTraffic { get; init; }
    public required double TimeShare { get; init; }
    public required double TrafficShare { get; init; }
    public double ProxyShare { get; init; }
    public bool ShowProxy { get; init; }
    public double RankShare => ShowProxy ? ProxyShare : TrafficShare;
    public string RankBytes => ShowProxy ? Proxy : Bytes;
    public string File => Key.StartsWith(':') ? "" : Key + ".exe";
    public bool CanEdit => !Key.StartsWith(':');
    public string Mark => StringInfo.GetNextTextElement(Name).ToUpperInvariant();
    private int ColorIndex => Key.Aggregate(0, (seed, ch) => (seed * 31 + ch) % 6);
    public string MarkFill => ColorIndex switch
    {
        0 => "#DFEBFF",
        1 => "#FFE8DB",
        2 => "#EAE5FF",
        3 => "#D7F5EF",
        4 => "#FCE3EC",
        _ => "#E7EEFA"
    };
    public string MarkInk => ColorIndex switch
    {
        0 => "#2054A0",
        1 => "#A84912",
        2 => "#5843BD",
        3 => "#087662",
        4 => "#AC355D",
        _ => "#354F87"
    };
    public string Time => Display.Duration(Values.Screen);
    public string Active => Display.Duration(Values.Active);
    public string Idle => Display.Duration(Values.Idle);
    public string Download => Traffic(Values.PerApp.Received);
    public string Upload => Traffic(Values.PerApp.Sent);
    public string Bytes => Traffic(Values.PerApp.Total);
    public string Proxy => Values.ViaProxy.Total > 0 ? Display.Bytes(Values.ViaProxy.Total) : "—";
    public string ProxyDown => Values.ViaProxy.Total > 0 ? Display.Bytes(Values.ViaProxy.Received) : "—";
    public string ProxyUp => Values.ViaProxy.Total > 0 ? Display.Bytes(Values.ViaProxy.Sent) : "—";
    public string Background => Traffic(Values.Background.Total);
    public string Away => Traffic(Values.Away.Total);
    public string Front => Traffic(Values.Foreground.Total);
    public string Unclassified => Traffic(Values.Unclassified.Total);
    public string Tooltip => File.Length > 0 ? $"{Name}  ·  {File}" : Name;

    private string Traffic(long bytes) => HasTraffic ? Display.Bytes(bytes) : "—";
}

internal sealed record CategoryRow(string Label, string Duration, double Share)
{
    public string Percent => Share.ToString("0.#", CultureInfo.InvariantCulture) + "%";
}

internal sealed record TimelineRow(string Start, string End, string Name, string State, string Duration, string Ink,
    long At, long Until, string Key);
internal sealed record HiddenRow(string Key)
{
    public string File => Key + ".exe";
}
