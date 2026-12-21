//! 与采样线程完全分离的可选更新检查。网络调用只拿到固定查询函数，接触不到统计数据。
use crate::{AppState, engine::Engine};
use anyhow::{Result, ensure};
use chrono::Utc;
use serde::Serialize;
use std::{thread, time::Duration};
use tauri::{AppHandle, Manager};
use ttg_core::{
    Settings,
    updates::{Release, UpdateLog},
};
use ttg_storage::Store;

pub struct Checks {
    log: Option<UpdateLog>,
    in_flight: Option<i64>,
}

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    attempted: Option<i64>,
    checking: bool,
    succeeded: bool,
    unavailable: bool,
    pending: Option<Release>,
}

/// 联网许可与是否暂停使用统计相互独立，首次引导未完成时一律禁止。
fn allowed(prefs: &Settings) -> bool {
    prefs.started && prefs.auto_updates == Some(true)
}

impl Checks {
    /// 缓存损坏不会导致主程序无法启动，也不能绕过请求限频。
    pub fn load(store: &Store) -> Self {
        Self {
            log: store.update_log().ok(),
            in_flight: None,
        }
    }

    /// 用户撤回后立刻废弃当前请求，即使随后又打开开关也不接收原响应。
    pub fn apply(&mut self, prefs: &Settings) {
        if !allowed(prefs) {
            self.in_flight = None;
            if let Some(log) = &mut self.log {
                log.dismiss();
            }
        }
    }

    /// 网络错误只以通用状态展示，不向界面传递外部响应或系统路径。
    pub fn status(&self, prefs: &Settings) -> Status {
        if !allowed(prefs) {
            return Status::default();
        }
        let Some(log) = &self.log else {
            return Status {
                unavailable: true,
                ..Status::default()
            };
        };
        Status {
            attempted: log.attempted,
            checking: self.in_flight.is_some(),
            succeeded: log.succeeded,
            unavailable: false,
            pending: log.pending().cloned(),
        }
    }

    /// 仅识别已核验过的版本，忽略前端提供的其他值。
    pub fn announced(&self, version: &str) -> bool {
        self.log.as_ref().is_some_and(|log| log.announced(version))
    }

    /// 更新请求时间、检查结果与已读状态统一先落库。若存储不可用，停止本次运行的后台请求。
    fn persist(&mut self, store: &Store, next: UpdateLog) -> Result<()> {
        if let Err(error) = store.save_update_log(&next) {
            self.log = None;
            return Err(error);
        }
        self.log = Some(next);
        Ok(())
    }
}

impl Engine {
    /// 单独保存许可，不依赖采集服务、开机启动或旧版进程是否可用。
    pub fn choose_updates(&mut self, enabled: bool) -> Result<()> {
        ensure!(self.prefs.started, "请先完成首次设置");
        let next = Settings {
            auto_updates: Some(enabled),
            ..self.prefs.clone()
        };
        self.store.save_settings(&next)?;
        self.updates.apply(&next);
        self.prefs = next;
        Ok(())
    }

    /// 已读状态只由真正显示提醒的窗口确认，退出前未展示的仍会保留。
    pub fn acknowledge_update(&mut self, version: &str) -> Result<()> {
        ensure!(allowed(&self.prefs), "自动检查已关闭");
        let mut log = self.updates.log.clone().unwrap_or_default();
        log.acknowledge(version)?;
        self.updates.persist(&self.store, log)
    }

    /// 先原子记录本次尝试。时间是限频标记，同时作为当前请求的标识。
    fn reserve_update(&mut self, now: i64) -> bool {
        if !allowed(&self.prefs) || self.updates.in_flight.is_some() {
            return false;
        }
        let Some(next) = self.updates.log.as_ref().and_then(|log| log.reserve(now)) else {
            return false;
        };
        if self.updates.persist(&self.store, next).is_err() {
            return false;
        }
        self.updates.in_flight = Some(now);
        true
    }

    /// 失败记录已在请求前写入。仅把仍有授权且没有过期的成功结果交给窗口。
    fn finish_update(&mut self, token: i64, response: Result<Release>) {
        if !allowed(&self.prefs) || self.updates.in_flight != Some(token) {
            return;
        }
        self.updates.in_flight = None;
        if let (Some(mut next), Ok(release)) = (self.updates.log.clone(), response) {
            next.complete(release);
            let _ = self.updates.persist(&self.store, next);
        }
    }
}

/// 网络等待期间明确释放引擎锁，允许用户并发撤回，也避免延误每秒采样。
fn check_once(state: &AppState, now: i64, fetch: impl FnOnce() -> Result<Release>) {
    {
        let Ok(mut engine) = state.lock() else { return };
        if !engine.reserve_update(now) {
            return;
        }
    }
    let result = fetch();
    if let Ok(mut engine) = state.lock() {
        engine.finish_update(now, result);
    }
}

/// 只有 GitHub 明示匿名额度用尽时才读一次官方发布页响应头。二次请求前复核本轮授权。
fn fetch_latest(
    state: &AppState,
    now: i64,
    api: impl FnOnce() -> Result<Option<Release>>,
    page: impl FnOnce() -> Result<Release>,
) -> Result<Release> {
    if let Some(release) = api()? {
        return Ok(release);
    }
    let permitted = state
        .lock()
        .is_ok_and(|engine| allowed(&engine.prefs) && engine.updates.in_flight == Some(now));
    ensure!(permitted, "已取消本轮检查");
    page()
}

/// 只启动一个低频工作线程，长时间休眠后只检查当前时刻，不补发错过的请求。
pub fn start(app: AppHandle) {
    thread::spawn(move || {
        loop {
            let state = app.state::<AppState>();
            let now = Utc::now().timestamp();
            check_once(&state, now, || {
                fetch_latest(
                    &state,
                    now,
                    ttg_windows::github::latest,
                    ttg_windows::github::latest_from_page,
                )
            });
            thread::sleep(Duration::from_secs(10));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// 临时库始终暂停，避免测试竞争用户的记录进程和真实系统设置。
    fn profile(path: &std::path::Path, choice: Option<bool>) -> AppState {
        let mut engine = Engine::open(path.into()).unwrap();
        let next = Settings {
            started: true,
            paused: true,
            auto_updates: choice,
            ..engine.prefs.clone()
        };
        engine.configure(next).unwrap();
        Mutex::new(engine)
    }

    /// 不依赖当前构建版本的未来版本样本。
    fn future() -> Release {
        Release {
            version: "999.0.0".into(),
            notes: "公开说明".into(),
        }
    }

    #[test]
    fn onboarding_missing_consent_and_failed_save_never_fetch() {
        let dir = tempfile::tempdir().unwrap();
        let state = Mutex::new(Engine::open(dir.path().into()).unwrap());
        assert!(state.lock().unwrap().choose_updates(true).is_err());
        check_once(&state, 1, || panic!("预览时不得联网"));
        let mut engine = state.lock().unwrap();
        let bad = Settings {
            started: true,
            auto_updates: Some(true),
            idle_minutes: 0,
            ..engine.prefs.clone()
        };
        assert!(engine.configure(bad).is_err());
        assert!(!engine.prefs.started);
        drop(engine);
        check_once(&state, 2, || panic!("保存失败不得联网"));
        drop(state);
        let upgraded = profile(dir.path(), None);
        check_once(&upgraded, 3, || panic!("静默登录不得联网"));
        upgraded.lock().unwrap().choose_updates(false).unwrap();
        check_once(&upgraded, 4, || panic!("拒绝时不得联网"));
        assert!(upgraded.lock().unwrap().prefs.paused);
    }

    #[test]
    fn disabled_during_fetch_ignores_late_result_and_preserves_throttling() {
        let dir = tempfile::tempdir().unwrap();
        let state = profile(dir.path(), Some(true));
        let mut calls = 0;
        check_once(&state, 100, || {
            calls += 1;
            let mut engine = state.try_lock().expect("网络调用必须释放采样锁");
            assert!(engine.live().updates.checking);
            assert!(!engine.reserve_update(100_000));
            engine.choose_updates(false)?;
            engine.choose_updates(true)?;
            Ok(future())
        });
        assert_eq!(calls, 1);
        assert!(state.lock().unwrap().live().updates.pending.is_none());
        check_once(&state, 101, || panic!("不能反复请求"));
        state.lock().unwrap().choose_updates(false).unwrap();
        drop(state);
        let state = Mutex::new(Engine::open(dir.path().into()).unwrap());
        check_once(&state, 200_000, || panic!("重启也要遵循撤回选择"));
    }

    /// 普通成功、离线和撤销授权都不能触发额外的网络操作。
    #[test]
    fn only_confirmed_rate_limit_with_consent_reads_page() {
        let dir = tempfile::tempdir().unwrap();
        let state = profile(dir.path(), Some(true));
        check_once(&state, 1, || {
            fetch_latest(&state, 1, || Ok(Some(future())), || panic!("已有说明"))
        });
        assert!(state.lock().unwrap().live().updates.succeeded);
        check_once(&state, 86_401, || {
            fetch_latest(
                &state,
                86_401,
                || anyhow::bail!("离线"),
                || panic!("离线禁止重试"),
            )
        });
        assert!(!state.lock().unwrap().live().updates.succeeded);
        check_once(&state, 172_801, || {
            fetch_latest(
                &state,
                172_801,
                || {
                    let mut engine = state.try_lock().unwrap();
                    engine.choose_updates(false)?;
                    engine.choose_updates(true)?;
                    Ok(None)
                },
                || panic!("授权已撤销"),
            )
        });
        assert!(state.lock().unwrap().live().updates.pending.is_none());
        let mut requests = 0;
        check_once(&state, 259_201, || {
            fetch_latest(
                &state,
                259_201,
                || Ok(None),
                || {
                    assert!(state.try_lock().is_ok());
                    requests += 1;
                    Ok(Release {
                        notes: String::new(),
                        ..future()
                    })
                },
            )
        });
        check_once(&state, 259_202, || panic!("同一天不得再次检查"));
        assert_eq!(requests, 1);
        let status = state.lock().unwrap().live().updates;
        assert!(status.succeeded && status.pending.unwrap().notes.is_empty());
    }

    #[test]
    fn failure_waits_a_day_and_tray_pending_survives_restart_until_visible() {
        let dir = tempfile::tempdir().unwrap();
        let state = profile(dir.path(), Some(true));
        let mut calls = 0;
        check_once(&state, 20, || {
            calls += 1;
            anyhow::bail!("模拟离线")
        });
        assert!(!state.lock().unwrap().live().updates.succeeded);
        drop(state);
        let state = Mutex::new(Engine::open(dir.path().into()).unwrap());
        check_once(&state, 86_419, || panic!("过早重试"));
        check_once(&state, 86_420, || {
            calls += 1;
            Ok(future())
        });
        assert_eq!(calls, 2);
        drop(state);
        let state = Mutex::new(Engine::open(dir.path().into()).unwrap());
        let mut engine = state.lock().unwrap();
        assert_eq!(engine.live().updates.pending, Some(future()));
        assert!(engine.acknowledge_update("1.2.3").is_err());
        engine.acknowledge_update("999.0.0").unwrap();
        assert!(engine.updates.announced("999.0.0"));
        assert!(!engine.updates.announced("https://example.org"));
        drop(engine);
        drop(state);
        let state = Mutex::new(Engine::open(dir.path().into()).unwrap());
        check_once(&state, 200_000, || Ok(future()));
        assert!(state.lock().unwrap().live().updates.pending.is_none());
    }
}
