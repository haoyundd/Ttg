//! WebView 只调用白名单命令。备份、导出和清空确认始终由 Rust 发起系统对话框。
use crate::{
    AppState,
    engine::{Engine, Live},
};
use anyhow::{Result, ensure};
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs::OpenOptions, io::Write, sync::MutexGuard};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
use ttg_core::{Batch, Period, Report, Settings, export, today};
use ttg_storage::Budget;
use ttg_windows::startup;

type Response<T> = std::result::Result<T, String>;
pub fn lock(state: &AppState) -> Response<MutexGuard<'_, Engine>> {
    state
        .lock()
        .map_err(|_| "统计线程异常，请重新启动 Ttg".into())
}
fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    prefs: Settings,
    autostart: bool,
    can_import: bool,
    has_upgrade_backup: bool,
    startup_blocked: bool,
    startup_unavailable: bool,
    version: &'static str,
}

#[tauri::command]
pub fn config(state: State<'_, AppState>) -> Response<Config> {
    let s = lock(&state)?;
    let can_import = s.legacy.is_file() && s.store.can_import().map_err(error)?;
    // 受单位策略限制时，用户仍能查看统计、编辑规则或启动不含自启的采集。
    let current = startup::enabled();
    let startup_unavailable = current.is_err();
    let autostart = current.is_ok_and(|value| !s.prefs.started || value);
    Ok(Config {
        prefs: s.prefs.clone(),
        autostart,
        can_import,
        has_upgrade_backup: s.folder.join(ttg_storage::BACKUP_DIR).is_dir(),
        startup_blocked: startup::blocked(),
        startup_unavailable,
        version: env!("CARGO_PKG_VERSION"),
    })
}

/// 主动查看始终可用，无须授权自动检查。
#[tauri::command]
pub fn open_releases() -> Response<()> {
    ttg_windows::release::releases().map_err(error)
}

/// 升级后的首次选择只写更新偏好，不修改暂停状态、采样器或 Windows 自启项。
#[tauri::command]
pub fn choose_updates(state: State<'_, AppState>, enabled: bool) -> Response<()> {
    lock(&state)?.choose_updates(enabled).map_err(error)
}

/// 窗口确认已显示后再记为已读，避免托盘时丢掉提醒。
#[tauri::command]
pub fn acknowledge_update(state: State<'_, AppState>, version: String) -> Response<()> {
    lock(&state)?.acknowledge_update(&version).map_err(error)
}

/// 只接收经过后端核验的版本号。打开外部浏览器时不占用采样锁。
#[tauri::command]
pub fn open_version(state: State<'_, AppState>, version: String) -> Response<()> {
    if !lock(&state)?.updates.announced(&version) {
        return Err("版本提醒已变化，请从设置查看新版".into());
    }
    ttg_windows::release::version(&version).map_err(error)
}

/// 目录始终从后台当前账户的数据位置生成。调用系统外壳前释放采样锁。
#[tauri::command]
pub fn open_upgrade_backups(state: State<'_, AppState>) -> Response<()> {
    let folder = lock(&state)?.folder.join(ttg_storage::BACKUP_DIR);
    ttg_windows::release::backups(&folder).map_err(error)
}

#[tauri::command]
pub fn live(state: State<'_, AppState>) -> Response<Live> {
    Ok(lock(&state)?.live())
}

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Query {
    first: NaiveDate,
    last: NaiveDate,
    app: Option<String>,
    timeline: bool,
    compare: bool,
}
#[derive(Serialize)]
pub struct Data {
    report: Report,
    previous: Option<ttg_core::Totals>,
    budgets: Vec<Budget>,
    icons: HashMap<String, String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebData {
    has_web: bool,
    web: Vec<ttg_storage::WebStat>,
}

/// 数据查询只接受日期和应用短名。统计规则和历史对比均由 Rust 统一计算。
fn read(engine: MutexGuard<'_, Engine>, query: &Query) -> Result<Data> {
    // 同时截取已落盘和待提交的两部分；释放写锁后再聚合，避免长查询中断采集。
    let reader = engine.store.reader()?;
    let batch = &engine.sampler.pending;
    let pending = Batch {
        activities: batch.activities.clone(),
        minutes: batch.minutes.clone(),
        flows: batch.flows.clone(),
        visits: Vec::new(),
    };
    let prefs = engine.prefs.clone();
    let icon_cache = engine.icons.clone();
    drop(engine);
    let p = &prefs;
    let period = Period::new(query.first, query.last, p.day_start)?;
    let load =
        |span: &Period, timeline| reader.report(span, p, &pending, query.app.as_deref(), timeline);
    let report = load(&period, query.timeline)?;
    let previous = if query.compare {
        Some(load(&period.previous(p.day_start)?, false)?.total)
    } else {
        None
    };
    let budgets = reader.budgets(today(p.day_start), p)?;
    let icons = icon_cache
        .iter()
        .filter_map(|(key, img)| {
            if report.apps.contains_key(key) && p.mask(key) == *key {
                Some((key.clone(), img.clone()?))
            } else {
                None
            }
        })
        .collect();
    Ok(Data {
        report,
        previous,
        budgets,
        icons,
    })
}

/// 网站页单独读取一致性快照，长日期查询不扫描应用流量、不拷贝图标或计算额度。
fn read_web(engine: MutexGuard<'_, Engine>, first: NaiveDate, last: NaiveDate) -> Result<WebData> {
    let reader = engine.store.reader()?;
    let prefs = engine.prefs.clone();
    let pending = Batch {
        visits: engine.sampler.pending.visits.clone(),
        ..Batch::default()
    };
    drop(engine);
    let period = Period::new(first, last, prefs.day_start)?;
    Ok(WebData {
        has_web: !pending.visits.is_empty() || reader.has_web_history()?,
        web: reader.web_report(period.span, &prefs, &pending)?,
    })
}

/// 网站明细只能通过专门命令取得，普通报表和导出路径不接受网页开关。
#[tauri::command]
pub async fn web_report(app: AppHandle, first: NaiveDate, last: NaiveDate) -> Response<WebData> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        read_web(lock(&state)?, first, last).map_err(error)
    })
    .await
    .map_err(error)?
}

#[tauri::command]
pub async fn report(app: AppHandle, query: Query) -> Response<Data> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let s = lock(&state)?;
        read(s, &query).map_err(error)
    })
    .await
    .map_err(error)?
}

/// 只有用户主动保存时才写自启项。存储失败会恢复原来的自启状态。
#[tauri::command]
pub fn configure(
    state: State<'_, AppState>,
    mut prefs: Settings,
    autostart: Option<bool>,
    auto_updates: Option<bool>,
) -> Response<()> {
    let mut s = lock(&state)?;
    // 常规设置、首次开始与应用改名都不具有修改网页授权的语义。
    prefs.web = s.prefs.web.clone();
    prefs.auto_updates = update_choice(&s.prefs, auto_updates);
    prefs.validate().map_err(error)?;
    if !prefs.started {
        return Err("请先完成首次设置".into());
    }
    // 保存应用规则时不允许较早的页面快照覆盖托盘刚刚执行的暂停。
    if s.prefs.started {
        prefs.paused = s.prefs.paused;
    }
    if prefs.recording() {
        s.claim().map_err(error)?;
    }
    let mut rollback = None;
    if let Some(wanted) = autostart {
        let before = startup::enabled().map_err(error)?;
        if before != wanted {
            startup::set(wanted).map_err(error)?;
            rollback = Some(before);
        }
    }
    if let Err(e) = s.configure(prefs) {
        if let Some(before) = rollback {
            startup::set(before).map_err(|failure| format!("{e}，自启项恢复失败 {failure}"))?;
        }
        return Err(error(e));
    }
    Ok(())
}

/// 隐私开关需要单独的显式参数。普通规则保存即使携带早先的偏好快照也不能恢复联网。
fn update_choice(current: &Settings, choice: Option<bool>) -> Option<bool> {
    if current.started {
        choice.or(current.auto_updates)
    } else {
        Some(choice.unwrap_or(false))
    }
}

/// 网站授权只能由单独的设置对话框提交，不读写系统启动项。
#[tauri::command]
pub fn configure_web(state: State<'_, AppState>, web: ttg_core::WebSettings) -> Response<()> {
    let mut s = lock(&state)?;
    if !s.prefs.started {
        return Err("请先完成首次设置".into());
    }
    let next = Settings {
        web,
        ..s.prefs.clone()
    };
    s.configure(next).map_err(error)
}

#[tauri::command]
pub fn toggle(state: State<'_, AppState>) -> Response<()> {
    lock(&state)?.toggle().map_err(error)
}

#[tauri::command]
pub fn retry(state: State<'_, AppState>) -> Response<()> {
    lock(&state)?.retry().map_err(error)
}

/// 只读检查由用户打开设置或流量页触发，磁盘校验不占用每秒采样的锁。
#[tauri::command]
pub async fn network_service_status() -> Response<ttg_windows::network_setup::Status> {
    tauri::async_runtime::spawn_blocking(ttg_windows::network_setup::status)
        .await
        .map_err(error)
}

/// 安装和修复共用唯一入口。前端没有传递命令、路径或权限选项的能力。
#[tauri::command]
pub async fn repair_network_service(app: AppHandle) -> Response<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        if !lock(&state)?.prefs.started {
            return Err("请先完成首次设置".into());
        }
        // 等待 UAC 确认期间允许用户暂停记录，返回后不改变暂停、开关或其他偏好。
        ttg_windows::network_setup::install_or_repair().map_err(error)?;
        lock(&state)?.reconnect_network();
        Ok(())
    })
    .await
    .map_err(error)?
}

#[tauri::command]
pub async fn adopt_legacy(app: AppHandle) -> Response<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let mut s = lock(&state)?;
        s.claim().map_err(error)?;
        let legacy = s.legacy.clone();
        s.prefs = s.store.import(&legacy).map_err(error)?;
        Ok(())
    })
    .await
    .map_err(error)?
}

/// 文件目标必须由用户通过系统对话框选择，只创建新文件。
#[tauri::command]
pub async fn save_file(app: AppHandle, query: Option<Query>) -> Response<bool> {
    tauri::async_runtime::spawn_blocking(move || -> Result<bool> {
        let (name, extension) = if let Some(q) = &query {
            (format!("Ttg-{}-{}.csv", q.first, q.last), "csv")
        } else {
            (
                format!("Ttg-{}.db", chrono::Local::now().format("%Y%m%d-%H%M%S")),
                "db",
            )
        };
        let Some(file) = app
            .dialog()
            .file()
            .add_filter(extension, &[extension])
            .set_file_name(name)
            .blocking_save_file()
        else {
            return Ok(false);
        };
        let path = file.into_path()?;
        ensure!(
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(extension)),
            "请选择 .{extension} 文件"
        );
        let state = app.state::<AppState>();
        let mut s = state.lock().map_err(|_| anyhow::anyhow!("无法访问数据"))?;
        if let Some(q) = query {
            let prefs = s.prefs.clone();
            let report = read(s, &q)?.report;
            let csv = export(&report, &prefs);
            let mut output = OpenOptions::new().create_new(true).write(true).open(path)?;
            output.write_all(csv.as_bytes())?;
            output.sync_all()?;
        } else {
            s.flush()?;
            let reader = s.store.reader()?;
            drop(s);
            reader.backup(&path)?;
        }
        Ok(true)
    })
    .await
    .map_err(error)?
    .map_err(error)
}

/// 删除范围必须在原生确认窗中明确显示，参数错误不得回退为全部删除。
#[tauri::command]
pub async fn clear_web(app: AppHandle, host: Option<String>) -> Response<bool> {
    tauri::async_runtime::spawn_blocking(move||{
        let scope=match host.as_deref(){
            Some(value) if ttg_core::domain(value).as_deref()==Some(value)=>value,
            Some(_)=>return Err("无效的网站域名".to_string()),
            None=>"全部网站",
        };
        let approved=app.dialog()
            .message(format!("将永久删除「{scope}」所有日期的网页标题和网站统计。应用时间、流量和已有备份不受影响。继续记录时会产生新数据。"))
            .title("清除网站记录？")
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom("永久清除".into(),"取消".into()))
            .blocking_show();
        if !approved {return Ok(false)}
        let state=app.state::<AppState>();
        lock(&state)?.clear_web(host.as_deref()).map_err(error)?;
        Ok(true)
    }).await.map_err(error)?
}

#[tauri::command]
pub async fn clear_history(app: AppHandle) -> Response<bool> {
    tauri::async_runtime::spawn_blocking(move || {
        let approved = app.dialog()
            .message("将永久清除当前数据库的应用、网站、流量和提醒历史。设置、独立备份和 0.1.x 原库将保留。")
            .title("清空全部历史？")
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom("永久清除".into(), "取消".into()))
            .blocking_show();
        if !approved {
            return Ok(false);
        }
        let state = app.state::<AppState>();
        lock(&state)?.clear().map_err(error)?;
        Ok(true)
    })
    .await
    .map_err(error)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use ttg_core::{Adapters, Presence, Sample, WebMode, WebPage, Window};

    #[test]
    fn only_explicit_update_choices_override_saved_preferences() {
        let mut prefs = Settings::default();
        assert_eq!(update_choice(&prefs, None), Some(false));
        assert_eq!(update_choice(&prefs, Some(true)), Some(true));
        prefs.started = true;
        assert_eq!(update_choice(&prefs, None), None);
        prefs.auto_updates = Some(false);
        assert_eq!(update_choice(&prefs, None), Some(false));
        assert_eq!(update_choice(&prefs, Some(true)), Some(true));
        prefs.auto_updates = Some(true);
        assert_eq!(update_choice(&prefs, Some(false)), Some(false));
        assert_eq!(update_choice(&prefs, None), Some(true));
    }
    /// 只向临时库提供构造样本，不获取真实前台窗口、系统自启或采集互斥量。
    #[test]
    fn web_report_is_opt_in_and_erased_history_cannot_reappear() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut engine = Engine::open(dir.path().join("v2"))?;
        assert_eq!(engine.live().web_status, "off");
        engine.prefs.started = true;
        engine.prefs.paused = false;
        engine.prefs.web.mode = WebMode::Pages;
        engine.store.save_settings(&engine.prefs)?;
        let day = today(0);
        let start = Period::new(day, day, 0)?.span.start;
        let sample = |offset: i64| Sample {
            at: start + offset,
            tick: offset * 1000,
            window: Window {
                app: "chrome".into(),
                state: Presence::Active,
            },
            adapters: Adapters::default(),
            live: false,
        };
        let page = WebPage::identify(
            "desk.test/path?secret=1",
            "My document",
            &engine.prefs.web,
            &engine.store.web_salt()?,
        )
        .unwrap();
        for i in 0..=2 {
            engine
                .sampler
                .observe_page(sample(i), vec![], 0, &engine.prefs, Some(page.clone()));
        }
        let state = AppState::new(engine);
        let query = Query {
            first: day,
            last: day,
            app: None,
            timeline: true,
            compare: false,
        };
        let normal = read(state.lock().unwrap(), &query)?;
        let prefs = state.lock().unwrap().prefs.clone();
        let csv = export(&normal.report, &prefs);
        let payload = serde_json::to_value(&normal)?;
        assert!(payload.get("web").is_none() && payload.get("hasWeb").is_none());
        assert_eq!(normal.report.total.screen, 2);
        assert!(csv.contains("chrome"));
        for text in ["desk.test", "My document", "secret=1"] {
            assert!(!csv.contains(text));
            assert!(!serde_json::to_string(&normal)?.contains(text));
            assert!(!serde_json::to_string(&state.lock().unwrap().live())?.contains(text));
        }
        let detailed = read_web(state.lock().unwrap(), day, day)?;
        assert_eq!(detailed.web[0].screen, 2);
        let payload = serde_json::to_value(&detailed)?;
        assert!(payload.get("report").is_none() && payload.get("icons").is_none());
        assert_eq!(payload.as_object().unwrap().len(), 2);
        assert!(detailed.has_web);
        {
            let mut engine = state.lock().unwrap();
            engine.clear_web(Some("desk.test"))?;
            engine
                .sampler
                .observe_page(sample(3), vec![], 0, &prefs, None);
            engine.flush()?;
        }
        let cleared = read_web(state.lock().unwrap(), day, day)?;
        assert!(cleared.web.is_empty());
        assert!(!cleared.has_web);
        assert_eq!(read(state.lock().unwrap(), &query)?.report.total.screen, 3);
        Ok(())
    }
}
