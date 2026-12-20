use super::*;
use chrono::{Days, NaiveDate};
use rusqlite::{OpenFlags, backup::Backup};
use std::fs::OpenOptions;

/// 从在线备份而非复制 .db 文件读取，包含 WAL 内尚未合并的已提交记录。
pub(super) fn snapshot(from: &Connection, to: &mut Connection) -> Result<()> {
    Backup::new(from, to)?.run_to_completion(128, Duration::from_millis(2), None)?;
    to.execute_batch("PRAGMA trusted_schema=OFF")?;
    let check: String = to.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    ensure!(check == "ok", "数据库完整性检查失败");
    Ok(())
}

fn valid_name(app: &str) -> bool {
    matches!(app, PRIVATE | UNKNOWN | SYSTEM) || app_key(app) == app
}

impl Store {
    /// 只创建新文件，拒绝覆盖现有数据库或之前的备份。
    pub fn backup(&self, path: &Path) -> Result<()> {
        OpenOptions::new().create_new(true).write(true).open(path)?;
        let mut dest = Connection::open(path)?;
        snapshot(&self.db, &mut dest)?;
        dest.execute_batch("PRAGMA journal_mode=DELETE;")?;
        ensure!(
            read_settings(&dest)? == self.settings()?,
            "备份偏好校验失败"
        );
        Ok(())
    }

    pub fn can_import(&self) -> Result<bool> {
        Ok(!self.db.query_row("SELECT EXISTS(SELECT 1 FROM metadata WHERE key='imported') OR
            EXISTS(SELECT 1 FROM web_visit) OR EXISTS(SELECT 1 FROM activity) OR EXISTS(SELECT 1 FROM flow) OR EXISTS(SELECT 1 FROM network)",
            [],|r|r.get::<_,bool>(0))? && !self.settings()?.started)
    }

    /// 旧库始终只读，校验临时快照后逐行导入空库；任一步失败均回滚。
    pub fn import(&mut self, path: &Path) -> Result<Settings> {
        ensure!(self.can_import()?, "已有使用记录，不能重复导入");
        let source = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut db = Connection::open("")?;
        snapshot(&source, &mut db)?;
        drop(source);
        let version: u8 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        ensure!(matches!(version, 1 | 2), "只支持 Ttg 旧版数据库 v1 或 v2");
        let mut prefs = read_settings(&db)?;
        // 导入本身不代表同意记录，新版引导还应明确确认自启和服务选项。
        prefs.web = WebSettings::default();
        prefs.auto_updates = None;
        prefs.started = false;
        prefs.paused = true;
        let tx = self.db.transaction()?;
        {
            let mut put = tx.prepare("INSERT INTO activity VALUES(?1,?2,?3,?4)")?;
            let mut rows = db.prepare("SELECT start,end,state,app FROM activity ORDER BY start")?;
            let mut prev = 0;
            for row in rows.query_map([], activity)? {
                let a = row?;
                ensure!(
                    a.start >= prev
                        && (valid_name(&a.window.app)
                            || (!a.window.state.lit() && a.window.app.is_empty())),
                    "旧活动记录重叠或应用名无效"
                );
                put.execute(params![
                    a.start,
                    a.end,
                    a.window.state as u8,
                    prefs.mask(&a.window.app)
                ])?;
                prev = a.end;
            }
            let mut put = tx.prepare("INSERT INTO network VALUES(?1,?2,?3,?4,?5,?6,?7)")?;
            let mut rows =
                db.prepare("SELECT at,rx,tx,observed,device,perapp,lost FROM network")?;
            let mut iter = rows.query([])?;
            while let Some(r) = iter.next()? {
                put.execute([
                    r.get::<_, i64>(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ])?;
            }
            let sql = if version == 1 {
                "SELECT at,app,context,rx,tx,0,0 FROM flow"
            } else {
                "SELECT at,app,context,rx,tx,proxy_rx,proxy_tx FROM flow"
            };
            let mut rows = db.prepare(sql)?;
            let mut put = tx.prepare("INSERT INTO flow VALUES(?1,?2,?3,?4,?5,?6,?7)")?;
            let mut iter = rows.query([])?;
            while let Some(r) = iter.next()? {
                let key: String = r.get(1)?;
                ensure!(valid_name(&key), "旧流量记录包含无效应用名");
                put.execute(params![
                    r.get::<_, i64>(0)?,
                    key,
                    r.get::<_, u8>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, i64>(6)?
                ])?;
            }
        }
        for (app, rule) in &prefs.rules {
            if rule.hidden {
                anonymize(&tx, app)?;
            }
        }
        if version == 2 {
            let mut rows = db.prepare("SELECT day,kind FROM reminders")?;
            let mut iter = rows.query([])?;
            while let Some(r) = iter.next()? {
                let day = NaiveDate::from_ymd_opt(1, 1, 1)
                    .unwrap()
                    .checked_add_days(Days::new(r.get(0)?))
                    .ok_or_else(|| anyhow::anyhow!("旧提醒日期无效"))?;
                let kind = if r.get::<_, u8>(1)? == 1 {
                    "screen"
                } else {
                    "device"
                };
                for threshold in [80, 100] {
                    tx.execute(
                        "INSERT OR IGNORE INTO notices VALUES(?1,'',?2,?3)",
                        params![day.to_string(), kind, threshold],
                    )?;
                }
            }
        }
        write_settings(&tx, &prefs)?;
        ensure!(read_settings(&tx)? == prefs, "导入设置校验失败");
        for sql in [
            "SELECT count(*) FROM activity",
            "SELECT count(*) FROM network",
            "SELECT sum(end-start) FROM activity",
            "SELECT sum(rx) FROM network",
            "SELECT sum(tx) FROM network",
            "SELECT sum(rx) FROM flow",
            "SELECT sum(tx) FROM flow",
            "SELECT sum(proxy_rx) FROM flow",
            "SELECT sum(proxy_tx) FROM flow",
        ] {
            if version == 1 && sql.contains("proxy_") {
                continue;
            }
            let query = |conn: &Connection| conn.query_row(sql, [], |r| r.get::<_, Option<i64>>(0));
            ensure!(query(&db)? == query(&tx)?, "导入总量校验失败");
        }
        tx.execute("INSERT INTO metadata VALUES('imported','1')", [])?;
        tx.commit()?;
        Ok(prefs)
    }
}
