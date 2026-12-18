//! 后台单写者。托盘、窗口和系统事件共享同一份数据，关闭 WebView 不影响采集。
use anyhow::{Result, ensure};
use chrono::Local;
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    os::windows::io::OwnedHandle,
    path::PathBuf,
};
use ttg_core::*;
use ttg_storage::Store;
use ttg_windows::{self as win, pipe::Client};

#[derive(Serialize, Clone)]
pub struct RatePoint {
    pub at: i64,
    pub bytes: Option<Bytes>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Live {
    pub recording: bool,
    pub started: bool,
    pub network: &'static str,
    pub network_error: Option<String>,
    pub display: Option<Presence>,
    pub error: Option<String>,
    pub rates: VecDeque<RatePoint>,
    pub apps: BTreeMap<String, Channels>,
    pub proxy: bool,
    pub today: String,
    pub now: i64,
    pub last_alert: Option<String>,
}

pub struct Engine {
    pub store: Store,
    pub folder: PathBuf,
    pub prefs: Settings,
    pub legacy: PathBuf,
    pub sampler: Sampler,
    guard: Option<OwnedHandle>,
    client: Client,
    rates: VecDeque<RatePoint>,
    speeds: BTreeMap<String, Channels>,
    pub icons: HashMap<String, Option<String>>,
    display: Option<Presence>,
    fault: Option<String>,
    generation: u64,
    last_second: i64,
    last_flush: i64,
    last_alert: Option<String>,
    proxy: bool,
}

impl Engine {
    /// 新旧数据库始终隔离，仅在引导中用户主动选择后才读取旧库。
    pub fn open(folder: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&folder)?;
        let store = Store::open(&folder.join("usage.db"))?;
        let prefs = store.settings()?;
        let legacy = folder.parent().unwrap_or(&folder).join("usage.db");
        let mut engine = Self {
            store,
            prefs,
            folder,
            legacy,
            guard: None,
            sampler: Sampler::default(),
            client: Client::default(),
            rates: VecDeque::new(),
            speeds: BTreeMap::new(),
            icons: HashMap::new(),
            display: None,
            fault: None,
            generation: win::generation(),
            last_second: 0,
            last_flush: 0,
            last_alert: None,
            proxy: false,
        };
        if engine.prefs.recording()
            && let Err(error) = engine.claim()
        {
            engine.fault = Some(error.to_string());
        }
        Ok(engine)
    }

    /// 旧版未退出时允许查看新界面，但拒绝迁移和并行记录。
    pub fn claim(&mut self) -> Result<()> {
        if self.guard.is_none() {
            self.guard = Some(win::claim_recorder()?);
        }
        let end = self.store.last_end()?;
        ensure!(
            end <= Local::now().timestamp(),
            "系统时间早于上次记录，请校准时间后重试"
        );
        self.last_second = end;
        Ok(())
    }

    pub fn running(&self) -> bool {
        self.prefs.recording() && self.fault.is_none() && self.guard.is_some()
    }

    pub fn live(&self) -> Live {
        let network = if !self.prefs.network {
            "disabled"
        } else if !self.running() {
            "paused"
        } else if self.client.live() {
            "live"
        } else if self.client.waiting() {
            "connecting"
        } else {
            "offline"
        };
        Live {
            recording: self.running(),
            started: self.prefs.started,
            network,
            network_error: self.client.diagnostic().map(str::to_owned),
            display: self.display,
            error: self.fault.clone(),
            rates: self.rates.clone(),
            apps: self.speeds.clone(),
            proxy: self.proxy,
            today: today(self.prefs.day_start).to_string(),
            now: Local::now().timestamp(),
            last_alert: self.last_alert.clone(),
        }
    }

    /// 未写入成功的批次留在内存，避免重试时二次累计。
    pub fn flush(&mut self) -> Result<()> {
        self.store.write(&self.sampler.pending)?;
        self.sampler.pending = Batch::default();
        self.last_flush = Local::now().timestamp();
        Ok(())
    }

    fn disconnect(&mut self) {
        self.client.reset();
        self.sampler.reset();
        self.display = None;
        self.speeds.clear();
        self.rates.clear();
    }

    /// 切换偏好前先把旧规则下的记录写完。别名和分类变化无需中断采样。
    pub fn configure(&mut self, settings: Settings) -> Result<()> {
        settings.validate()?;
        self.flush()?;
        if settings.recording() {
            self.claim()?;
        }
        let privacy = settings
            .rules
            .iter()
            .any(|(key, r)| r.hidden != self.prefs.rules.get(key).is_some_and(|p| p.hidden))
            || self
                .prefs
                .rules
                .iter()
                .any(|(key, r)| r.hidden && !settings.rules.contains_key(key));
        let reset = privacy
            || settings.recording() != self.running()
            || settings.network != self.prefs.network
            || settings.idle_minutes != self.prefs.idle_minutes
            || self.fault.is_some();
        self.store.save_settings(&settings)?;
        if reset {
            self.disconnect();
        }
        if privacy {
            self.icons.clear();
            self.last_alert = None;
        }
        self.fault = None;
        self.prefs = settings;
        Ok(())
    }

    pub fn toggle(&mut self) -> Result<()> {
        ensure!(self.prefs.started, "请先在主窗口完成首次设置");
        self.configure(Settings {
            paused: self.running(),
            ..self.prefs.clone()
        })
    }

    /// 仅重试分应用服务时保留屏幕、硬件网卡基线和过去一分钟的曲线。
    pub fn retry(&mut self) -> Result<()> {
        if self.running() {
            self.client.reset();
            self.speeds.clear();
            return Ok(());
        }
        self.disconnect();
        self.configure(self.prefs.clone())
    }

    pub fn stop(&mut self) -> Result<()> {
        self.disconnect();
        self.flush()
    }

    /// 只有暂停后才接受清理。先写完待存事务，防止清空后旧记录重新出现。
    pub fn clear(&mut self) -> Result<()> {
        ensure!(self.prefs.paused, "请先暂停记录");
        self.stop()?;
        self.store.clear()?;
        self.icons.clear();
        self.last_second = 0;
        self.last_alert = None;
        Ok(())
    }

    /// 图标仅在本机内存缓存，不允许界面提交文件路径。匿名应用连图标也不保留。
    fn remember_icon(&mut self, key: &str, pid: u32) {
        if key.is_empty()
            || key.starts_with(':')
            || self.icons.len() >= 512
            || self.icons.contains_key(key)
            || self.prefs.rules.get(key).is_some_and(|r| r.hidden)
        {
            return;
        }
        self.icons.insert(key.into(), win::app_icon(pid, key));
    }

    /// 每秒采样，遇到时钟异常、磁盘故障等停止当前采集，保留最后一次可提交的批次。
    pub fn step(&mut self) -> Vec<String> {
        if !self.running() {
            return vec![];
        }
        match self.sample() {
            Ok(alerts) => alerts,
            Err(e) => {
                self.fault = Some(e.to_string());
                self.disconnect();
                vec![]
            }
        }
    }

    fn sample(&mut self) -> Result<Vec<String>> {
        let now = Local::now().timestamp();
        ensure!(
            now >= self.last_second,
            "系统时钟已回退，暂停采集以避免重复统计"
        );
        if now == self.last_second {
            return Ok(vec![]);
        }
        let generation = win::generation();
        if generation != self.generation || now - self.last_second > 4 {
            self.disconnect();
            self.generation = generation;
        }
        self.last_second = now;
        let (window, pid) = win::foreground(self.prefs.idle_minutes, now);
        self.display = Some(window.state);
        self.remember_icon(&window.app, pid);
        if now % 10 == 0 || self.rates.is_empty() {
            self.proxy = !win::proxy_ports().is_empty();
        }
        let frame = if self.prefs.network {
            self.client.tick()
        } else {
            Default::default()
        };
        let sample = Sample {
            at: now,
            tick: win::ticks(),
            window,
            adapters: win::adapters(),
            live: self.client.live(),
        };
        let mut names = HashMap::new();
        let mut events = Vec::new();
        self.speeds.clear();
        for row in frame.rows {
            if row.at > now || row.at < now - 30 {
                continue;
            }
            let app = names
                .entry((row.pid, row.at))
                .or_insert_with(|| win::name_at(row.pid, row.at));
            self.remember_icon(app, row.pid);
            *self.speeds.entry(self.prefs.mask(app)).or_default() += row.traffic;
            events.push(Flow {
                at: row.at,
                app: app.clone(),
                bytes: row.traffic,
            });
        }
        let bytes = self
            .sampler
            .observe(sample, events, frame.lost, &self.prefs);
        self.rates.push_back(RatePoint { at: now, bytes });
        while self.rates.front().is_some_and(|x| x.at <= now - 60) {
            self.rates.pop_front();
        }
        if now - self.last_flush >= 5 {
            self.flush()?;
            let budgets = self
                .store
                .budgets(today(self.prefs.day_start), &self.prefs)?;
            let alerts = self.store.reminders(&budgets, &self.prefs)?;
            if let Some(alert) = alerts.last() {
                self.last_alert = Some(alert.clone());
            }
            return Ok(alerts);
        }
        Ok(vec![])
    }

    /// 托盘使用轻量汇总查询，不打开主窗口，也不读取整份应用明细。
    pub fn tooltip(&self) -> Result<String> {
        if self.fault.is_some() {
            return Ok("Ttg · 采集已停，请打开主窗口检查".into());
        }
        if !self.prefs.started {
            return Ok("Ttg · 等待首次设置".into());
        }
        let day = today(self.prefs.day_start);
        let period = Period::new(day, day, self.prefs.day_start)?;
        let (screen, bytes) = self.store.summary(period.span)?;
        let state = if self.running() {
            "正在记录"
        } else {
            "已暂停"
        };
        let traffic = bytes.map_or("—".into(), |b| format!("{:.1} MiB", b as f64 / 1048576.0));
        Ok(format!(
            "Ttg · {state}\n今日屏幕 {}h {:02}m · {traffic}",
            screen / 3600,
            screen / 60 % 60
        ))
    }
}
