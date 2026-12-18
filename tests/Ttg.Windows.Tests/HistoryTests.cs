using Ttg.Data;
using Ttg.Desktop.Presentation;
using Xunit.Abstractions;
using Stopwatch = System.Diagnostics.Stopwatch;

namespace Ttg.Windows.Tests;

public sealed class HistoryTests(ITestOutputHelper output)
{
    [Fact]
    public void ThirtyDaysMatchDailyTotalsAndNeverBlendProxyBytes()
    {
        const int days = 30;
        const int minutes = 8 * 60;
        const int apps = 8;
        var range = new ReportPeriod(new DateOnly(2026, 8, 30), days, 4, TimeZoneInfo.Utc);
        using var store = new UsageStore(":memory:");
        var names = Enumerable.Range(0, apps).Select(index => $"test-{index}").ToArray();
        foreach (var slot in range.Slots)
        {
            var activity = new List<Activity>(minutes);
            var adapters = new List<NetworkMinute>(minutes);
            var flows = new List<AppTraffic>(minutes * apps);
            for (var minute = 0; minute < minutes; minute++)
            {
                var at = slot.Start + 3600 + minute * 60;
                var app = minute % apps;
                var state = minute % 5 == 0 ? Presence.Idle : Presence.Active;
                var observation = new Observation(state, names[app]);
                activity.Add(new(at, at + 60, observation));
                adapters.Add(new(at, new(100_000, 20_000), new(60, 60, 60, 0)));
                foreach (var name in names)
                {
                    flows.Add(new(at, name, observation.Classify(name), new(9_000, 2_000), new(10, 1)));
                }
            }

            store.Save(new(activity, adapters, flows));
        }

        var sw = Stopwatch.StartNew();
        var data = new DashboardData(new(range, store.Read(range), new()), null, new());
        sw.Stop();
        output.WriteLine($"合成数据 {days * minutes} 个前台段、{days * minutes * apps} 条流量，读库及组装耗时 {sw.ElapsedMilliseconds} ms。");
        Assert.Equal(days * minutes * 60, data.Total.Screen);
        Assert.Equal(days * minutes * 48, data.Total.Active);
        Assert.Equal(days * minutes * 120_000L, data.Total.Device.Total);
        Assert.Equal(days * minutes * apps * 11_000L, data.Total.PerApp.Total);
        Assert.Equal(days * minutes * apps * 11L, data.Total.ViaProxy.Total);
        Assert.Equal(data.Total.PerApp.Total, data.Apps.Sum(row => row.Values.PerApp.Total));
        Assert.Equal(data.Total.PerApp.Total, data.Total.Foreground.Total + data.Total.Away.Total + data.Total.Background.Total);
        Assert.Equal(apps, data.Apps.Count);
        Assert.Equal(days - 1, data.Timeline.Count(row => row.Name == "未记录"));
        Assert.All(data.Report.Slots, s => Assert.Equal(minutes * 60, s.Values.Screen));
    }
}
