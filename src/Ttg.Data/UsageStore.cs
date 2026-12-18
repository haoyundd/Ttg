using System.Text.Json;
using Microsoft.Data.Sqlite;
using Ttg.Core;

namespace Ttg.Data;

/// <summary>
/// 一个用户一个本地库。串行化短事务；查询只在读取时持锁，统计、绘制放在锁外。
/// </summary>
public sealed class UsageStore : IDisposable
{
    private const int SchemaVersion = 2;
    private readonly Lock _gate = new();
    private readonly SqliteConnection _db;

    public UsageStore(string path)
    {
        _db = Open(path);
        try
        {
            Initialize();
        }
        catch
        {
            _db.Dispose();
            throw;
        }
    }

    private static SqliteConnection Open(string path)
    {
        var connection = new SqliteConnection(new SqliteConnectionStringBuilder
        {
            DataSource = path,
            Pooling = false,
            DefaultTimeout = 5
        }.ToString());
        connection.Open();
        return connection;
    }

    /// <summary>先检查版本再写入，拒绝让旧客户端修改未来版本的统计库。</summary>
    private void Initialize()
    {
        using var cmd = _db.CreateCommand();
        cmd.CommandText = "PRAGMA user_version";
        var version = (long)cmd.ExecuteScalar()!;
        if (version > SchemaVersion)
        {
            throw new InvalidDataException("数据文件来自更新的 Ttg，请升级程序。");
        }

        cmd.CommandText = "PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA secure_delete=ON;";
        cmd.ExecuteNonQuery();
        if (version == SchemaVersion)
        {
            return;
        }

        using var tx = _db.BeginTransaction();
        cmd.Transaction = tx;
        if (version == 0)
        {
            cmd.CommandText = """
            CREATE TABLE activity(
              start INTEGER PRIMARY KEY, end INTEGER NOT NULL CHECK(end>start),
              state INTEGER NOT NULL, app TEXT NOT NULL
            ) STRICT;
            CREATE INDEX activity_end ON activity(end);
            CREATE TABLE network(
              at INTEGER PRIMARY KEY, rx INTEGER NOT NULL CHECK(rx>=0), tx INTEGER NOT NULL CHECK(tx>=0),
              observed INTEGER NOT NULL, device INTEGER NOT NULL, perapp INTEGER NOT NULL, lost INTEGER NOT NULL
            ) STRICT;
            CREATE TABLE flow(
              at INTEGER NOT NULL, app TEXT NOT NULL, context INTEGER NOT NULL,
              rx INTEGER NOT NULL CHECK(rx>=0), tx INTEGER NOT NULL CHECK(tx>=0),
              PRIMARY KEY(at, app, context)
            ) STRICT, WITHOUT ROWID;
            CREATE TABLE preferences(id INTEGER PRIMARY KEY CHECK(id=1), json TEXT NOT NULL) STRICT;
            """;
            cmd.ExecuteNonQuery();
        }

        cmd.CommandText = """
            ALTER TABLE flow ADD COLUMN proxy_rx INTEGER NOT NULL DEFAULT 0 CHECK(proxy_rx>=0);
            ALTER TABLE flow ADD COLUMN proxy_tx INTEGER NOT NULL DEFAULT 0 CHECK(proxy_tx>=0);
            CREATE TABLE reminders(day INTEGER NOT NULL, kind INTEGER NOT NULL, PRIMARY KEY(day, kind)) STRICT;
            PRAGMA user_version=2;
            """;
        cmd.ExecuteNonQuery();
        tx.Commit();
    }

    public Preferences LoadPreferences()
    {
        lock (_gate)
        {
            using var command = _db.CreateCommand();
            command.CommandText = "SELECT json FROM preferences WHERE id=1";
            if (command.ExecuteScalar() is not string json)
            {
                return new();
            }

            var value = JsonSerializer.Deserialize<Preferences>(json);
            if (value == null || !value.IsValid())
            {
                throw new InvalidDataException("统计设置损坏，已停止采集以保护隐私。");
            }

            return value;
        }
    }

    public void SavePreferences(Preferences settings)
    {
        if (!settings.IsValid())
        {
            throw new ArgumentException("设置超出有效范围。", nameof(settings));
        }

        lock (_gate)
        {
            using var command = _db.CreateCommand();
            command.CommandText = "INSERT INTO preferences VALUES(1, $json) ON CONFLICT(id) DO UPDATE SET json=excluded.json";
            command.Parameters.AddWithValue("$json", JsonSerializer.Serialize(settings));
            command.ExecuteNonQuery();
        }
    }

    public long LastEnd()
    {
        lock (_gate)
        {
            using var command = _db.CreateCommand();
            command.CommandText = "SELECT coalesce(max(end),0) FROM activity";
            return (long)command.ExecuteScalar()!;
        }
    }

    /// <summary>前台片段、设备计数、分应用计数同一笔提交。重复区间会在累计字节前被拒绝。</summary>
    public void Save(Measurements data)
    {
        if (data.Activities.Count + data.Network.Count + data.Flows.Count == 0)
        {
            return;
        }

        lock (_gate)
        {
            using var tx = _db.BeginTransaction();
            WriteActivity(tx, data.Activities);
            using var traffic = Command(tx, """
                INSERT INTO network VALUES($at,$rx,$tx,$observed,$device,$perapp,$lost)
                ON CONFLICT(at) DO UPDATE SET rx=rx+excluded.rx, tx=tx+excluded.tx,
                observed=observed+excluded.observed, device=device+excluded.device,
                perapp=perapp+excluded.perapp, lost=lost+excluded.lost
                """, "$at", "$rx", "$tx", "$observed", "$device", "$perapp", "$lost");
            foreach (var minute in data.Network)
            {
                var coverage = minute.Coverage;
                Execute(traffic, minute.At, minute.Device.Received, minute.Device.Sent,
                    coverage.Observed, coverage.Device, coverage.PerApp, coverage.LostEvents);
            }

            using var flow = Command(tx, """
                INSERT INTO flow VALUES($at,$app,$context,$rx,$tx,$proxyRx,$proxyTx)
                ON CONFLICT(at,app,context) DO UPDATE SET rx=rx+excluded.rx, tx=tx+excluded.tx,
                    proxy_rx=proxy_rx+excluded.proxy_rx, proxy_tx=proxy_tx+excluded.proxy_tx
                """, "$at", "$app", "$context", "$rx", "$tx", "$proxyRx", "$proxyTx");
            foreach (var row in data.Flows)
            {
                Execute(flow, row.At, row.App, (int)row.Context, row.Bytes.Received, row.Bytes.Sent, row.ViaProxy.Received, row.ViaProxy.Sent);
            }

            tx.Commit();
        }
    }

    // 只合并完全相邻且状态相同的记录，绝不跨暂停、休眠或进程切换填空。
    private void WriteActivity(SqliteTransaction tx, IReadOnlyList<Activity> rows)
    {
        using var last = Command(tx, "SELECT start,end,state,app FROM activity ORDER BY start DESC LIMIT 1");
        Activity? tail = null;
        using (var reader = last.ExecuteReader())
        {
            if (reader.Read())
            {
                tail = ReadActivity(reader);
            }
        }

        using var append = Command(tx, "INSERT INTO activity VALUES($start,$end,$state,$app)",
            "$start", "$end", "$state", "$app");
        using var extend = Command(tx, "UPDATE activity SET end=$end WHERE start=$start", "$end", "$start");
        foreach (var row in rows)
        {
            if (tail.HasValue && row.Start < tail.Value.End)
            {
                throw new InvalidDataException("时间段与已有记录重叠，请核对系统时间。");
            }

            if (tail.HasValue && row.Start == tail.Value.End && row.Window == tail.Value.Window)
            {
                Execute(extend, row.End, tail.Value.Start);
                tail = tail.Value with { End = row.End };
            }
            else
            {
                Execute(append, row.Start, row.End, (int)row.Window.State, row.Window.App);
                tail = row;
            }
        }
    }

    private static Activity ReadActivity(SqliteDataReader reader) => new(reader.GetInt64(0), reader.GetInt64(1),
        new((Presence)reader.GetInt32(2), reader.GetString(3)));

    public Measurements Read(ReportPeriod period)
    {
        var activities = new List<Activity>();
        var network = new List<NetworkMinute>();
        var flows = new List<AppTraffic>();
        lock (_gate)
        {
            // 片段有序且互不重叠。定位前一个跨界片段，避免读取整个历史。
            Query("""
                SELECT start,end,state,app FROM activity
                WHERE start>=coalesce((SELECT max(start) FROM activity WHERE start<$from),$from)
                AND start<$to AND end>$from ORDER BY start
                """, period, r => activities.Add(ReadActivity(r)));
            Query("SELECT at,rx,tx,observed,device,perapp,lost FROM network WHERE at>=$from AND at<$to ORDER BY at",
                period, r => network.Add(new(r.GetInt64(0), new(r.GetInt64(1), r.GetInt64(2)),
                    new(r.GetInt64(3), r.GetInt64(4), r.GetInt64(5), r.GetInt64(6)))));
            Query("SELECT at,app,context,rx,tx,proxy_rx,proxy_tx FROM flow WHERE at>=$from AND at<$to ORDER BY at",
                period, r => flows.Add(new(r.GetInt64(0), r.GetString(1),
                    (FlowContext)r.GetInt32(2), new(r.GetInt64(3), r.GetInt64(4)), new(r.GetInt64(5), r.GetInt64(6)))));
        }

        return new(activities, network, flows);
    }

    private void Query(string sql, ReportPeriod period, Action<SqliteDataReader> consume)
    {
        using var cmd = _db.CreateCommand();
        cmd.CommandText = sql;
        cmd.Parameters.AddWithValue("$from", period.Start);
        cmd.Parameters.AddWithValue("$to", period.End);
        using var reader = cmd.ExecuteReader();
        while (reader.Read())
        {
            consume(reader);
        }
    }

    private SqliteCommand Command(SqliteTransaction tx, string sql, params string[] names)
    {
        var command = _db.CreateCommand();
        command.Transaction = tx;
        command.CommandText = sql;
        foreach (var name in names)
        {
            command.Parameters.AddWithValue(name, DBNull.Value);
        }

        return command;
    }

    private static void Execute(SqliteCommand command, params object[] values)
    {
        for (var i = 0; i < values.Length; i++)
        {
            command.Parameters[i].Value = values[i];
        }

        command.ExecuteNonQuery();
    }

    /// <summary>在线备份连同 WAL 中已提交的页。只允许新文件，防止覆盖原库或旧备份。</summary>
    public void Backup(string destination)
    {
        lock (_gate)
        {
            using (new FileStream(destination, FileMode.CreateNew, FileAccess.Write, FileShare.None))
            { }
            using var copy = Open(destination);
            _db.BackupDatabase(copy);
        }
    }

    /// <summary>清除历史保留用户设置；调用方必须先停止采集并确认。</summary>
    public void ClearHistory()
    {
        lock (_gate)
        {
            using (var tx = _db.BeginTransaction())
            {
                using var delete = Command(tx, "DELETE FROM activity; DELETE FROM network; DELETE FROM flow; DELETE FROM reminders;");
                delete.ExecuteNonQuery();
                tx.Commit();
            }

            using var checkpoint = _db.CreateCommand();
            checkpoint.CommandText = "PRAGMA wal_checkpoint(TRUNCATE)";
            checkpoint.ExecuteNonQuery();
        }
    }

    /// <summary>首次越过当天阈值才返回通知。按统计日去重，重启后不再打扰。</summary>
    public (bool Screen, bool Traffic) CheckReminders(ReportPeriod day, Preferences prefs)
    {
        if (day.Days != 1)
        {
            throw new ArgumentException("提醒只按单个统计日计算。", nameof(day));
        }

        lock (_gate)
        {
            using var tx = _db.BeginTransaction();
            using var totals = Command(tx, """
                SELECT coalesce((SELECT sum(min(end,$to)-max(start,$from)) FROM activity
                WHERE end>$from AND start<$to AND state IN (1,2,3)),0),
                coalesce((SELECT sum(rx+tx) FROM network WHERE at>=$from AND at<$to),0)
                """, "$from", "$to");
            totals.Parameters[0].Value = day.Start;
            totals.Parameters[1].Value = day.End;
            long screen;
            long traffic;
            using (var data = totals.ExecuteReader())
            {
                data.Read();
                screen = data.GetInt64(0);
                traffic = data.GetInt64(1);
            }

            using var mark = Command(tx, "INSERT OR IGNORE INTO reminders VALUES($day,$kind)", "$day", "$kind");
            mark.Parameters[0].Value = day.LastDay.DayNumber;
            mark.Parameters[1].Value = 1;
            var alertTime = prefs.DailyMinutes > 0 && screen >= prefs.DailyMinutes * 60L && mark.ExecuteNonQuery() == 1;
            mark.Parameters[1].Value = 2;
            var alertBytes = prefs.DailyMegabytes > 0 && traffic >= prefs.DailyMegabytes * 1048576L && mark.ExecuteNonQuery() == 1;
            tx.Commit();
            return (alertTime, alertBytes);
        }
    }

    public void Dispose()
    {
        lock (_gate)
        {
            _db.Dispose();
        }
    }
}
