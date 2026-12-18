using Ttg.Data;
using Ttg.Desktop.Services;

namespace Ttg.Windows.Tests;

public sealed class RecorderTests
{
    private static readonly ReportPeriod Period = new(new(2026, 12, 15), 1, 0, TimeZoneInfo.Utc);
    private static readonly Preferences On = new() { HasStarted = true, Paused = false };
    private long _time = Period.Start;
    private int _calls;

    private CaptureInput TestInput(Preferences preferences)
    {
        _calls++;
        var second = _time++;
        return new(new(second, second * 1000, new(Presence.Active, "fixture"),
            [new(1, new(_calls * 10, _calls * 3))], true),
            [new(second - 1, "fixture", new(3, 7))], 0);
    }

    [Fact]
    public void OptInPauseResumeAndClearHaveHardBoundaries()
    {
        using var db = new UsageStore(":memory:");
        var stops = 0;
        using var service = new RecordingService(db, new(), TestInput, () => stops++, false);
        service.Tick();
        Assert.Equal(0, _calls);
        service.Configure(On);
        for (var i = 0; i < 4; i++)
        {
            service.Tick();
        }

        Assert.Throws<InvalidOperationException>(service.ClearPausedHistory);
        service.Configure(On with { Paused = true });
        Assert.Equal(1, stops);
        service.Tick();
        Assert.Equal(4, _calls);
        _time += 3600;
        service.Configure(On);
        service.Tick();
        service.Tick();
        service.Configure(On with { Paused = true });
        var report = new UsageReport(Period, db.Read(Period), On);
        Assert.Equal(4, report.Total.Screen);
        Assert.Equal(52, report.Total.Device.Total);
        Assert.Equal(40, report.Total.PerApp.Total);
        Assert.Equal(2, report.Timeline.Count);
        service.ClearPausedHistory();
        Assert.Empty(db.Read(Period).Activities);
    }

    [Fact]
    public void RenamingAppsDoesNotDropASecondAndPrivacyChangesCutTheBaseline()
    {
        using var store = new UsageStore(":memory:");
        using var recorder = new RecordingService(store, On, TestInput, () => { }, false);
        recorder.Tick();
        recorder.Tick();
        recorder.Configure(On.WithRule("fixture", new("测试软件", "办公")));
        recorder.Tick();
        recorder.Tick();
        recorder.Configure(On.WithRule("fixture", new(Hidden: true)));
        recorder.Tick();
        recorder.Tick();
        recorder.SaveNow();
        var raw = store.Read(Period);
        Assert.Equal(3, raw.Activities[0].Seconds);
        Assert.Equal(1, raw.Activities[1].Seconds);
        Assert.Equal(AppKey.Private, raw.Activities[1].Window.App);
        Assert.Contains(raw.Flows, row => row.App == AppKey.Private);
        Assert.Equal(52, raw.Network.Sum(row => row.Device.Total));
    }

    [Fact]
    public void TimeReversalStopsCaptureAndReleasesNetwork()
    {
        using var db = new UsageStore(":memory:");
        var stopped = false;
        using var service = new RecordingService(db, On, TestInput, () => stopped = true, false);
        service.Tick();
        service.Tick();
        _time -= 200;
        service.Tick();
        Assert.NotNull(service.State.Error);
        Assert.True(stopped);
        service.Tick();
        Assert.Equal(3, _calls);
        Assert.Equal(1, Assert.Single(db.Read(Period).Activities).Seconds);
    }

    [Fact]
    public void ScreenLockAndNetworkHeartbeatsAreIndependent()
    {
        using var db = new UsageStore(":memory:");
        CaptureInput Locked(Preferences p)
        {
            var sample = TestInput(p);
            return sample with { Point = sample.Point with { Window = new(Presence.LockedOrOff, "") } };
        }

        using var service = new RecordingService(db, On, Locked, () => { }, false);
        for (var i = 0; i < 5; i++)
        {
            service.Tick();
        }

        var report = new UsageReport(Period, db.Read(Period), On);
        Assert.Equal(0, report.Total.Screen);
        Assert.Equal(40, report.Total.Away.Total);
        Assert.Equal(4, report.Total.Coverage.PerApp);
    }
}
