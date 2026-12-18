use super::*;
use chrono::{Datelike, Days, Duration, Local, NaiveDate, TimeZone};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: i64,
    pub end: i64,
}

/// 本地日期起点，夏令时跳过的时刻取下一有效分钟；重复时刻取第一次。
pub fn boundary<T: TimeZone>(zone: &T, date: NaiveDate, hour: u32) -> Result<i64> {
    let dt = date
        .and_hms_opt(hour, 0, 0)
        .ok_or_else(|| anyhow::anyhow!("每日起点无效"))?;
    for minute in 0..=180 {
        if let Some(t) = zone
            .from_local_datetime(&(dt + Duration::minutes(minute)))
            .earliest()
        {
            return Ok(t.timestamp());
        }
    }
    anyhow::bail!("该日期的时区边界不存在")
}

/// 自定义起点也作用于日额度、月额度和提醒的周期键。
pub fn today(hour: u32) -> NaiveDate {
    let now = Local::now();
    let date = now.date_naive();
    if boundary(&Local, date, hour).is_ok_and(|at| at > now.timestamp()) {
        date - Days::new(1)
    } else {
        date
    }
}

#[derive(Clone, Debug)]
pub struct Period {
    pub span: Span,
    pub slots: Vec<Span>,
    pub first: NaiveDate,
    pub last: NaiveDate,
}
impl Period {
    /// 接口接收首尾均包含的日期，库内始终按左闭右开查询。
    pub fn new(first: NaiveDate, last: NaiveDate, hour: u32) -> Result<Self> {
        Self::in_zone(&Local, first, last, hour)
    }
    pub fn in_zone<T: TimeZone>(
        zone: &T,
        first: NaiveDate,
        last: NaiveDate,
        hour: u32,
    ) -> Result<Self> {
        ensure!(
            first.year() >= 1971
                && last.year() <= 9998
                && (0..366).contains(&(last - first).num_days()),
            "请选择最多 366 天的有效日期"
        );
        let start = boundary(zone, first, hour)?;
        let end = boundary(zone, last + Days::new(1), hour)?;
        let mut at = start;
        let mut slots = Vec::new();
        if first == last {
            while at < end {
                let next = (at + 3600).min(end);
                slots.push(Span {
                    start: at,
                    end: next,
                });
                at = next;
            }
        } else {
            for offset in 1..=(last - first).num_days() + 1 {
                let next = boundary(zone, first + Days::new(offset as u64), hour)?;
                slots.push(Span {
                    start: at,
                    end: next,
                });
                at = next;
            }
        }
        Ok(Self {
            span: Span { start, end },
            slots,
            first,
            last,
        })
    }

    /// 生成等长的上一个对照周期。
    pub fn previous(&self, hour: u32) -> Result<Self> {
        let days = Days::new((self.last - self.first).num_days() as u64 + 1);
        Self::new(self.first - days, self.last - days, hour)
    }
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Totals {
    pub screen: i64,
    pub active: i64,
    pub idle: i64,
    pub unknown: i64,
    pub net: Minute,
    pub traffic: Channels,
    pub contexts: [Channels; 4],
}

impl Totals {
    /// 亮屏时长包含输入状态未知的区间，显示状态未知的区间只记覆盖缺口。
    fn time(&mut self, state: Presence, seconds: i64) {
        if state.lit() {
            self.screen += seconds;
        }
        match state {
            Presence::Active => self.active += seconds,
            Presence::Idle => self.idle += seconds,
            Presence::DisplayUnknown => self.unknown += seconds,
            _ => {}
        }
    }
    fn flow(&mut self, ctx: Context, bytes: Channels) {
        self.traffic += bytes;
        self.contexts[ctx as usize] += bytes;
    }
}

#[derive(Debug, Serialize)]
pub struct Slot {
    pub at: i64,
    #[serde(flatten)]
    pub values: Totals,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub first: NaiveDate,
    pub last: NaiveDate,
    pub total: Totals,
    pub apps: BTreeMap<String, Totals>,
    pub slots: Vec<Slot>,
    pub timeline: Vec<Activity>,
}

/// 用同一个报表聚合器生成概览、时间轴、按应用查看和 CSV 数据。
impl Report {
    pub fn new(period: &Period) -> Self {
        Self {
            first: period.first,
            last: period.last,
            total: Totals::default(),
            apps: BTreeMap::new(),
            slots: period
                .slots
                .iter()
                .map(|slot| Slot {
                    at: slot.start,
                    values: Totals::default(),
                })
                .collect(),
            timeline: Vec::new(),
        }
    }

    /// 可选的应用过滤只影响分时视图，不改变排行榜、整机和覆盖率。
    pub fn add(
        &mut self,
        period: &Period,
        data: &Batch,
        prefs: &Settings,
        filter: Option<&str>,
        timeline: bool,
    ) {
        let index = |at: i64| period.slots.partition_point(|s| s.end <= at);
        for item in &data.activities {
            let mut start = item.start.max(period.span.start);
            let end = item.end.min(period.span.end);
            if start >= end {
                continue;
            }
            let mut window = item.window.clone();
            window.app = prefs.mask(&window.app);
            self.total.time(window.state, end - start);
            if window.state.lit() {
                self.apps
                    .entry(window.app.clone())
                    .or_default()
                    .time(window.state, end - start);
            }
            if filter.is_some_and(|key| window.app != key) {
                continue;
            }
            if timeline {
                append(
                    &mut self.timeline,
                    Activity {
                        start,
                        end,
                        window: window.clone(),
                    },
                );
            }
            for i in index(start)..period.slots.len() {
                if start >= end {
                    break;
                }
                let next = end.min(period.slots[i].end);
                self.slots[i].values.time(window.state, next - start);
                start = next;
            }
        }
        for (&at, &minute) in data.minutes.range(period.span.start..period.span.end) {
            self.total.net += minute;
            self.slots[index(at)].values.net += minute;
        }
        for ((at, app, ctx), &bytes) in &data.flows {
            if !(period.span.start..period.span.end).contains(at) {
                continue;
            }
            let key = prefs.mask(app);
            self.total.flow(*ctx, bytes);
            if filter.is_none_or(|a| a == key) {
                self.slots[index(*at)].values.flow(*ctx, bytes);
            }
            self.apps.entry(key).or_default().flow(*ctx, bytes);
        }
    }
}

/// 电子表格可能把应用名当作公式。所有文本字段先防公式，再按 CSV 转义。
fn cell(value: &str) -> String {
    let protect = value.trim_start().starts_with(['=', '+', '-', '@'])
        || value.starts_with(['\t', '\r', '\n']);
    format!(
        "\"{}{}\"",
        if protect { "'" } else { "" },
        value.replace('"', "\"\"")
    )
}

/// CSV 使用 UTF-8 BOM 和原始字节。未能采集的列留空。
pub fn export(report: &Report, prefs: &Settings) -> String {
    use std::fmt::Write;
    let mut result = String::from(
        "\u{feff}开始日期,结束日期,应用,分类,前台秒数,活跃秒数,空闲秒数,网络下载字节,网络上传字节,本机代理下载字节,本机代理上传字节\r\n",
    );
    for (key, v) in &report.apps {
        let rule = prefs.rules.get(key);
        let name = match key.as_str() {
            PRIVATE => "已隐藏应用",
            UNKNOWN => "未知应用",
            SYSTEM => "系统",
            _ => rule
                .map(|r| r.label.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(key),
        };
        let category = rule.map_or("", |r| r.category.as_str());
        let b = v.traffic;
        let val = |n: i64| {
            if report.total.net.perapp > 0 || n > 0 {
                n.to_string()
            } else {
                String::new()
            }
        };
        let _ = write!(
            result,
            "{},{},{},{},{},{},{},{},{},{},{}\r\n",
            report.first,
            report.last,
            cell(name),
            cell(category),
            v.screen,
            v.active,
            v.idle,
            val(b.direct.rx),
            val(b.direct.tx),
            val(b.proxy.rx),
            val(b.proxy.tx)
        );
    }
    result
}
