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

    [Fact]
    public void RemindersAreIndependentAndSurviveRestart()
    {
        var prefs = new Preferences { DailyMinutes = 1, DailyMegabytes = 1 };
        using (var store = new UsageStore(Database))
        {
            Assert.Equal((false, false), store.CheckReminders(_period, prefs));
            store.Save(new([new(_period.Start, _period.Start + 60, new(Presence.Idle, "player"))],
                [new(_period.Start, new(999999, 50000), new(60, 60, 5, 0))], []));
            Assert.Equal((true, false), store.CheckReminders(_period, prefs with { DailyMegabytes = 0 }));
        }

        using var restarted = new UsageStore(Database);
        Assert.Equal((false, true), restarted.CheckReminders(_period, prefs));
        Assert.Equal((false, false), restarted.CheckReminders(_period, prefs));
    }

    [Fact]
    public void ProxyTrafficIsStoredWithoutDoubleCountingEitherSource()
    {
        var buffer = new SampleBuffer();
        var now = _period.Start;
        var snapshot = new Sample(now, 0, new(Presence.Active, "browser"), [new(1, new(1, 1))], true);
        buffer.Observe(snapshot, [], 0, new());
        buffer.Observe(snapshot with { Second = now + 1, MonotonicMs = 1000, Adapters = [new(1, new(120, 50))] },
            [new(now, "browser", default, new(90, 10)), new(now, "proxy", new(100, 20))], 0, new());
        using var store = new UsageStore(Database);
        store.Save(buffer.Drain());
        var report = new UsageReport(_period, store.Read(_period), new());
        Assert.Equal(new Traffic(90, 10), report.Total.ViaProxy);
        Assert.Equal(120, report.Total.PerApp.Total);
        Assert.Equal(168, report.Total.Device.Total);
        Assert.Equal(100, report.Apps["browser"].ViaProxy.Total);
        Assert.Equal(0, report.Apps["browser"].PerApp.Total);
    }

    [Fact]
    public void VersionOneDataSurvivesUpgradeAndFutureVersionIsRejected()
    {
        // 模拟第一版数据库，已有的下载字节必须保留，代理列缺省为零。
        var options = new SqliteConnectionStringBuilder { DataSource = Database, Pooling = false }.ToString();
        using (var db = new SqliteConnection(options))
        {
            db.Open();
            using var cmd = db.CreateCommand();
            cmd.CommandText = """
                CREATE TABLE flow(at INTEGER, app TEXT, context INTEGER, rx INTEGER, tx INTEGER,
                    PRIMARY KEY(at,app,context));
                INSERT INTO flow VALUES(12, 'fixture', 0, 50, 20);
                PRAGMA user_version=1;
                """;
            cmd.ExecuteNonQuery();
        }

        using (new UsageStore(Database))
        { }
        using (var db = new SqliteConnection(options))
        {
            db.Open();
            using var cmd = db.CreateCommand();
            cmd.CommandText = "SELECT rx,tx,proxy_rx,proxy_tx FROM flow";
            using (var reader = cmd.ExecuteReader())
            {
                Assert.True(reader.Read());
                Assert.Equal(50, reader.GetInt64(0));
                Assert.Equal(20, reader.GetInt64(1));
                Assert.Equal(0, reader.GetInt64(2));
                Assert.Equal(0, reader.GetInt64(3));
            }

            cmd.CommandText = "PRAGMA user_version=99";
            cmd.ExecuteNonQuery();
        }

        Assert.Throws<InvalidDataException>(() => new UsageStore(Database));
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
