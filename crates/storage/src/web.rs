//! 网页记录和应用时间共享写事务与查询区间，普通报表不会读取网页标题。
use super::*;
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Default, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebStat {
    pub host: String,
    pub page_id: String,
    pub title: String,
    pub browser: String,
    pub screen: i64,
    pub active: i64,
    pub idle: i64,
    pub segments: u32,
    pub last_seen: i64,
}

/// 旧数据库没有网页授权。即使偏好 JSON 含有同名字段，也不能在升级时自动开启。
pub(super) fn upgrade(db: &mut Connection) -> Result<()> {
    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if tx.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? == 3 {
        let mut prefs = read_settings(&tx)?;
        tx.execute_batch(include_str!("web.sql"))?;
        if prefs.web != WebSettings::default() {
            prefs.web = WebSettings::default();
            write_settings(&tx, &prefs)?;
        }
    }
    tx.commit()?;
    Ok(())
}

impl Store {
    /// 每个库独立生成盐，重启与备份后同一网页仍能合并。绝不退回到固定盐。
    pub fn web_salt(&self) -> Result<[u8; 32]> {
        let value: String =
            self.db
                .query_row("SELECT value FROM metadata WHERE key='web_salt'", [], |r| {
                    r.get(0)
                })?;
        ensure!(
            value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()),
            "网页统计标识无效"
        );
        let mut salt = [0; 32];
        for (i, v) in salt.iter_mut().enumerate() {
            *v = u8::from_str_radix(&value[2 * i..2 * i + 2], 16)?;
        }
        Ok(salt)
    }

    /// 按时间裁剪后汇总。活动到空闲、五秒落盘和日界线都不会在同一查询内虚增片段数。
    pub fn web_report(
        &self,
        span: Span,
        prefs: &Settings,
        pending: &Batch,
    ) -> Result<Vec<WebStat>> {
        let mut items = BTreeMap::new();
        let mut add = |visit: WebVisit| {
            let start = visit.start.max(span.start);
            let end = visit.end.min(span.end);
            if start >= end || prefs.rules.get(&visit.browser).is_some_and(|r| r.hidden) {
                return;
            }
            let WebPage {
                host,
                page_id,
                title,
            } = visit.page;
            let key = (host.clone(), page_id.clone(), visit.browser.clone());
            let stat = items.entry(key).or_insert_with(|| WebStat {
                host,
                page_id,
                browser: visit.browser,
                ..Default::default()
            });
            if stat.screen == 0 || stat.last_seen != start {
                stat.segments += 1;
            }
            if !title.is_empty() {
                stat.title = title;
            }
            stat.last_seen = end;
            stat.screen += end - start;
            match visit.state {
                Presence::Active => stat.active += end - start,
                Presence::Idle => stat.idle += end - start,
                _ => {}
            }
        };
        let mut rows = self.db.prepare_cached(
            "SELECT start,end,browser,state,host,page_id,title FROM web_visit
           WHERE start>=coalesce((SELECT max(start) FROM web_visit WHERE start<?1),?1)
           AND start<?2 AND end>?1 ORDER BY start",
        )?;
        for row in rows.query_map([span.start, span.end], visit_row)? {
            add(row?);
        }
        for visit in &pending.visits {
            add(visit.clone());
        }
        Ok(items.into_values().collect())
    }

    /// 当前日期没有记录时也允许清除其他日期的历史。尚无记录则隐藏清除操作。
    pub fn has_web_history(&self) -> Result<bool> {
        Ok(self
            .db
            .query_row("SELECT EXISTS(SELECT 1 FROM web_visit)", [], |row| {
                row.get(0)
            })?)
    }

    /// 精确清除单一域名或所有网站。应用时间、流量、站点过滤偏好和备份不受影响。
    pub fn clear_web(&mut self, host: Option<&str>) -> Result<()> {
        if let Some(host) = host {
            ensure!(domain(host).as_deref() == Some(host), "无效的网站域名");
            self.db
                .execute("DELETE FROM web_visit WHERE host=?1", [host])?;
        } else {
            self.db.execute("DELETE FROM web_visit", [])?;
        }
        self.db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
        Ok(())
    }
}

/// 列次序与网页表和选择语句一致。拒绝将未知活动状态当作活跃时间。
fn visit_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<WebVisit> {
    Ok(WebVisit {
        start: row.get(0)?,
        end: row.get(1)?,
        browser: row.get(2)?,
        state: Presence::from_id(row.get(3)?)
            .filter(|s| s.lit())
            .ok_or(rusqlite::Error::InvalidQuery)?,
        page: WebPage {
            host: row.get(4)?,
            page_id: row.get(5)?,
            title: row.get(6)?,
        },
    })
}

/// 复核隐私规则与所属活动区间，避免提交无对应前台活动的网页。跨批连续片段原位延长。
pub(super) fn write_visits(db: &Connection, batch: &Batch) -> Result<()> {
    if batch.visits.is_empty() {
        return Ok(());
    }
    let prefs = read_settings(db)?;
    let mut last=db.query_row("SELECT start,end,browser,state,host,page_id,title FROM web_visit ORDER BY start DESC LIMIT 1",[],visit_row).optional()?;
    for visit in &batch.visits {
        let i = batch
            .activities
            .partition_point(|item| item.end <= visit.start);
        let page = &visit.page;
        ensure!(
            batch
                .activities
                .get(i)
                .is_some_and(|item| item.start <= visit.start
                    && item.end >= visit.end
                    && item.window.app == visit.browser
                    && item.window.state == visit.state)
                && visit.state.lit()
                && visit.start < visit.end
                && last.as_ref().is_none_or(|tail| tail.end <= visit.start),
            "网页时间与前台活动不一致"
        );
        ensure!(
            can_read_browser(&prefs, &visit.browser)
                && prefs.web.permits(&page.host)
                && domain(&page.host).as_ref() == Some(&page.host)
                && (prefs.web.mode == WebMode::Pages
                    || (page.page_id.is_empty() && page.title.is_empty()))
                && page.valid_title(),
            "网页记录不符合隐私设置"
        );
        if let Some(tail) = &mut last
            && tail.consecutive(visit)
        {
            if !page.title.is_empty() {
                tail.page.title.clone_from(&page.title);
            }
            tail.end = visit.end;
            db.execute(
                "UPDATE web_visit SET end=?1,title=?2 WHERE start=?3",
                params![tail.end, tail.page.title, tail.start],
            )?;
        } else {
            db.execute(
                "INSERT INTO web_visit VALUES(?1,?2,?3,?4,?5,?6,?7)",
                params![
                    visit.start,
                    visit.end,
                    visit.browser,
                    visit.state as u8,
                    page.host,
                    page.page_id,
                    page.title
                ],
            )?;
            last = Some(visit.clone());
        }
    }
    Ok(())
}
