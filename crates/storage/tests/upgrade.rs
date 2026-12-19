//! 模拟同一 Windows 用户的安装升级。仅在临时目录使用 0.2.0 原始表结构，不访问用户数据。
use rusqlite::{Connection, OpenFlags};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::tempdir;
use ttg_core::{Span, WebMode};
use ttg_storage::{BACKUP_DIR, Store};

/// 保持旧连接打开，确认最新一批记录只存在于 WAL，测试才有意义。
fn previous(path: &Path) -> Connection {
    let db = Connection::open(path).unwrap();
    db.execute_batch(include_str!("../src/schema.sql")).unwrap();
    db.execute_batch(r#"PRAGMA journal_mode=WAL;
        PRAGMA wal_autocheckpoint=0;
        BEGIN;
        INSERT INTO activity VALUES(120,160,1,'editor'),(160,175,2,'editor');
        INSERT INTO network VALUES(120,800,200,55,55,55,2);
        INSERT INTO flow VALUES(120,'editor',0,501,42,88,9);
        INSERT INTO notices VALUES('2026-12-18','editor','direct',80);
        INSERT INTO metadata VALUES('imported','1');
        INSERT INTO preferences VALUES(1,'{"started":true,"paused":true,"network":false,"dayStart":4,"dailyMib":256,"rules":{"editor":{"category":"学习","label":"编辑器","dailyMib":20}}}');
        COMMIT;"#).unwrap();
    assert!(
        path.with_file_name("usage.db-wal")
            .metadata()
            .unwrap()
            .len()
            > 0
    );
    db
}

/// 逐类核对时间、流量、代理、提醒、自定义规则和导入标记，不以文件存在代替可恢复性验证。
fn verify(path: &Path, version: i64) {
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let scalar = |sql: &str| db.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
    assert_eq!(scalar("PRAGMA user_version"), version);
    assert_eq!(
        scalar("SELECT sum(end-start) FROM activity WHERE app='editor'"),
        55
    );
    assert_eq!(
        scalar("SELECT count(*) FROM network WHERE rx=800 AND tx=200 AND lost=2"),
        1
    );
    assert_eq!(
        scalar(
            "SELECT count(*) FROM flow WHERE app='editor' AND rx=501 AND tx=42 AND proxy_rx=88 AND proxy_tx=9"
        ),
        1
    );
    assert_eq!(
        scalar("SELECT count(*) FROM metadata WHERE key='imported' AND value='1'"),
        1
    );
    assert_eq!(
        scalar("SELECT count(*) FROM notices WHERE threshold=80 AND app='editor'"),
        1
    );
    assert_eq!(
        scalar("SELECT count(*) FROM preferences WHERE json LIKE '%编辑器%'"),
        1
    );
    assert_eq!(
        db.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "ok"
    );
    assert_eq!(db.prepare("SELECT * FROM web_visit").is_ok(), version == 4);
}

/// 返回所有新文件，避免校验时漏掉未清理的中间文件。
fn backups(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir.join(BACKUP_DIR))
        .unwrap()
        .map(|f| f.unwrap().path())
        .collect()
}

#[test]
fn in_place_upgrade_includes_wal_restore_and_reopen() {
    let dir = tempdir().unwrap();
    let folder = dir.path().join("中文 账户").join("Ttg").join("v2");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("usage.db");
    let old = previous(&path);
    let app = Store::open(&path).unwrap();
    let p = app.settings().unwrap();
    assert!(p.started && p.paused && !p.network);
    assert_eq!(
        (p.day_start, p.daily_mib, p.rules["editor"].daily_mib),
        (4, 256, 20)
    );
    assert_eq!(p.web.mode, WebMode::Off);
    assert_eq!(
        app.summary(Span {
            start: 120,
            end: 180
        })
        .unwrap(),
        (55, Some(1000))
    );
    drop(old);
    verify(&path, 4);
    let saved = backups(&folder);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].extension().unwrap(), "db");
    verify(&saved[0], 3);
    let salt = app.web_salt().unwrap();
    drop(app);
    assert_eq!(Store::open(&path).unwrap().web_salt().unwrap(), salt);
    assert_eq!(backups(&folder), saved);
    // 只复制单一备份文件到另一处模拟从预升级状态重新启动，不能依赖原 WAL。
    let recovery = dir.path().join("recovery");
    fs::create_dir(&recovery).unwrap();
    let target = recovery.join("usage.db");
    fs::copy(&saved[0], &target).unwrap();
    verify(&target, 3);
    assert_eq!(Store::open(&target).unwrap().settings().unwrap(), p);
    verify(&target, 4);
    verify(&saved[0], 3);
}

#[test]
fn blocked_backup_fails_before_schema_changes_and_keeps_obstruction() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("usage.db");
    let _old = previous(&path);
    let obstruction = dir.path().join(BACKUP_DIR);
    fs::write(&obstruction, "不可覆盖").unwrap();
    let err = Store::open(&path).err().unwrap().to_string();
    assert!(err.contains("升级前备份"));
    assert_eq!(fs::read_to_string(obstruction).unwrap(), "不可覆盖");
    verify(&path, 3);
}

#[test]
fn failed_migration_leaves_verified_snapshot_and_rolls_back() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("usage.db");
    let db = previous(&path);
    db.execute("INSERT INTO metadata VALUES ('web_salt','conflict')", [])
        .unwrap();
    let err = Store::open(&path).err().unwrap().to_string();
    assert!(err.contains("已保留升级前备份"));
    verify(&path, 3);
    let saved = backups(dir.path());
    assert_eq!(saved.len(), 1);
    verify(&saved[0], 3);
}

#[test]
fn fresh_patch_and_unknown_formats_never_create_unnecessary_copies() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("usage.db");
    let salt = Store::open(&path).unwrap().web_salt().unwrap();
    assert_eq!(Store::open(&path).unwrap().web_salt().unwrap(), salt);
    Connection::open(&path)
        .unwrap()
        .execute_batch("PRAGMA user_version=999;")
        .unwrap();
    assert!(Store::open(&path).is_err());
    assert!(!dir.path().join(BACKUP_DIR).exists());
    assert_eq!(
        Connection::open(&path)
            .unwrap()
            .query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        999
    );
}
