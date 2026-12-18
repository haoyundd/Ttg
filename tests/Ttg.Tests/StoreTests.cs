using Microsoft.Data.Sqlite;
using Ttg.Data;

namespace Ttg.Tests;

public sealed class StoreTests : IDisposable
{
    private readonly string _folder = Directory.CreateTempSubdirectory("Ttg.Tests-").FullName;
    private readonly ReportPeriod _period = new(new(2026, 10, 21), 1, 0, TimeZoneInfo.Utc);
    private string Database => Path.Combine(_folder, "统计;data.db");

    private Measurements Batch(long offset, long size = 10) => new(
        [new(_period.Start + offset, _period.Start + offset + 5, new(Presence.Active, "writer"))],
        [new(_period.Start, new(11, 20), new(5, 5, 5, 0))],
        [new(_period.Start, "writer", FlowContext.Foreground, new(2, size))]);

    [Fact]
    public void FirstRunDoesNotStartRecordingAndRulesRoundTrip()
    {
        using var store = new UsageStore(Database);
        Assert.False(store.LoadPreferences().Recording);
        var prefs = new Preferences { HasStarted = true, Paused = false, DayStart = 3 }
            .WithRule("writer", new("文档", "学习", true));
        store.SavePreferences(prefs);
        var result = store.LoadPreferences();
        Assert.True(result.Recording);
        Assert.Equal(3, result.DayStart);
        Assert.Equal(AppKey.Private, result.Mask("writer"));
        Assert.Throws<ArgumentException>(() => store.SavePreferences(prefs with { DayStart = 27 }));
        Assert.Equal(3, store.LoadPreferences().DayStart);
    }

    [Fact]
    public void ReopenMergesNeighboursSkipsGapsAndRejectsReplays()
    {
        using (var store = new UsageStore(Database))
        {
            store.Save(Batch(0));
            store.Save(Batch(5));
            store.Save(Batch(15));
            Assert.Throws<InvalidDataException>(() => store.Save(Batch(15)));
        }

        using var reopened = new UsageStore(Database);
        var result = reopened.Read(_period);
        Assert.Equal(2, result.Activities.Count);
        Assert.Equal(10, result.Activities[0].Seconds);
        Assert.Equal(_period.Start + 20, reopened.LastEnd());
        Assert.Equal(30, Assert.Single(result.Flows).Bytes.Sent);
        Assert.Equal(15, Assert.Single(result.Network).Coverage.Device);
        Assert.Empty(reopened.Read(_period.Previous()).Activities);
    }

    [Fact]
    public void ReadIncludesActivityThatStartedYesterday()
    {
        using var store = new UsageStore(Database);
        store.Save(Batch(-2));
        Assert.Single(store.Read(_period.Previous()).Activities);
        Assert.Equal(3, new UsageReport(_period, store.Read(_period), new()).Total.Screen);
    }

    [Fact]
    public void FailureInLastTableRollsBackWholeBatchAndCanBeRetried()
    {
        using var store = new UsageStore(Database);
        Assert.Throws<SqliteException>(() => store.Save(Batch(0, -1)));
        Assert.Equal(0, store.LastEnd());
        Assert.Empty(store.Read(_period).Network);
        store.Save(Batch(0));
        Assert.Equal(11, Assert.Single(store.Read(_period).Network).Device.Received);
    }

    [Fact]
    public void BackupIsSelfContainedAndClearLeavesPreferencesIntact()
    {
        using var store = new UsageStore(Database);
        store.SavePreferences(new() { IdleMinutes = 15 });
        store.Save(Batch(0));
        var copy = Path.Combine(_folder, "备份.db");
        store.Backup(copy);
        Assert.Throws<IOException>(() => store.Backup(Database));
        Assert.Throws<IOException>(() => store.Backup(copy));
        store.ClearHistory();
        Assert.Empty(store.Read(_period).Flows);
        Assert.Empty(store.Read(_period).Network);
        Assert.Equal(0, store.LastEnd());
        Assert.Equal(15, store.LoadPreferences().IdleMinutes);
        using var backup = new UsageStore(copy);
        Assert.Single(backup.Read(_period).Flows);
        Assert.Equal(_period.Start + 5, backup.LastEnd());
    }

    public void Dispose()
    {
        // 临时目录由当前测试创建，只移除本次 SQLite 测试文件。
        foreach (var path in Directory.EnumerateFiles(_folder))
        {
            File.Delete(path);
        }

        Directory.Delete(_folder);
    }
}
