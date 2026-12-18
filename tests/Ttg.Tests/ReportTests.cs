namespace Ttg.Tests;

public sealed class ReportTests
{
    private static readonly DateOnly Day = new(2026, 12, 18);
    private static readonly TimeZoneInfo LocalZone = TimeZoneInfo.CreateCustomTimeZone("CN", TimeSpan.FromHours(8), "CN", "CN");

    [Fact]
    public void ViewingAndIdleAreSubsetsOfScreenAndMaskedAppsStayGrouped()
    {
        var period = new ReportPeriod(Day, 1, 4, LocalZone);
        var start = period.Start;
        var report = new UsageReport(period, new([
            new(start - 35, start + 60, new(Presence.Active, "one")),
            new(start + 60, start + 7200, new(Presence.Idle, "two")),
            new(start + 7200, start + 8200, new(Presence.LockedOrOff, "")),
            new(period.End - 20, period.End + 10, new(Presence.InputUnknown, "one"))
        ], [new(start, new(400, 200), new(60, 60, 0, 0))],
        [
            new(start, "one", FlowContext.Away, new(5, 4)),
            new(start, "two", FlowContext.Background, new(8, 9)),
            new(period.End, "other", FlowContext.Foreground, new(10, 11))
        ]), new Preferences().WithRule("one", new(Hidden: true)).WithRule("two", new(Hidden: true)));
        Assert.Equal(7220, report.Total.Screen);
        Assert.Equal(60, report.Total.Active);
        Assert.Equal(7140, report.Total.Idle);
        Assert.Equal(20, report.Total.InputUnknown);
        Assert.Equal(report.Total.Screen, report.Slots.Sum(s => s.Values.Screen));
        Assert.Equal(AppKey.Private, Assert.Single(report.Apps).Key);
        Assert.Equal(600, report.Total.Device.Total);
        Assert.Equal(26, report.Total.PerApp.Total);
        Assert.Equal(9, report.Total.Away.Total);
        Assert.Equal(17, report.Total.Background.Total);
    }

    [Fact]
    public void LocalDayRolloverDoesNotDoubleCountAtBoundary()
    {
        var day = new ReportPeriod(Day, 7, 4, LocalZone);
        Assert.Equal(day.Start, day.Previous().End);
        Assert.Equal(7, day.Slots.Count);
        Assert.Equal(Day, ReportPeriod.Today(DateTimeOffset.FromUnixTimeSeconds(day.End - 1), 4, LocalZone));
        Assert.Equal(Day.AddDays(1), ReportPeriod.Today(DateTimeOffset.FromUnixTimeSeconds(day.End), 4, LocalZone));
    }

    [Theory]
    [InlineData(3, 8, 23)]
    [InlineData(11, 1, 25)]
    public void DaylightSavingChangesUseActualHourCount(int month, int date, int hours)
    {
        var zone = TimeZoneInfo.FindSystemTimeZoneById("America/New_York");
        var period = new ReportPeriod(new(2026, month, date), 1, 0, zone);
        Assert.Equal(hours, period.Slots.Count);
        Assert.Equal(hours * 3600, period.End - period.Start);
        Assert.Equal(period.Start, period.Previous().End);
    }
}
