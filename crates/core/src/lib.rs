//! 共享统计口径。时间一律使用 UTC 秒和左闭右开区间，流量一律使用字节。
mod report;
mod sample;
pub mod updates;
mod web;
pub use report::*;
pub use sample::*;
pub use web::*;

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, ops::AddAssign};

pub const PRIVATE: &str = ":private";
pub const UNKNOWN: &str = ":unknown";
pub const SYSTEM: &str = ":system";

/// 仅接受进程短名，避免把路径、控制符或无效名称带入记录。
pub fn app_key(raw: &str) -> String {
    let name = raw.trim().to_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name).trim();
    if name.is_empty()
        || name.chars().count() > 260
        || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control)
    {
        UNKNOWN.into()
    } else {
        name.into()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct Rule {
    #[serde(alias = "Label")]
    pub label: String,
    #[serde(alias = "Category")]
    pub category: String,
    #[serde(alias = "Hidden")]
    pub hidden: bool,
    pub proxy: bool,
    pub daily_mib: i64,
    pub monthly_mib: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    #[serde(alias = "HasStarted")]
    pub started: bool,
    #[serde(alias = "Paused")]
    pub paused: bool,
    #[serde(alias = "CloseToTray")]
    pub close_to_tray: bool,
    #[serde(alias = "IdleMinutes")]
    pub idle_minutes: u32,
    #[serde(alias = "DayStart")]
    pub day_start: u32,
    #[serde(alias = "DailyMinutes")]
    pub daily_minutes: i64,
    #[serde(alias = "DailyMegabytes")]
    pub daily_mib: i64,
    pub monthly_mib: i64,
    pub network: bool,
    /// 旧库没有该字段时保留未选择状态，绝不能从网站或流量权限推断联网意愿。
    pub auto_updates: Option<bool>,
    pub web: WebSettings,
    #[serde(alias = "Rules")]
    pub rules: BTreeMap<String, Rule>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            started: false,
            paused: true,
            close_to_tray: true,
            idle_minutes: 5,
            day_start: 0,
            daily_minutes: 0,
            daily_mib: 0,
            monthly_mib: 0,
            network: true,
            auto_updates: None,
            web: WebSettings::default(),
            rules: BTreeMap::new(),
        }
    }
}

impl Settings {
    /// 默认不记录，首次明确开始后才允许后续的登录自启继续采集。
    pub fn recording(&self) -> bool {
        self.started && !self.paused
    }

    /// 同时用于落库、展示和导出。隐藏行合并为一个匿名应用。
    pub fn mask(&self, name: &str) -> String {
        self.visible_key(name).to_owned()
    }

    /// 流量明细扫描时可直接借用已校验的短名。只有首次进入排行的应用需要分配新字符串。
    fn visible_key<'a>(&self, name: &'a str) -> &'a str {
        if self.rules.get(name).is_some_and(|r| r.hidden) {
            PRIVATE
        } else {
            name
        }
    }

    /// 不接受前端传来的路径、非法额度或会破坏导出的控制符。
    pub fn validate(&self) -> Result<()> {
        let quota = |n: i64| (0..=10_000_000).contains(&n);
        ensure!(
            (1..=120).contains(&self.idle_minutes)
                && self.day_start < 24
                && (0..=1440).contains(&self.daily_minutes)
                && quota(self.daily_mib)
                && quota(self.monthly_mib),
            "请检查空闲时间、每日起点和提醒额度"
        );
        self.web.validate()?;
        ensure!(self.rules.len() <= 10000, "应用规则过多");
        for (key, r) in &self.rules {
            ensure!(
                (key == SYSTEM || (key != UNKNOWN && app_key(key) == *key))
                    && r.label.chars().count() <= 60
                    && r.category.chars().count() <= 24
                    && !r
                        .label
                        .chars()
                        .chain(r.category.chars())
                        .any(char::is_control)
                    && quota(r.daily_mib)
                    && quota(r.monthly_mib),
                "应用名称、分类或额度无效"
            );
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bytes {
    pub rx: i64,
    pub tx: i64,
}

impl Bytes {
    pub fn total(self) -> i64 {
        self.rx + self.tx
    }
    /// 拆分跨秒的计数差值，余数优先放在前几秒，保证总量不变。
    fn share(self, index: i64, n: i64) -> Self {
        let part = |v: i64| v / n + i64::from(index < v % n);
        Self {
            rx: part(self.rx),
            tx: part(self.tx),
        }
    }
}
impl AddAssign for Bytes {
    fn add_assign(&mut self, b: Self) {
        self.rx += b.rx;
        self.tx += b.tx;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Channels {
    pub direct: Bytes,
    pub proxy: Bytes,
}
impl AddAssign for Channels {
    fn add_assign(&mut self, b: Self) {
        self.direct += b.direct;
        self.proxy += b.proxy;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Minute {
    pub bytes: Bytes,
    pub observed: i64,
    pub device: i64,
    pub perapp: i64,
    pub lost: i64,
}
impl AddAssign for Minute {
    fn add_assign(&mut self, b: Self) {
        self.bytes += b.bytes;
        self.observed += b.observed;
        self.device += b.device;
        self.perapp += b.perapp;
        self.lost += b.lost;
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Presence {
    Off,
    Active,
    Idle,
    InputUnknown,
    DisplayUnknown,
}
impl Presence {
    /// 数字与旧库保持兼容，未知枚举拒绝导入。
    pub fn from_id(v: u8) -> Option<Self> {
        [
            Self::Off,
            Self::Active,
            Self::Idle,
            Self::InputUnknown,
            Self::DisplayUnknown,
        ]
        .get(v as usize)
        .copied()
    }
    pub fn lit(self) -> bool {
        matches!(self, Self::Active | Self::Idle | Self::InputUnknown)
    }
}
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Context {
    Foreground,
    Background,
    Away,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Window {
    pub state: Presence,
    pub app: String,
}

impl Window {
    /// 无输入的阅读和视频仍计入亮屏，锁屏时不保存前台进程。
    pub fn new(lit: Option<bool>, idle_ms: Option<u32>, minutes: u32, app: String) -> Self {
        let state = match (lit, idle_ms) {
            (Some(false), _) => Presence::Off,
            (None, _) => Presence::DisplayUnknown,
            (_, None) => Presence::InputUnknown,
            (_, Some(ms)) if ms >= minutes * 60_000 => Presence::Idle,
            _ => Presence::Active,
        };
        Self {
            state,
            app: if state.lit() { app } else { String::new() },
        }
    }
    /// 按事件发生时的状态区分前后台，来源不明的事件不推测。
    pub fn classify(&self, app: &str) -> Context {
        match self.state {
            Presence::Off | Presence::Idle => Context::Away,
            Presence::Active if self.app != UNKNOWN && app != UNKNOWN => {
                if app == self.app {
                    Context::Foreground
                } else {
                    Context::Background
                }
            }
            _ => Context::Unknown,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Activity {
    pub start: i64,
    pub end: i64,
    #[serde(flatten)]
    pub window: Window,
}

/// 合并相邻且同态的活动，保留暂停或休眠造成的空白。
pub fn append(rows: &mut Vec<Activity>, item: Activity) {
    if let Some(tail) = rows.last_mut()
        && tail.end == item.start
        && tail.window == item.window
    {
        tail.end = item.end;
    } else {
        rows.push(item);
    }
}

#[derive(Clone, Default, Debug)]
pub struct Batch {
    pub activities: Vec<Activity>,
    pub visits: Vec<WebVisit>,
    pub minutes: BTreeMap<i64, Minute>,
    pub flows: BTreeMap<(i64, String, Context), Channels>,
}
impl Batch {
    pub fn is_empty(&self) -> bool {
        self.activities.is_empty()
            && self.visits.is_empty()
            && self.minutes.is_empty()
            && self.flows.is_empty()
    }
}
