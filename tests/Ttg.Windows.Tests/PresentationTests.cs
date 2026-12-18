using System.Globalization;
using Ttg.Desktop.Presentation;

namespace Ttg.Windows.Tests;

public sealed class PresentationTests
{
    [Fact]
    public void MissingFlowIsDistinctFromMeasuredZero()
    {
        var period = new ReportPeriod(new(2026, 2, 8), 1, 0, TimeZoneInfo.Utc);
        var at = period.Start;
        DashboardData Make(int coverage) => new(new(period,
            new([new(at, at + 60, new(Presence.Active, "app"))], [new(at, new(), new(60, 60, coverage, 0))], []), new()), null, new());
        Assert.Equal("—", Make(0).Apps[0].Bytes);
        Assert.Equal("0 B", Make(60).Apps[0].Bytes);
        Assert.Equal("0 B", Make(0).Device);
        Assert.Equal("—", new DashboardData(new(period, Measurements.Empty, new()), null, new()).Device);
    }

    [Fact]
    public void ExportProtectsSpreadsheetsAndDoesNotRevealHiddenNames()
    {
        var prefs = new Preferences().WithRule("weixin", new("=1+1", "分类,\"名称\""))
            .WithRule("chrome", new("机密应用", Hidden: true));
        var data = Fixture.Create(prefs);
        using var writer = new StringWriter(CultureInfo.InvariantCulture);
        ReportExport.Write(writer, data);
        var report = writer.ToString();
        Assert.Contains("\"'=1+1\"", report);
        Assert.Contains("\"分类,\"\"名称\"\"\"", report);
        Assert.Contains("已隐藏应用", report);
        Assert.DoesNotContain("chrome", report, StringComparison.OrdinalIgnoreCase);
        Assert.DoesNotContain("机密应用", report);
        Assert.DoesNotContain("机密应用", string.Join(",", data.Timeline.Select(row => row.Name)));
    }

    [Fact]
    public void ProxyRankingIsIndependentFromTheDeviceAndNetworkRanking()
    {
        var prefs = new Preferences();
        var data = Fixture.Create(prefs);
        var dashboard = new Dashboard(prefs, data);
        var networkTop = dashboard.FlowRows.First();
        dashboard.ProxyRanking = true;
        Assert.Equal("weixin", Assert.Single(dashboard.FlowRows).Key);
        Assert.Equal(100d, Assert.Single(dashboard.FlowRows).RankShare);
        Assert.NotEqual(networkTop.Key, dashboard.FlowRows.First().Key);
        dashboard.ProxyRanking = false;
        Assert.Equal(networkTop.Key, dashboard.FlowRows.First().Key);
    }

    [Fact]
    public void SearchSortAndValidationDoNotMutateUnderlyingData()
    {
        var model = new Dashboard(new(), Fixture.Create(new())) { Search = "EDGE" };
        Assert.Equal("msedge", Assert.Single(model.AppRows).Key);
        model.Search = "沟通";
        Assert.Equal("weixin", Assert.Single(model.AppRows).Key);
        model.Search = "";
        model.Sort = 2;
        Assert.Equal(model.Data.FlowLeaders[0], model.AppRows.First());
        model.DayText = "24";
        Assert.Null(model.ReadFields());
        Assert.Equal(0, model.Preferences.DayStart);
        model.DayText = "4";
        Assert.Equal(4, model.ReadFields()?.DayStart);
        model.TimelineFilter = 2;
        Assert.NotEmpty(model.TimelineRows);
        Assert.All(model.TimelineRows, t => Assert.Equal("空闲", t.State));
    }
}

internal static class Fixture
{
    /// <summary>只供离线界面测试使用的固定样本，与任何实际进程和设备无关。</summary>
    internal static DashboardData Create(Preferences preferences)
    {
        var day = DateOnly.FromDateTime(DateTime.Now);
        var range = new ReportPeriod(day, 1, 0, TimeZoneInfo.Local);
        var apps = new[] { "chrome", "code", "weixin", "msedge", "zotero", "explorer", "figma", "bilibili", "超长名称测试应用程序需要截断且不能挤压邻近指标" };
        var events = new List<Activity>();
        var flows = new List<AppTraffic>();
        var adapter = new List<NetworkMinute>();
        var durations = new[] { 23, 45, 53, 31, 5, 32, 46, 39, 55, 41, 7, 28, 36, 41, 20 };
        for (var hour = 0; hour < durations.Length; hour++)
        {
            var at = range.Start + (hour + 7) * 3600;
            var seconds = durations[hour] * 60;
            var idle = seconds / 6;
            var app = apps[hour % apps.Length];
            events.Add(new(at, at + seconds - idle, new(Presence.Active, app)));
            events.Add(new(at + seconds - idle, at + seconds, new(Presence.Idle, app)));
            var down = (hour % 5 + 4) * 12_450_000L;
            var up = (hour % 7 + 1) * 1_230_000L;
            adapter.Add(new(at, new(down, up), new(seconds, seconds, seconds, 0)));
            flows.Add(new(at, app, FlowContext.Foreground, new(down - 75000, up)));
            flows.Add(new(at, apps[0], FlowContext.Background, new(30000, 1300)));
            flows.Add(new(at, apps[2], FlowContext.Away, new(25700, 1700), new(5410000, 123000)));
        }

        return new DashboardData(new(range, new(events, adapter, flows), preferences), null, preferences);
    }
}
