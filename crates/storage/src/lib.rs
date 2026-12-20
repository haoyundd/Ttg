//! 单用户 SQLite 记录库。只在 Rust 后台打开，统计、设置和提醒分别使用短事务。
mod quota;
mod transfer;
mod update_log;
mod upgrade;
mod web;
use anyhow::{Result, ensure};
pub use quota::Budget;
use rusqlite::{Connection, OptionalExtension, params};
use std::{path::Path, time::Duration};
use ttg_core::*;
pub use upgrade::BACKUP_DIR;
pub use web::WebStat;

const SCHEMA: &str = include_str!("schema.sql");
pub struct Store {
    db: Connection,
}

impl Store {
    /// 新版使用独立路径。遇到其他格式直接报错，不对未知版本做写操作。
    pub fn open(path: &Path) -> Result<Self> {
        let mut db = Connection::open(path)?;
        db.execute_batch("PRAGMA trusted_schema=OFF;")?;
        db.busy_timeout(Duration::from_secs(3))?;
        let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        ensure!(
            matches!(version, 0 | 3 | upgrade::CURRENT),
            "不兼容的数据库版本 {version}，原文件保持不变"
        );
        if version == 0 {
            let count: i64 =
                db.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get(0))?;
            ensure!(count == 0, "数据文件不是空库，拒绝初始化");
            db.execute_batch(SCHEMA)?;
        }
        if version != upgrade::CURRENT {
            upgrade::to_current(&mut db, path, version == 0)?;
        }
        db.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=FULL; PRAGMA secure_delete=ON;",
        )?;
        let store = Self { db };
        store.settings()?;
        Ok(store)
    }

    pub fn settings(&self) -> Result<Settings> {
        read_settings(&self.db)
    }

    /// 托盘只需要两个标量，避免在后台反复加载明细。
    pub fn summary(&self, span: Span) -> Result<(i64, Option<i64>)> {
        Ok(self.db.query_row("SELECT coalesce((SELECT sum(min(end,?2)-max(start,?1)) FROM activity
            WHERE start>=coalesce((SELECT max(start) FROM activity WHERE start<?1),?1) AND start<?2 AND end>?1 AND state IN (1,2,3)),0),
            (SELECT sum(rx+tx) FROM network WHERE at>=?1 AND at<?2 AND device>0)",[span.start,span.end],
            |r|Ok((r.get(0)?,r.get(1)?)))?)
    }

    pub fn last_end(&self) -> Result<i64> {
        Ok(self
            .db
            .query_row("SELECT coalesce(max(end),0) FROM activity", [], |r| {
                r.get(0)
            })?)
    }

    /// 设置和历史隐私遮盖原子提交。被隐藏的旧记录不可反推应用，取消隐藏仅作用于之后。
    pub fn save_settings(&mut self, prefs: &Settings) -> Result<()> {
        prefs.validate()?;
        let previous = self.settings()?;
        let tx = self.db.transaction()?;
        if previous.auto_updates == Some(true) && prefs.auto_updates != Some(true) {
            update_log::discard_pending(&tx)?;
        }
        for (app, rule) in &prefs.rules {
            if rule.hidden && !previous.rules.get(app).is_some_and(|r| r.hidden) {
                anonymize(&tx, app)?;
            }
        }
        write_settings(&tx, prefs)?;
        tx.commit()?;
        Ok(())
    }

    /// 同批活动、网卡和应用流量一起提交。拒绝倒序或重复活动，调用方失败时仍持有原批次。
    pub fn write(&mut self, data: &Batch) -> Result<()> {
        if data.is_empty() {
            return Ok(());
        }
        let tx = self.db.transaction()?;
        let mut last = tx
            .query_row(
                "SELECT start,end,state,app FROM activity ORDER BY start DESC LIMIT 1",
                [],
                activity,
            )
            .optional()?;
        for item in &data.activities {
            if let Some(tail) = &mut last {
                ensure!(
                    item.start >= tail.end,
                    "系统时钟已回退，已暂停以避免重复统计"
                );
                if item.start == tail.end && item.window == tail.window {
                    ensure!(item.end > item.start, "无效时间段");
                    tx.execute(
                        "UPDATE activity SET end=?1 WHERE start=?2",
                        params![item.end, tail.start],
                    )?;
                    tail.end = item.end;
                    continue;
                }
            }
            tx.execute(
                "INSERT INTO activity VALUES(?1,?2,?3,?4)",
                params![
                    item.start,
                    item.end,
                    item.window.state as u8,
                    item.window.app
                ],
            )?;
            last = Some(item.clone());
        }
        {
            let mut statement=tx.prepare_cached("INSERT INTO network VALUES(?1,?2,?3,?4,?5,?6,?7)
                ON CONFLICT(at) DO UPDATE SET rx=rx+excluded.rx,tx=tx+excluded.tx,observed=observed+excluded.observed,
                device=device+excluded.device,perapp=perapp+excluded.perapp,lost=lost+excluded.lost")?;
            for (at, v) in &data.minutes {
                statement.execute(params![
                    at, v.bytes.rx, v.bytes.tx, v.observed, v.device, v.perapp, v.lost
                ])?;
            }
            let mut flow = tx.prepare_cached(
                "INSERT INTO flow VALUES(?1,?2,?3,?4,?5,?6,?7)
                ON CONFLICT(at,app,context) DO UPDATE SET rx=rx+excluded.rx,tx=tx+excluded.tx,
                proxy_rx=proxy_rx+excluded.proxy_rx,proxy_tx=proxy_tx+excluded.proxy_tx",
            )?;
            for ((at, key, ctx), v) in &data.flows {
                flow.execute(params![
                    at,
                    key,
                    *ctx as u8,
                    v.direct.rx,
                    v.direct.tx,
                    v.proxy.rx,
                    v.proxy.tx
                ])?;
            }
        }
        web::write_visits(&tx, data)?;
        tx.commit()?;
        Ok(())
    }

    /// 在写锁内固定 WAL 读取视图，随后可以在独立线程计算长报表而不阻塞采样。
    pub fn reader(&self) -> Result<Self> {
        let path = self
            .db
            .path()
            .filter(|p| !p.is_empty())
            .ok_or_else(|| anyhow::anyhow!("缺少数据文件路径"))?;
        let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON; BEGIN; SELECT id FROM preferences LIMIT 1;")?;
        Ok(Self { db })
    }

    /// 同一时间范围内的活动跨日裁剪，流量按分钟读取。避免长期运行时把整个库载入内存。
    pub fn report(
        &self,
        period: &Period,
        prefs: &Settings,
        pending: &Batch,
        app: Option<&str>,
        timeline: bool,
    ) -> Result<Report> {
        let mut report = Report::new(period);
        let tx = self
            .db
            .is_autocommit()
            .then(|| self.db.unchecked_transaction())
            .transpose()?;
        let range = [period.span.start, period.span.end];
        let mut data = Batch::default();
        {
            let mut rows=self.db.prepare_cached("SELECT start,end,state,app FROM activity WHERE
                start>=coalesce((SELECT max(start) FROM activity WHERE start<?1),?1) AND start<?2 AND end>?1 ORDER BY start")?;
            for row in rows.query_map(range, activity)? {
                data.activities.push(row?);
                if data.activities.len() == 4096 {
                    report.add(period, &data, prefs, app, timeline);
                    data.activities.clear();
                }
            }
            let mut network = self.db.prepare_cached(
                "SELECT at,rx,tx,observed,device,perapp,lost FROM network WHERE at>=?1 AND at<?2",
            )?;
            let mut rows = network.query(range)?;
            while let Some(row) = rows.next()? {
                data.minutes.insert(
                    row.get(0)?,
                    Minute {
                        bytes: Bytes {
                            rx: row.get(1)?,
                            tx: row.get(2)?,
                        },
                        observed: row.get(3)?,
                        device: row.get(4)?,
                        perapp: row.get(5)?,
                        lost: row.get(6)?,
                    },
                );
                if data.minutes.len() == 4096 {
                    report.add(period, &data, prefs, app, timeline);
                    data = Batch::default();
                }
            }
            let mut flows = self.db.prepare_cached(
                "SELECT at,app,context,rx,tx,proxy_rx,proxy_tx FROM flow WHERE at>=?1 AND at<?2",
            )?;
            let mut rows = flows.query(range)?;
            while let Some(row) = rows.next()? {
                let ctx = match row.get::<_, u8>(2)? {
                    0 => Context::Foreground,
                    1 => Context::Background,
                    2 => Context::Away,
                    _ => Context::Unknown,
                };
                data.flows.insert(
                    (row.get(0)?, row.get(1)?, ctx),
                    Channels {
                        direct: Bytes {
                            rx: row.get(3)?,
                            tx: row.get(4)?,
                        },
                        proxy: Bytes {
                            rx: row.get(5)?,
                            tx: row.get(6)?,
                        },
                    },
                );
                if data.flows.len() == 4096 {
                    report.add(period, &data, prefs, app, timeline);
                    data = Batch::default();
                }
            }
        }
        if let Some(transaction) = tx {
            transaction.commit()?;
        }
        report.add(period, &data, prefs, app, timeline);
        report.add(period, pending, prefs, app, timeline);
        Ok(report)
    }

    /// 只清空统计历史和已发提醒，保留偏好与一次性导入标志。
    pub fn clear(&mut self) -> Result<()> {
        let tx = self.db.transaction()?;
        tx.execute_batch(
            "DELETE FROM web_visit; DELETE FROM activity; DELETE FROM network; DELETE FROM flow; DELETE FROM notices;",
        )?;
        tx.commit()?;
        self.db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        Ok(())
    }
}

fn activity(row: &rusqlite::Row<'_>) -> rusqlite::Result<Activity> {
    let state = Presence::from_id(row.get(2)?).ok_or(rusqlite::Error::InvalidQuery)?;
    Ok(Activity {
        start: row.get(0)?,
        end: row.get(1)?,
        window: Window {
            state,
            app: row.get(3)?,
        },
    })
}

fn read_settings(db: &Connection) -> Result<Settings> {
    let json: Option<String> = db
        .query_row("SELECT json FROM preferences WHERE id=1", [], |r| r.get(0))
        .optional()?;
    let result: Settings = serde_json::from_str(json.as_deref().unwrap_or("{}"))?;
    result.validate()?;
    Ok(result)
}

fn write_settings(db: &Connection, prefs: &Settings) -> Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO preferences VALUES(1,?1)",
        [serde_json::to_string(prefs)?],
    )?;
    Ok(())
}

/// 匿名组里同一分钟同一上下文可能已有流量，先合并再删除原行。
fn anonymize(db: &Connection, key: &str) -> Result<()> {
    db.execute("DELETE FROM web_visit WHERE browser=?1", [key])?;
    db.execute("UPDATE activity SET app=':private' WHERE app=?1", [key])?;
    db.execute("INSERT INTO flow SELECT at,':private',context,rx,tx,proxy_rx,proxy_tx FROM flow WHERE app=?1
        ON CONFLICT(at,app,context) DO UPDATE SET rx=rx+excluded.rx,tx=tx+excluded.tx,
        proxy_rx=proxy_rx+excluded.proxy_rx,proxy_tx=proxy_tx+excluded.proxy_tx",[key])?;
    db.execute("DELETE FROM flow WHERE app=?1", [key])?;
    db.execute("DELETE FROM notices WHERE app=?1", [key])?;
    Ok(())
}
