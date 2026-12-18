namespace Ttg.Tests;

public sealed class SamplingTests
{
    private readonly Preferences _settings = new();
    private readonly SampleBuffer _buffer = new();

    private static Sample Point(long t, long down = 0, long up = 0, bool live = false) =>
        new(t, t * 1000, new(Presence.Active, "player"), [new(12, new(down, up))], live);

    [Theory]
    [InlineData(true, 299, Presence.Active)]
    [InlineData(true, 300, Presence.Idle)]
    [InlineData(true, 6100, Presence.Idle)]
    [InlineData(true, null, Presence.InputUnknown)]
    [InlineData(false, 0, Presence.LockedOrOff)]
    [InlineData(null, 0, Presence.DisplayUnknown)]
    public void ObservationsSplitViewingFromRecentInput(bool? unlocked, int? idle, Presence expected)
    {
        var window = Observation.Create(unlocked, idle is null ? null : TimeSpan.FromSeconds(idle.Value), 5, "player");
        Assert.Equal(expected, window.State);
        Assert.Equal(unlocked == true ? "player" : "", window.App);
    }

    [Fact]
    public void NetworkDeltaRejectsCounterResetAndNewOrRemovedAdapters()
    {
        AdapterReading[] before = [new(5, new(1, 2)), new(6, new(99, 888)), new(2, new(50, 69))];
        AdapterReading[] after = [new(7, new(99999, 0)), new(2, new(45, 130)), new(5, new(6, 8))];
        Assert.Equal(new Traffic(5, 6), SampleBuffer.Difference(before, after));
        Assert.Null(SampleBuffer.Difference(before, []));
        Assert.Null(SampleBuffer.Difference(before, [after[1]]));
        Assert.Equal(new Traffic(), SampleBuffer.Difference(before, before));
    }

    [Fact]
    public void SplittingAtMinuteBoundaryKeepsEveryByteAndPreservesBaselineAfterDrain()
    {
        _buffer.Observe(Point(119, 100, 42), [], 0, _settings);
        _buffer.Observe(Point(122, 107, 50), [], 0, _settings);
        var result = _buffer.Drain();
        Assert.Equal(3, Assert.Single(result.Activities).Seconds);
        Assert.Equal(2, result.Network.Count);
        Assert.Equal(7, result.Network.Sum(n => n.Device.Received));
        Assert.Equal(8, result.Network.Sum(n => n.Device.Sent));
        Assert.Equal(1, result.Network[0].Coverage.Device);
        Assert.Equal(0, result.Network[1].Coverage.PerApp);
        _buffer.Observe(Point(123, 109, 50), [], 0, _settings);
        Assert.Equal(2, Assert.Single(_buffer.Drain().Network).Device.Received);
    }

    [Fact]
    public void SameSecondJitterTracksChangedForegroundWithoutResettingByteTotals()
    {
        _buffer.Observe(Point(900, 10, 10, true), [], 0, _settings);
        var next = Point(900, 12, 13, true) with
        {
            MonotonicMs = 900070,
            Window = new(Presence.Active, "browser")
        };
        _buffer.Observe(next, [new(900, "browser", new(1, 2))], 0, _settings);
        _buffer.Observe(Point(901, 18, 20, true), [], 0, _settings);
        var result = _buffer.Drain();
        Assert.Equal(new Traffic(8, 10), Assert.Single(result.Network).Device);
        Assert.Equal("browser", Assert.Single(result.Activities).Window.App);
        Assert.Equal(FlowContext.Foreground, Assert.Single(result.Flows).Context);
    }

    [Fact]
    public void SleepingClockAdjustmentsAndPausesNeverBackfill()
    {
        _buffer.Observe(Point(120), [], 0, _settings);
        _buffer.Observe(Point(2000, 1111), [], 0, _settings);
        _buffer.Observe(Point(300), [], 0, _settings);
        _buffer.Observe(Point(301) with { MonotonicMs = 5000000 }, [], 0, _settings);
        _buffer.Disconnect();
        _buffer.Observe(Point(302), [], 0, _settings);
        Assert.Empty(_buffer.Drain().Activities);
        _buffer.Observe(Point(303), [], 0, _settings);
        Assert.Equal(1, Assert.Single(_buffer.Drain().Activities).Seconds);
    }

    [Fact]
    public void DelayedEtwIsJoinedToOriginalWindowAndHiddenBeforePersistence()
    {
        var prefs = _settings.WithRule("player", new(Hidden: true));
        _buffer.Observe(Point(181, live: true), [], 0, prefs);
        var other = Point(182, live: true) with { Window = new(Presence.Idle, "reader") };
        _buffer.Observe(other, [], 0, prefs);
        _buffer.Observe(Point(183, live: true),
        [
            new(180, "bad", new(50, 0)),
            new(181, "player", new(1, 1)),
            new(181, "cloud", new(1, 4)),
            new(182, "cloud", new(12, 3))
        ], 2, prefs);
        var result = _buffer.Drain();
        Assert.Equal(AppKey.Private, result.Activities[0].Window.App);
        Assert.Equal(3, result.Flows.Count);
        Assert.Contains(result.Flows, f => f.Context == FlowContext.Foreground && f.App == AppKey.Private);
        Assert.Contains(result.Flows, f => f.Context == FlowContext.Background && f.Bytes.Sent == 4);
        Assert.Contains(result.Flows, f => f.Context == FlowContext.Away && f.Bytes.Sent == 3);
        Assert.Equal(new Coverage(2, 2, 2, 2), Assert.Single(result.Network).Coverage);
    }

    [Theory]
    [InlineData("Code.EXE", "code")]
    [InlineData("浏览器", "浏览器")]
    [InlineData("C:\\a.exe", AppKey.Unknown)]
    [InlineData("", AppKey.Unknown)]
    [InlineData("a\nb", AppKey.Unknown)]
    public void KeysHaveNoPathOrControlCharacters(string raw, string expected) =>
        Assert.Equal(expected, AppKey.Normalize(raw));
}
