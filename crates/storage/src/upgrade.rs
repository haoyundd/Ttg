//! 版本更新只替换程序文件。数据库格式变更由原 Windows 用户首次启动新程序时处理。
use super::{read_settings, transfer, web};
use anyhow::{Context, Result, ensure};
use chrono::Local;
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub const BACKUP_DIR: &str = "upgrade-backups";
pub(super) const CURRENT: i64 = 4;

/// 数据库版本独立于安装包版本，重装同版本或升级补丁不会重复创建副本。
fn version(db: &Connection) -> Result<i64> {
    Ok(db.query_row("PRAGMA user_version", [], |row| row.get(0))?)
}

/// 核对旧库的核心表，防止名称或格式不匹配时只升级了版本号。
fn counts(db: &Connection) -> Result<[i64; 6]> {
    Ok(db.query_row(
        "SELECT (SELECT count(*) FROM activity),(SELECT count(*) FROM network),
        (SELECT count(*) FROM flow),(SELECT count(*) FROM preferences),
        (SELECT count(*) FROM notices),(SELECT count(*) FROM metadata)",
        [],
        |r| {
            Ok([
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ])
        },
    )?)
}

/// 写事务已阻止其他写入。另开只读连接做 SQLite 快照，避免同一写连接上的备份自锁。
/// 在最终文件名可见前关闭并重开快照，验证 WAL 已合并且可以独立读取。
fn backup(path: &Path, locked: &Connection, old: i64) -> Result<PathBuf> {
    let dir = path.with_file_name(BACKUP_DIR);
    fs::create_dir_all(&dir)?;
    let staging = tempfile::Builder::new()
        .prefix(".ttg-")
        .suffix(".part")
        .tempfile_in(&dir)?
        .into_temp_path();
    let ro = OpenFlags::SQLITE_OPEN_READ_ONLY;
    {
        let source = Connection::open_with_flags(path, ro)?;
        source.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")?;
        let mut copy = Connection::open(&staging)?;
        transfer::snapshot(&source, &mut copy)?;
        copy.execute_batch("PRAGMA journal_mode=DELETE;")?;
    }
    {
        let copy = Connection::open_with_flags(&staging, ro)?;
        copy.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")?;
        ensure!(
            version(&copy)? == old
                && counts(&copy)? == counts(locked)?
                && read_settings(&copy)? == read_settings(locked)?,
            "升级备份回读结果不一致"
        );
    }
    fs::File::options().write(true).open(&staging)?.sync_all()?;
    let timestamp = Local::now().format("%Y%m%d-%H%M%S-%f");
    let dest = dir.join(format!("Ttg-schema-{old}-before-{CURRENT}-{timestamp}.db"));
    staging.persist_noclobber(&dest)?;
    Ok(dest)
}

/// 先取得写锁再复核版本，确保并发启动最多只有一次成功迁移。备份失败时绝不继续修改旧库。
pub(super) fn to_current(db: &mut Connection, path: &Path, fresh: bool) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let old = version(&tx)?;
    if old == CURRENT {
        return Ok(());
    }
    ensure!(old == 3, "不支持从数据库格式 {old} 升级");
    let saved = if fresh {
        None
    } else {
        Some(backup(path, &tx, old).with_context(|| {
            format!(
                "无法创建或校验升级前备份，已取消升级。请检查 {} 的剩余空间与写入权限",
                path.with_file_name(BACKUP_DIR).display()
            )
        })?)
    };
    let result = (|| -> Result<()> {
        web::upgrade(&tx)?;
        ensure!(version(&tx)? == CURRENT, "数据库升级版本校验失败");
        read_settings(&tx)?;
        let valid: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM metadata WHERE key='web_salt'
                AND length(value)=64 AND value NOT GLOB '*[^A-F0-9]*')",
            [],
            |row| row.get(0),
        )?;
        ensure!(valid, "数据库升级校验失败");
        tx.commit()?;
        Ok(())
    })();
    match saved {
        Some(file) => {
            result.with_context(|| format!("数据库升级未完成。已保留升级前备份 {}", file.display()))
        }
        None => result,
    }
}
