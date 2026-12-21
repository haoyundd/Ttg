use chrono::NaiveDate;
use rusqlite::Connection;
use tempfile::{TempDir, tempdir};
use ttg_core::*;
use ttg_storage::*;

fn date(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 5, day).unwrap()
}
fn period() -> Period {
    Period::new(date(1), date(1), 0).unwrap()
}
fn setup() -> (TempDir, Store) {
    let dir = tempdir().unwrap();
    let store = Store::open(&dir.path().join("current.db")).unwrap();
    (dir, store)
}
fn data() -> Batch {
    let at = period().span.start;
    let mut data = Batch::default();
    data.activities.push(Activity {
        start: at,
        end: at + 300,
        window: Window {
            state: Presence::Active,
            app: "demo".into(),
        },
    });
    data.minutes.insert(
        at,
        Minute {
            bytes: Bytes {
                rx: 1048576,
                tx: 100,
            },
            observed: 60,
            device: 60,
            perapp: 60,
            lost: 0,
        },
    );
    data.flows.insert(
        (at, "demo".into(), Context::Foreground),
        Channels {
            direct: Bytes { rx: 700, tx: 200 },
            proxy: Bytes { rx: 1048576, tx: 3 },
        },
    );
    data
}
fn current(store: &Store) -> Report {
    store
        .report(
            &period(),
            &store.settings().unwrap(),
            &Batch::default(),
            None,
            true,
        )
        .unwrap()
}
fn legacy(dir: &TempDir, v: u8) -> Connection {
    let db = Connection::open(dir.path().join("old.db")).unwrap();
    db.execute_batch(&format!(r#"PRAGMA journal_mode=WAL;
    CREATE TABLE activity(start,end,state,app);
    CREATE TABLE network(at,rx,tx,observed,device,perapp,lost);
    CREATE TABLE flow(at,app,context,rx,tx);
    CREATE TABLE preferences(id,json);
    INSERT INTO preferences VALUES(1,'{{"HasStarted":true,"Paused":false,"autoUpdates":true,"IdleMinutes":8,"Rules":{{"demo":{{"Label":"演示","Category":"学习","Hidden":false}}}}}}');
    INSERT INTO activity VALUES({0},{1},1,'demo');
    INSERT INTO network VALUES({0},123,15,60,60,60,0);
    INSERT INTO flow VALUES({0},'demo',0,34,12);
    PRAGMA user_version={v};"#,period().span.start,period().span.start+124)).unwrap();
    if v >= 2 {
        db.execute_batch("ALTER TABLE flow ADD COLUMN proxy_rx INTEGER DEFAULT 75; ALTER TABLE flow ADD COLUMN proxy_tx INTEGER DEFAULT 2;CREATE TABLE reminders(day,kind);").unwrap();
    }
    db
}

#[test]
fn defaults_are_private() {
    let (_d, s) = setup();
    let p = s.settings().unwrap();
    assert!(!p.recording());
    assert!(s.can_import().unwrap());
}
#[test]
fn remember_pause_and_alias() {
    let (d, mut s) = setup();
    let mut p = Settings {
        started: true,
        paused: true,
        ..Settings::default()
    };
    p.rules.insert(
        "demo".into(),
        Rule {
            label: "演示".into(),
            ..Rule::default()
        },
    );
    s.save_settings(&p).unwrap();
    drop(s);
    assert_eq!(
        Store::open(&d.path().join("current.db"))
            .unwrap()
            .settings()
            .unwrap(),
        p
    );
}
#[test]
fn measured_device_and_proxy_remain_distinct() {
    let (_d, mut s) = setup();
    s.write(&data()).unwrap();
    let r = current(&s);
    assert_eq!(r.total.traffic.direct.rx, 700);
    assert_eq!(r.total.net.bytes.tx, 100);
    assert_eq!(r.total.traffic.proxy.tx, 3);
}
/// 跨越旧的 4096 行读取边界，逐项核对遮盖、两种计量通道、应用筛选和同分钟待提交数据。
#[test]
fn streaming_report_preserves_channels_and_pending_minutes() {
    let (_dir, mut store) = setup();
    let day = period();
    let mut prefs = Settings::default();
    prefs.rules.insert(
        "b".into(),
        Rule {
            hidden: true,
            ..Rule::default()
        },
    );
    let mut batch = Batch::default();
    for i in 0..1200 {
        let at = day.span.start + i * 60;
        batch.minutes.insert(
            at,
            Minute {
                observed: 50,
                device: 50,
                perapp: 49,
                bytes: Bytes { rx: 10, tx: 5 },
                ..Default::default()
            },
        );
        for key in ["a", "b", PRIVATE, UNKNOWN] {
            batch.flows.insert(
                (at, key.into(), Context::Background),
                Channels {
                    direct: Bytes { rx: 3, tx: 4 },
                    proxy: Bytes { rx: 2, tx: 6 },
                },
            );
        }
    }
    store.write(&batch).unwrap();
    let mut pending = Batch::default();
    let at = day.span.start + 1199 * 60;
    pending.minutes.insert(
        at,
        Minute {
            observed: 4,
            device: 4,
            perapp: 4,
            bytes: Bytes { rx: 12, tx: 34 },
            ..Default::default()
        },
    );
    for second in [at, day.span.end, day.span.start - 60] {
        pending.flows.insert(
            (second, "a".into(), Context::Foreground),
            Channels {
                direct: Bytes { rx: 17, tx: 18 },
                proxy: Bytes { rx: 19, tx: 20 },
            },
        );
    }
    let r = store
        .report(&day, &prefs, &pending, Some("a"), false)
        .unwrap();
    assert_eq!(r.apps.len(), 3);
    assert!(!r.apps.contains_key("b"));
    assert_eq!(r.apps[PRIVATE].traffic.proxy.tx, 1200 * 2 * 6);
    assert_eq!(r.apps[UNKNOWN].traffic.direct.rx, 1200 * 3);
    assert_eq!(r.total.net.perapp, 1200 * 49 + 4);
    assert_eq!(r.total.net.bytes.rx, 1200 * 10 + 12);
    assert_eq!(r.total.traffic.direct.rx, 1200 * 4 * 3 + 17);
    assert_eq!(r.slots[19].values.traffic.proxy.tx, 60 * 6 + 20);
    assert_eq!(r.slots[19].values.contexts[0].direct.tx, 18);
    assert_eq!(r.slots[19].values.contexts[1].direct.tx, 60 * 4);
}

#[test]
fn rejects_replayed_batch() {
    let (_d, mut s) = setup();
    s.write(&data()).unwrap();
    assert!(s.write(&data()).is_err());
    assert_eq!(current(&s).total.screen, 300);
}
#[test]
fn rollback_on_last_insert_failure() {
    let (_d, mut s) = setup();
    let mut b = data();
    b.flows.values_mut().next().unwrap().direct.rx = -1;
    assert!(s.write(&b).is_err());
    assert_eq!(current(&s).total.screen, 0);
    s.write(&data()).unwrap();
    assert_eq!(current(&s).total.screen, 300);
}
#[test]
fn adjacent_merge_respects_gaps() {
    let (_d, mut s) = setup();
    let mut b = data();
    s.write(&b).unwrap();
    b.minutes.clear();
    b.flows.clear();
    b.activities[0].start += 300;
    b.activities[0].end += 300;
    s.write(&b).unwrap();
    b.activities[0].start += 301;
    b.activities[0].end += 301;
    s.write(&b).unwrap();
    assert_eq!(current(&s).timeline.len(), 2);
}
#[test]
fn cross_midnight_is_clipped() {
    let (_d, mut s) = setup();
    let mut b = data();
    b.activities[0].start -= 90;
    s.write(&b).unwrap();
    assert_eq!(current(&s).total.screen, 300);
}
#[test]
fn hidden_application_anonymized_on_disk_and_in_csv() {
    let (d, mut s) = setup();
    let mut b = data();
    b.flows.insert(
        (period().span.start, PRIVATE.into(), Context::Foreground),
        Channels {
            direct: Bytes { rx: 40, tx: 2 },
            proxy: Bytes::default(),
        },
    );
    s.write(&b).unwrap();
    let mut p = Settings::default();
    p.rules.insert(
        "demo".into(),
        Rule {
            hidden: true,
            ..Rule::default()
        },
    );
    s.save_settings(&p).unwrap();
    let r = current(&s);
    assert_eq!(r.apps[PRIVATE].traffic.direct.rx, 740);
    assert!(!export(&r, &p).contains("demo"));
    let db = Connection::open(d.path().join("current.db")).unwrap();
    for table in ["activity", "flow"] {
        assert_eq!(
            db.query_row(
                &format!("SELECT count(*) FROM {table} WHERE app='demo'"),
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            0
        );
    }
}
#[test]
fn backup_does_not_overwrite_and_survives_clear() {
    let (d, mut s) = setup();
    s.write(&data()).unwrap();
    let p = Settings {
        idle_minutes: 11,
        ..Settings::default()
    };
    s.save_settings(&p).unwrap();
    let path = d.path().join("backup.db");
    s.backup(&path).unwrap();
    assert!(s.backup(&path).is_err());
    s.clear().unwrap();
    assert_eq!(s.settings().unwrap(), p);
    assert_eq!(current(&s).total.screen, 0);
    assert_eq!(current(&Store::open(&path).unwrap()).total.screen, 300);
}
#[test]
fn import_v1_no_proxy() {
    let (d, mut s) = setup();
    let _old = legacy(&d, 1);
    let p = s.import(&d.path().join("old.db")).unwrap();
    assert_eq!(p.auto_updates, None);
    assert_eq!(p.idle_minutes, 8);
    assert_eq!(p.rules["demo"].label, "演示");
    assert!(!p.started);
    assert_eq!(current(&s).total.traffic.proxy.rx, 0);
}
#[test]
fn import_wal_snapshot_preserves_source() {
    let (d, mut s) = setup();
    let old = legacy(&d, 2);
    old.execute("UPDATE flow SET proxy_rx=500", []).unwrap();
    let path = d.path().join("old.db");
    s.import(&path).unwrap();
    let r = current(&s);
    assert_eq!(r.total.traffic.proxy.rx, 500);
    assert_eq!(r.total.screen, 124);
    assert!(s.import(&path).is_err());
    assert_eq!(
        old.query_row("PRAGMA user_version", [], |r| r.get::<_, u8>(0))
            .unwrap(),
        2
    );
}
#[test]
fn reject_future_schema() {
    let (d, mut s) = setup();
    let _old = legacy(&d, 9);
    let path = d.path().join("old.db");
    assert!(s.import(&path).is_err());
    assert!(Store::open(&path).is_err());
    assert!(s.can_import().unwrap());
}
#[test]
fn malformed_old_flow_rolls_back() {
    let (d, mut s) = setup();
    let old = legacy(&d, 2);
    old.execute("UPDATE flow SET tx=-4", []).unwrap();
    assert!(s.import(&d.path().join("old.db")).is_err());
    assert_eq!(current(&s).total.screen, 0);
    assert!(s.can_import().unwrap());
}
#[test]
fn alerts_once_and_after_restart() {
    let (d, mut s) = setup();
    let p = Settings {
        daily_mib: 1,
        monthly_mib: 1,
        daily_minutes: 4,
        ..Settings::default()
    };
    s.write(&data()).unwrap();
    let rows = s.budgets(date(1), &p).unwrap();
    assert_eq!(s.reminders(&rows, &p).unwrap().len(), 3);
    drop(s);
    let mut s = Store::open(&d.path().join("current.db")).unwrap();
    assert!(s.reminders(&rows, &p).unwrap().is_empty());
}
#[test]
fn app_quota_tracks_only_selected_channel() {
    let (_d, mut s) = setup();
    s.write(&data()).unwrap();
    let mut p = Settings::default();
    p.rules.insert(
        "demo".into(),
        Rule {
            daily_mib: 1,
            proxy: true,
            ..Rule::default()
        },
    );
    assert_eq!(s.budgets(date(1), &p).unwrap()[0].used, 1048579);
    p.rules.get_mut("demo").unwrap().proxy = false;
    assert_eq!(s.budgets(date(1), &p).unwrap()[0].used, 900);
}
#[test]
fn day_and_month_reset_separately() {
    let (_d, mut s) = setup();
    s.write(&data()).unwrap();
    let p = Settings {
        daily_mib: 1,
        monthly_mib: 1,
        ..Settings::default()
    };
    let d2 = s.budgets(date(2), &p).unwrap();
    assert_eq!(d2[0].used, 0);
    assert_eq!(d2[1].used, 1048676);
    assert_eq!(
        s.budgets(NaiveDate::from_ymd_opt(2026, 6, 1).unwrap(), &p)
            .unwrap()[1]
            .used,
        0
    );
}
#[test]
fn thresholds_are_independent() {
    let (_d, mut s) = setup();
    let p = Settings::default();
    let mut b = [Budget {
        app: "".into(),
        channel: "device".into(),
        period: "2026-04".into(),
        used: 79,
        limit: 100,
        available: true,
    }];
    for (n, expected) in [(79, 0), (80, 1), (90, 0), (100, 1), (105, 0)] {
        b[0].used = n;
        assert_eq!(s.reminders(&b, &p).unwrap().len(), expected);
    }
}

/// 固定快照时仍在内存的批次即使随后写入，在这份报表里也要恰好出现一次。
#[test]
fn pending_write_does_not_double_count_on_reader() {
    let (_dir, mut writer) = setup();
    let pending = data();
    let reader = writer.reader().unwrap();
    writer.write(&pending).unwrap();
    let report = reader
        .report(&period(), &reader.settings().unwrap(), &pending, None, true)
        .unwrap();
    assert_eq!(current(&reader).total.screen, 0);
    assert_eq!(report.total.screen, 300);
    assert_eq!(report.total.net.bytes.rx, 1048576);
    assert_eq!(current(&writer).total.screen, 300);
}

/// 复制期间发生的更新应该只出现在下一次备份。
#[test]
fn backup_is_pinned_before_later_commit() {
    let (dir, mut writer) = setup();
    writer.write(&data()).unwrap();
    let locked = writer.reader().unwrap();
    let mut batch = data();
    batch.activities[0].start += 300;
    batch.activities[0].end += 300;
    batch.minutes.clear();
    batch.flows.clear();
    writer.write(&batch).unwrap();
    let path = dir.path().join("stable.db");
    locked.backup(&path).unwrap();
    drop(locked);
    let backup = Store::open(&path).unwrap();
    assert_eq!(current(&backup).total.screen, 300);
    assert_eq!(current(&writer).total.screen, 600);
}

/// 用确定性样本加速回放整日，覆盖跨小时、空闲阅读、延迟事件和上千次事务。
#[test]
fn replay_entire_day_then_reopen() {
    let (dir, mut writer) = setup();
    let span = period().span;
    let seconds = span.end - span.start;
    let mut sampler = Sampler::default();
    let prefs = Settings::default();
    let mut active = 0;
    for n in 0..=seconds {
        let clock = span.start + n;
        let focus = if n / 300 % 2 == 0 { "editor" } else { "player" };
        let idle = n % 1200 >= 900;
        if !idle && n < seconds {
            active += 1;
        }
        let source = Sample {
            at: clock,
            tick: n * 1000,
            live: true,
            adapters: Adapters::from([(
                1,
                Bytes {
                    rx: n * 11,
                    tx: n * 7,
                },
            )]),
            window: Window::new(
                Some(true),
                Some(if idle { 360_000 } else { 0 }),
                5,
                focus.into(),
            ),
        };
        let event = Flow {
            at: clock - 1,
            app: "editor".into(),
            bytes: Channels {
                direct: Bytes { rx: 11, tx: 7 },
                proxy: Bytes { rx: 5, tx: 2 },
            },
        };
        sampler.observe(source, vec![event], 0, &prefs);
        if n % 60 == 0 || n == seconds {
            writer.write(&sampler.pending).unwrap();
            sampler.pending = Batch::default();
        }
    }
    drop(writer);
    let path = dir.path().join("current.db");
    let size = path.metadata().unwrap().len();
    let db = Store::open(&path).unwrap();
    let r = current(&db);
    println!(
        "replay: seconds={seconds}, file_bytes={size}, activities={}",
        r.timeline.len()
    );
    assert_eq!(r.total.screen, seconds);
    assert_eq!(r.total.active, active);
    assert_eq!(r.total.idle, seconds - active);
    assert_eq!(r.total.net.observed, seconds);
    assert_eq!(r.total.net.device, seconds);
    assert_eq!(r.total.net.perapp, seconds);
    assert_eq!(r.total.net.bytes.total(), seconds * 18);
    assert_eq!(r.total.traffic.direct, r.total.net.bytes);
    assert_eq!(r.total.traffic.proxy.total(), seconds * 7);
    assert_eq!(r.total.contexts[2].direct.total(), (seconds - active) * 18);
    assert_eq!(
        r.slots.iter().map(|s| s.values.screen).sum::<i64>(),
        seconds
    );
    assert!(size < 5 * 1024 * 1024);
}

#[test]
fn csv_separates_device_application_and_proxy_columns() {
    let (_d, mut store) = setup();
    store.write(&data()).unwrap();
    let csv = export(&current(&store), &Settings::default());
    let rows: Vec<Vec<&str>> = csv.lines().map(|row| row.split(',').collect()).collect();
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|row| row.len() == 27));
    assert_eq!(rows[1][2], "整机");
    assert_eq!(&rows[1][9..15], &["1048576", "100", "60", "60", "60", "0"]);
    assert!(rows[1][15..].iter().all(|cell| cell.is_empty()));
    assert_eq!(rows[2][2], "应用");
    assert!(rows[2][9..15].iter().all(|cell| cell.is_empty()));
    assert_eq!(&rows[2][15..19], &["700", "200", "1048576", "3"]);
    assert_eq!(rows[2][19], "900");
    assert_eq!(rows[2][23], "1048579");
}
