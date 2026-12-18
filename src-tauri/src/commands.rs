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
use ttg_core::{Period, Report, Settings, export, today};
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
        startup_blocked: startup::blocked(),
        startup_unavailable,
        version: env!("CARGO_PKG_VERSION"),
    })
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

/// 数据查询只接受日期和应用短名。统计规则和历史对比均由 Rust 统一计算。
fn read(engine: MutexGuard<'_, Engine>, query: &Query) -> Result<Data> {
    // 同时截取已落盘和待提交的两部分；释放写锁后再聚合，避免长查询中断采集。
    let reader = engine.store.reader()?;
    let pending = engine.sampler.pending.clone();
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
) -> Response<()> {
    let mut s = lock(&state)?;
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

#[tauri::command]
pub fn toggle(state: State<'_, AppState>) -> Response<()> {
    lock(&state)?.toggle().map_err(error)
}

#[tauri::command]
pub fn retry(state: State<'_, AppState>) -> Response<()> {
    lock(&state)?.retry().map_err(error)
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

#[tauri::command]
pub async fn clear_history(app: AppHandle) -> Response<bool> {
    tauri::async_runtime::spawn_blocking(move || {
        let approved = app.dialog()
            .message("将永久清除新版的使用记录、流量和提醒历史，保留设置。建议先备份，旧版数据不会被修改。")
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
