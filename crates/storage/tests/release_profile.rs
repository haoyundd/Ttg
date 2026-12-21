//! 0.3.1 到 0.3.3 共用格式 4。用合成的旧版 JSON 与 WAL 验证升级和手动恢复，不触碰用户账户。
use anyhow::Result;
use chrono::NaiveDate;
use rusqlite::Connection;
use serde_json::json;
use std::{fs, path::Path};
use ttg_core::{Batch, Period, Settings, WebMode, export};
use ttg_storage::{BACKUP_DIR, Store};

/// 构造含暂停选择、匿名历史、网页、应用额度和提醒去重记录的旧库，故意不提供更新字段。
fn seed(path: &Path, period: &Period, paused: bool, with_web: bool) -> Result<Connection> {
    let db = Connection::open(path)?;
    db.execute_batch(include_str!("../src/schema.sql"))?;
    db.execute_batch(include_str!("../src/web.sql"))?;
    db.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; BEGIN IMMEDIATE;")?;
    let prefs = json!({
        "started":true,"paused":paused,"closeToTray":false,"idleMinutes":7,"dayStart":4,
        "dailyMib":1,"monthlyMib":2,"network":true,
        "rules":{"chrome":{"label":"课程浏览器","category":"学习","proxy":true,"dailyMib":1,"monthlyMib":3},
        "privateapp":{"hidden":true}},
        "web":{"mode":if with_web {"pages"} else {"off"},"onlyListed":with_web,
            "domains":if with_web {vec!["study.example.org"]} else {vec![]}}
    });
    db.execute("INSERT INTO preferences VALUES (1,?1)", [prefs.to_string()])?;
    let at = period.span.start + 120;
    db.execute("INSERT INTO activity VALUES(?1,?1+80,1,'chrome'),(?1+80,?1+120,2,'chrome'),(?1+120,?1+160,1,':private')",[at])?;
    db.execute(
        "INSERT INTO network VALUES(?1,900000,180000,60,60,60,0),(?1+60,12000,6000,60,60,58,2)",
        [at],
    )?;
    db.execute("INSERT INTO flow VALUES(?1,'chrome',0,2000,700,850000,5000),(?1+60,'chrome',1,16384,2048,8000,2000)",[at])?;
    db.execute("INSERT INTO notices VALUES(?1,'','device',80),(?1,'','device',100),(?1,'chrome','proxy',80)",[period.first.to_string()])?;
    if with_web {
        db.execute("INSERT INTO web_visit VALUES(?1,?1+75,'chrome',1,'study.example.org','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa','合成课程')",[at])?;
    }
    db.execute_batch("COMMIT;")?;
    Ok(db)
}

/// 用产品查询路径而非只检查行数，分别核对屏幕、活动、网卡、代理、缺测和历史网页。
fn verify(store: &mut Store, period: &Period, expected: &Settings) -> Result<()> {
    let prefs = store.settings()?;
    assert_eq!(&prefs, expected);
    let report = store.report(period, &prefs, &Batch::default(), None, true)?;
    let t = &report.total;
    assert_eq!((t.screen, t.active, t.idle), (160, 120, 40));
    assert_eq!((t.net.bytes.rx, t.net.bytes.tx), (912000, 186000));
    assert_eq!(
        (t.net.observed, t.net.device, t.net.perapp, t.net.lost),
        (120, 120, 118, 2)
    );
    assert_eq!((t.traffic.direct.rx, t.traffic.direct.tx), (18384, 2748));
    assert_eq!((t.traffic.proxy.rx, t.traffic.proxy.tx), (858000, 7000));
    assert_eq!(report.apps["chrome"].screen, 120);
    assert_eq!(report.apps[":private"].screen, 40);
    let csv = export(&report, &prefs);
    assert!(csv.contains("课程浏览器") && !csv.contains("privateapp") && !csv.contains("合成课程"));
    let sites = store.web_report(period.span, &prefs, &Batch::default())?;
    if prefs.web.mode == WebMode::Pages {
        assert_eq!(sites.len(), 1);
        assert_eq!(sites[0].screen, 75);
        assert_eq!(sites[0].title, "合成课程");
        assert_eq!(sites[0].host, "study.example.org");
    } else {
        assert!(sites.is_empty());
    }
    let budgets = store.budgets(period.first, &prefs)?;
    assert_eq!(budgets.len(), 4);
    assert_eq!((budgets[0].used, budgets[1].used), (1098000, 865000));
    assert!(
        store.reminders(&budgets, &prefs)?.is_empty(),
        "已发过的提醒不得重放"
    );
    Ok(())
}

#[test]
fn v4_upgrade_and_consistent_restore_keep_known_measurements_and_choices() -> Result<()> {
    let day = NaiveDate::from_ymd_opt(2026, 5, 19).unwrap();
    let period = Period::new(day, day, 4)?;
    for (paused, with_web) in [(true, false), (false, true), (true, true)] {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("usage.db");
        let old = seed(&path, &period, paused, with_web)?;
        assert!(fs::metadata(dir.path().join("usage.db-wal"))?.len() > 32);
        let mut store = Store::open(&path)?;
        let prefs = store.settings()?;
        assert_eq!(prefs.paused, paused);
        assert_eq!(prefs.recording(), !paused);
        assert!(!prefs.close_to_tray);
        assert!(prefs.rules["privateapp"].hidden);
        assert_eq!(prefs.rules["chrome"].category, "学习");
        assert_eq!(prefs.idle_minutes, 7);
        assert_eq!(prefs.web.mode == WebMode::Pages, with_web);
        assert_eq!(prefs.auto_updates, None);
        assert!(!prefs.web.active_only, "旧库应保留前台统计规则");
        assert!(
            !dir.path().join(BACKUP_DIR).exists(),
            "同格式不应创建自动快照"
        );
        verify(&mut store, &period, &prefs)?;
        let salt = store.web_salt()?;
        let backup = dir.path().join("测试 备份.db");
        store.backup(&backup)?;
        drop(old);
        let mut selected = prefs.clone();
        selected.auto_updates = Some(false);
        selected.web.active_only = true;
        store.save_settings(&selected)?;
        drop(store);
        let mut reopened = Store::open(&path)?;
        verify(&mut reopened, &period, &selected)?;
        let restore = dir.path().join("独立恢复目录");
        fs::create_dir(&restore)?;
        let copy = restore.join("usage.db");
        fs::copy(&backup, &copy)?;
        let integrity: String =
            Connection::open(&copy)?.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
        assert_eq!(integrity, "ok");
        let mut restored = Store::open(&copy)?;
        assert_eq!(restored.web_salt()?, salt);
        verify(&mut restored, &period, &prefs)?;
        assert!(!restore.join(BACKUP_DIR).exists());
    }
    Ok(())
}
