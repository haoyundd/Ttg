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
            self.add_minute(period, at, minute);
        }
        for ((at, app, ctx), &bytes) in &data.flows {
            self.add_flow(period, prefs, filter, (*at, app, *ctx), bytes);
        }
    }

    /// 已落盘和内存中的同一分钟可以各贡献一部分，通过同一条路径累加。
    pub fn add_minute(&mut self, period: &Period, at: i64, minute: Minute) {
        if (period.span.start..period.span.end).contains(&at) {
            self.total.net += minute;
            let index = period.slots.partition_point(|s| s.end <= at);
            self.slots[index].values.net += minute;
        }
    }

    /// 每读到一行就更新汇总。应用筛选只影响分时数据，先按当前隐私规则遮盖再归类。
    pub fn add_flow(
        &mut self,
        period: &Period,
        prefs: &Settings,
        filter: Option<&str>,
        (at, app, ctx): (i64, &str, Context),
        bytes: Channels,
    ) {
        if !(period.span.start..period.span.end).contains(&at) {
            return;
        }
        let key = prefs.visible_key(app);
        self.total.flow(ctx, bytes);
        if filter.is_none_or(|a| a == key) {
            let index = period.slots.partition_point(|s| s.end <= at);
            self.slots[index].values.flow(ctx, bytes);
        }
        if let Some(totals) = self.apps.get_mut(key) {
            totals.flow(ctx, bytes);
        } else {
            self.apps
                .entry(key.to_owned())
                .or_default()
                .flow(ctx, bytes);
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

/// UTF-8 BOM 便于 Excel 打开。汇总行只填整机列，应用行分别列出网络和回环代理，避免相加。
pub fn export(report: &Report, prefs: &Settings) -> String {
    let mut result = String::from(
        "\u{feff}开始日期,结束日期,类型,进程,应用,分类,屏幕秒数,活跃秒数,空闲秒数,整机下载字节,整机上传字节,观测秒数,网卡覆盖秒数,分应用覆盖秒数,丢失事件数,网络下载字节,网络上传字节,本机代理下载字节,本机代理上传字节,网络前台字节,网络后台字节,网络离开字节,网络状态未知字节,代理前台字节,代理后台字节,代理离开字节,代理状态未知字节\r\n",
    );
    let row = |kind: &str| {
        let mut fields = [const { String::new() }; 27];
        fields[0] = report.first.to_string();
        fields[1] = report.last.to_string();
        fields[2] = kind.to_owned();
        fields
    };
    let mut append_row = |fields: [String; 27]| {
        result.push_str(&fields.join(","));
        result.push_str("\r\n");
    };
    let n = report.total.net;
    let mut device = row("整机");
    if n.observed > report.total.unknown || report.total.screen > 0 {
        device[6] = report.total.screen.to_string();
        if report.total.screen == 0 || report.total.active + report.total.idle > 0 {
            device[7] = report.total.active.to_string();
            device[8] = report.total.idle.to_string();
        }
    }
    if n.device > 0 {
        device[9] = n.bytes.rx.to_string();
        device[10] = n.bytes.tx.to_string();
    }
    if n.observed > 0 || n.lost > 0 {
        device[11] = n.observed.to_string();
        device[12] = n.device.to_string();
        device[13] = n.perapp.to_string();
        device[14] = n.lost.to_string();
    }
    append_row(device);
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
        let mut fields = row("应用");
        if !key.starts_with(':') {
            fields[3] = cell(key);
        }
        fields[4] = cell(name);
        fields[5] = cell(category);
        fields[6] = v.screen.to_string();
        if v.screen == 0 || v.active + v.idle > 0 {
            fields[7] = v.active.to_string();
            fields[8] = v.idle.to_string();
        }
        // 服务缺测与已测得的零收发分开。若存在延迟事件，即使整分钟覆盖为零也保留实测值。
        if n.perapp > 0 || b != Channels::default() {
            fields[15] = b.direct.rx.to_string();
            fields[16] = b.direct.tx.to_string();
            fields[17] = b.proxy.rx.to_string();
            fields[18] = b.proxy.tx.to_string();
            for (i, context) in v.contexts.iter().enumerate() {
                fields[19 + i] = context.direct.total().to_string();
                fields[23 + i] = context.proxy.total().to_string();
            }
        }
        append_row(fields);
    }
    result
}
