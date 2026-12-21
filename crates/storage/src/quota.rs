use super::*;
use chrono::{Datelike, Days, Local, NaiveDate};
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct Budget {
    pub app: String,
    pub channel: String,
    pub period: String,
    pub used: i64,
    pub limit: i64,
    pub available: bool,
}

impl Store {
    /// 额度仅按实际计量来源查询；整机额度不会混入应用或代理链路。
    pub fn budgets(&self, date: NaiveDate, p: &Settings) -> Result<Vec<Budget>> {
        let mut result = Vec::new();
        // 托盘每次落盘后都会检查提醒。没有有效额度时跳过本地时区转换、周期格式化和数据库访问。
        if p.daily_minutes == 0
            && p.daily_mib == 0
            && p.monthly_mib == 0
            && !p
                .rules
                .values()
                .any(|r| !r.hidden && (r.daily_mib > 0 || r.monthly_mib > 0))
        {
            return Ok(result);
        }
        let month = date.with_day(1).unwrap();
        let tomorrow = boundary(&Local, date + Days::new(1), p.day_start)?;
        for (monthly, first) in [(false, date), (true, month)] {
            let period = if monthly {
                first.format("%Y-%m").to_string()
            } else {
                first.to_string()
            };
            let start = boundary(&Local, first, p.day_start)?;
            let range = [start, tomorrow];
            let cap = if monthly { p.monthly_mib } else { p.daily_mib };
            let application = |r: &Rule| if monthly { r.monthly_mib } else { r.daily_mib };
            if !monthly && p.daily_minutes > 0 {
                let used=self.db.query_row("SELECT coalesce(sum(min(end,?2)-max(start,?1)),0) FROM activity
                   WHERE start>=coalesce((SELECT max(start) FROM activity WHERE start<?1),?1) AND end>?1 AND start<?2 AND state IN (1,2,3)",
                    range,|r|r.get(0))?;
                result.push(Budget {
                    app: String::new(),
                    channel: "screen".into(),
                    period: period.clone(),
                    used,
                    limit: p.daily_minutes * 60,
                    available: true,
                });
            }
            if cap == 0 && !p.rules.values().any(|r| !r.hidden && application(r) > 0) {
                continue;
            }
            let (used, device, perapp): (i64, bool, bool) = self.db.query_row(
                "SELECT coalesce(sum(rx+tx),0),coalesce(max(device),0)>0,coalesce(max(perapp),0)>0
                FROM network WHERE at>=?1 AND at<?2",
                range,
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?;
            if cap > 0 {
                result.push(Budget {
                    app: String::new(),
                    channel: "device".into(),
                    period: period.clone(),
                    used,
                    limit: cap * 1048576,
                    available: device,
                });
            }
            for (app, rule) in &p.rules {
                if rule.hidden || application(rule) == 0 {
                    continue;
                }
                let (direct, proxy): (i64, i64) = self.db.query_row(
                    "SELECT coalesce(sum(rx+tx),0),coalesce(sum(proxy_rx+proxy_tx),0)
                    FROM flow WHERE app=?1 AND at>=?2 AND at<?3",
                    params![app, start, tomorrow],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                let (channel, used) = if rule.proxy {
                    ("proxy", proxy)
                } else {
                    ("direct", direct)
                };
                result.push(Budget {
                    app: app.clone(),
                    channel: channel.into(),
                    period: period.clone(),
                    used,
                    limit: application(rule) * 1048576,
                    available: perapp || used > 0,
                });
            }
        }
        Ok(result)
    }

    /// 跨阈值时持久化去重；一次同时越过两档只发最高一档，避免托盘连发。
    pub fn reminders(&mut self, rows: &[Budget], p: &Settings) -> Result<Vec<String>> {
        let mut messages = Vec::new();
        if rows.is_empty() {
            return Ok(messages);
        }
        let tx = self.db.transaction()?;
        for r in rows {
            if !r.available || r.limit <= 0 {
                continue;
            }
            let mut alert = None;
            for percent in [80, 100] {
                if (r.channel == "screen" && percent != 100)
                    || (r.used as i128) * 100 < (r.limit as i128) * percent
                {
                    continue;
                }
                if tx.execute(
                    "INSERT OR IGNORE INTO notices VALUES(?1,?2,?3,?4)",
                    params![r.period, r.app, r.channel, percent as i64],
                )? != 0
                {
                    alert = Some(percent);
                }
            }
            if let Some(threshold) = alert {
                let what = match r.channel.as_str() {
                    "screen" => "屏幕使用时间".into(),
                    "device" => "整机流量".into(),
                    _ => format!(
                        "{} {}",
                        p.rules
                            .get(&r.app)
                            .map(|v| v.label.as_str())
                            .filter(|s| !s.is_empty())
                            .unwrap_or(&r.app),
                        if r.channel == "proxy" {
                            "本机代理流量"
                        } else {
                            "网络流量"
                        }
                    ),
                };
                let cycle = if r.period.len() == 7 {
                    "本月"
                } else {
                    "今日"
                };
                messages.push(format!("{cycle}{what}已达到设定额度的 {threshold}%"));
            }
        }
        tx.commit()?;
        Ok(messages)
    }
}
