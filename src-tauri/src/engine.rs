//! 后台单写者。托盘、窗口和系统事件共享同一份数据，关闭 WebView 不影响采集。
use anyhow::{Result, ensure};
use chrono::Local;
use serde::Serialize;
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    os::windows::io::OwnedHandle,
    path::PathBuf,
    sync::Arc,
};
use ttg_core::*;
use ttg_storage::Store;
use ttg_windows::{
    self as win,
    browser::{BrowserProbe, Reading},
    pipe::Client,
};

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
    pub web_status: &'static str,
    pub last_web: Option<i64>,
    pub display: Option<Presence>,
    pub error: Option<String>,
    pub rates: VecDeque<RatePoint>,
    pub apps: BTreeMap<String, Channels>,
    pub app_rate_seconds: i64,
    pub proxy: bool,
    pub today: String,
    pub now: i64,
    pub last_alert: Option<String>,
    pub updates: crate::updates::Status,
}

pub struct Engine {
    pub store: Store,
    pub updates: crate::updates::Checks,
    pub folder: PathBuf,
    pub prefs: Settings,
    pub legacy: PathBuf,
    pub sampler: Sampler,
    guard: Option<OwnedHandle>,
    client: Client,
    browser: BrowserProbe,
    web_salt: [u8; 32],
    web_status: &'static str,
    last_web: Option<i64>,
    rates: VecDeque<RatePoint>,
    pub icons: Arc<HashMap<String, Option<String>>>,
    display: Option<Presence>,
    fault: Option<String>,
    generation: u64,
    last_second: i64,
    last_flush: i64,
    last_alert: Option<String>,
    proxy_ports: Vec<u16>,
    proxy_checked: i64,
}

impl Engine {
    /// 0.2.0 起沿用同一数据库。仅在引导中用户主动选择后才读取独立的 0.1.x 旧库。
    pub fn open(folder: PathBuf) -> Result<Self> {
        std::fs::create_dir_all(&folder)?;
        let store = Store::open(&folder.join("usage.db"))?;
        let prefs = store.settings()?;
        let web_salt = store.web_salt()?;
        let legacy = folder.parent().unwrap_or(&folder).join("usage.db");
        let mut engine = Self {
            updates: crate::updates::Checks::load(&store),
            store,
            prefs,
            folder,
            legacy,
            guard: None,
            sampler: Sampler::default(),
            client: Client::default(),
            browser: BrowserProbe::default(),
            web_salt,
            web_status: "waiting",
            last_web: None,
            rates: VecDeque::new(),
            icons: Arc::default(),
            display: None,
            fault: None,
            generation: win::generation(),
            last_second: 0,
            last_flush: 0,
            last_alert: None,
            proxy_ports: Vec::new(),
            proxy_checked: 0,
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
        } else if self.client.waiting() || self.client.diagnostic().is_none() {
            "connecting"
        } else {
            "offline"
        };
        let (app_rate_seconds, apps) = self.sampler.app_rates();
        Live {
            recording: self.running(),
            started: self.prefs.started,
            network,
            network_error: self.client.diagnostic().map(str::to_owned),
            web_status: if self.prefs.web.mode == WebMode::Off {
                "off"
            } else if !self.running() {
                "paused"
            } else {
                self.web_status
            },
            last_web: self.last_web,
            display: self.display,
            error: self.fault.clone(),
            rates: self.rates.clone(),
            apps,
            app_rate_seconds,
            proxy: !self.proxy_ports.is_empty(),
            today: today(self.prefs.day_start).to_string(),
            now: Local::now().timestamp(),
            last_alert: self.last_alert.clone(),
            updates: self.updates.status(&self.prefs),
        }
    }

    /// 未写入成功的批次留在内存，避免重试时二次累计。
    pub fn flush(&mut self) -> Result<()> {
        self.store.write(&self.sampler.pending)?;
        self.sampler.pending = Batch::default();
        self.last_flush = Local::now().timestamp();
        Ok(())
    }

    /// 仅清空网页基线和识别状态，不干扰应用计时与流量曲线。
    fn reset_browser(&mut self) {
        self.browser.reset();
        self.sampler.reset_page();
        self.web_status = "waiting";
        self.last_web = None;
    }

    fn disconnect(&mut self) {
        self.reset_browser();
        self.client.reset();
        self.sampler.reset();
        self.display = None;
        self.proxy_ports.clear();
        self.proxy_checked = 0;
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
        self.updates.apply(&settings);
        if reset {
            self.disconnect();
        } else if self.prefs.web != settings.web {
            self.reset_browser();
        }
        if privacy {
            self.icons = Arc::default();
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

    /// 修复服务后仅重连管道。保留暂停状态、屏幕、网卡基线和过去一分钟的曲线。
    pub fn reconnect_network(&mut self) {
        self.client.reset();
        self.sampler.reset_network();
        self.proxy_checked = 0;
    }

    /// 分应用服务故障不应重新初始化桌面采集器。
    pub fn retry(&mut self) -> Result<()> {
        if self.running() {
            self.reconnect_network();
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
        self.icons = Arc::default();
        self.last_second = 0;
        self.last_alert = None;
        Ok(())
    }

    /// 清理前同步内存批次，随后丢弃网页基线，防止下一次采样重放清理前的时间。
    pub fn clear_web(&mut self, host: Option<&str>) -> Result<()> {
        self.flush()?;
        self.store.clear_web(host)?;
        self.reset_browser();
        Ok(())
    }

    /// 只将脱敏后的当前结果交给计时器。前台回到 Ttg 后仍能看到上一次识别状态。
    fn current_page(&mut self, window: &Window, pid: u32, now: i64) -> Option<WebPage> {
        if !window.state.lit() || !can_read_browser(&self.prefs, &window.app) {
            return None;
        }
        // 空闲时在调用 UI 自动化之前退出，避免读取标题、地址或启动额外的 COM 工作线程。
        if !self.prefs.web.records(window.state) {
            self.web_status = "inactive";
            return None;
        }
        self.web_status = match self
            .browser
            .read(&self.prefs, &window.app, pid, &self.web_salt)
        {
            Reading::Page(page) => {
                self.last_web = Some(now);
                self.web_status = "observed";
                return Some(page);
            }
            Reading::Skipped => "skipped",
            Reading::Unavailable => "unavailable",
            Reading::Waiting => "waiting",
        };
        None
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
        // 查询只持有不可变快照。仅少数与新图标写入重叠的查询需要复制一次缓存。
        Arc::make_mut(&mut self.icons).insert(key.into(), win::app_icon(pid, key));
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
        let frame = if self.prefs.network {
            // 不按整秒取模，跳过一次采样也能在下一次及时发现系统显式代理切换。
            if now - self.proxy_checked >= 2 {
                self.proxy_ports = win::proxy_ports();
                self.proxy_checked = now;
            }
            self.client.tick(now, &self.proxy_ports)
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
        if let Some(start) = self.client.confirmed_start() {
            self.sampler.confirm_network(start);
        }
        let mut names = HashMap::new();
        let mut events = Vec::with_capacity(frame.rows.len());
        for row in frame.rows {
            if row.at > now || row.at < now - 30 {
                continue;
            }
            let app = names
                .entry(row.pid)
                .or_insert_with(|| win::ProcessIdentity::read(row.pid))
                .name_at(row.at);
            self.remember_icon(app, row.pid);
            events.push(Flow {
                at: row.at,
                app: app.into(),
                bytes: row.traffic,
            });
        }
        let page = self.current_page(&sample.window, pid, now);
        let bytes = self
            .sampler
            .observe_page(sample, events, frame.lost, &self.prefs, page);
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

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    /// 全部输入为测试样本。测试不启动真实采集，不写系统设置，不使用用户数据目录。
    fn pending(engine: &mut Engine) {
        engine.sampler.pending.activities.push(Activity {
            start: 120,
            end: 145,
            window: Window::new(Some(true), Some(0), 5, "editor".into()),
        });
        engine.sampler.pending.minutes.insert(
            120,
            Minute {
                bytes: Bytes { rx: 45, tx: 10 },
                observed: 25,
                device: 25,
                ..Minute::default()
            },
        );
    }

    #[test]
    fn first_run_waits_for_explicit_choice() -> Result<()> {
        let root = tempdir()?;
        let mut engine = Engine::open(root.path().join("v2"))?;
        assert!(!engine.live().started);
        assert!(!engine.live().recording);
        assert!(engine.toggle().is_err());
        assert!(engine.step().is_empty());
        assert!(engine.sampler.pending.is_empty());
        assert_eq!(engine.store.last_end()?, 0);
        Ok(())
    }

    /// 构造一段有实际收发的完整窗口，保留原测试批次，验证重连和隐藏能清空实时缓存。
    fn seed_rate(engine: &mut Engine) {
        let pending = std::mem::take(&mut engine.sampler.pending);
        for at in 140..=143 {
            let sample = Sample {
                at,
                tick: at * 1000,
                window: Window::new(Some(true), Some(0), 5, "editor".into()),
                adapters: Default::default(),
                live: true,
            };
            let event = Flow {
                at,
                app: "editor".into(),
                bytes: Channels {
                    direct: Bytes { rx: 16, tx: 32 },
                    ..Channels::default()
                },
            };
            engine
                .sampler
                .observe(sample, vec![event], 0, &engine.prefs);
        }
        assert_eq!(engine.live().apps["editor"].direct.rx, 16);
        engine.sampler.pending = pending;
    }

    #[test]
    fn service_repair_preserves_user_controls_and_device_history() -> Result<()> {
        let root = tempdir()?;
        let mut engine = Engine::open(root.path().join("v2"))?;
        for enabled in [false, true] {
            engine.configure(Settings {
                started: true,
                paused: true,
                network: enabled,
                ..Settings::default()
            })?;
            let bytes = Bytes { rx: 101, tx: 47 };
            engine.rates.push_back(RatePoint {
                at: 45,
                bytes: Some(bytes),
            });
            seed_rate(&mut engine);
            engine.reconnect_network();
            let live = engine.live();
            assert!(!live.recording && live.apps.is_empty());
            assert_eq!(live.network, if enabled { "paused" } else { "disabled" });
            assert_eq!(live.rates.back().unwrap().bytes, Some(bytes));
            assert!(engine.store.settings()?.paused);
            assert_eq!(engine.store.settings()?.network, enabled);
        }
        Ok(())
    }

    #[test]
    fn close_flushes_once_and_reopens_paused() -> Result<()> {
        let root = tempdir()?;
        let folder = root.path().join("v2");
        let mut engine = Engine::open(folder.clone())?;
        engine.configure(Settings {
            started: true,
            paused: true,
            ..Settings::default()
        })?;
        pending(&mut engine);
        engine.stop()?;
        engine.stop()?;
        drop(engine);
        let mut engine = Engine::open(folder)?;
        assert!(engine.live().started);
        assert_eq!(engine.live().network, "paused");
        assert!(engine.step().is_empty());
        assert_eq!(
            engine.store.summary(Span { start: 0, end: 180 })?,
            (25, Some(55))
        );
        Ok(())
    }

    #[test]
    fn anonymize_removes_live_name_and_cached_icon() -> Result<()> {
        let root = tempdir()?;
        let mut engine = Engine::open(root.path().join("v2"))?;
        pending(&mut engine);
        Arc::make_mut(&mut engine.icons).insert("editor".into(), Some("test".into()));
        seed_rate(&mut engine);
        engine.last_alert = Some("editor".into());
        let mut prefs = engine.prefs.clone();
        prefs.rules.insert(
            "editor".into(),
            Rule {
                hidden: true,
                ..Rule::default()
            },
        );
        engine.configure(prefs)?;
        assert!(engine.live().apps.is_empty());
        assert!(engine.live().last_alert.is_none());
        assert!(engine.icons.is_empty());
        assert_eq!(engine.store.last_end()?, 145);
        Ok(())
    }

    #[test]
    fn failed_commit_keeps_pending_batch() -> Result<()> {
        let root = tempdir()?;
        let mut engine = Engine::open(root.path().join("v2"))?;
        pending(&mut engine);
        engine.sampler.pending.minutes.get_mut(&120).unwrap().device = 26;
        assert!(engine.flush().is_err());
        assert_eq!(engine.store.last_end()?, 0);
        assert_eq!(engine.sampler.pending.activities.len(), 1);
        engine.sampler.pending.minutes.get_mut(&120).unwrap().device = 25;
        engine.flush()?;
        assert_eq!(engine.store.last_end()?, 145);
        assert!(engine.sampler.pending.is_empty());
        Ok(())
    }

    #[test]
    fn clear_never_replays_a_previously_pending_batch() -> Result<()> {
        let root = tempdir()?;
        let mut engine = Engine::open(root.path().join("v2"))?;
        pending(&mut engine);
        engine.prefs.paused = false;
        assert!(engine.clear().is_err());
        engine.prefs.paused = true;
        engine.clear()?;
        engine.stop()?;
        assert!(engine.sampler.pending.is_empty());
        assert_eq!(engine.store.last_end()?, 0);
        assert_eq!(
            engine.store.summary(Span { start: 0, end: 180 })?,
            (0, None)
        );
        Ok(())
    }
}
