#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod engine;
mod shell;
mod updates;
#[cfg(all(test, feature = "custom-protocol"))]
mod webview_test;

use engine::Engine;
use std::{
    sync::Mutex,
    thread,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager, RunEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
use tauri_plugin_notification::NotificationExt;
type AppState = Mutex<Engine>;

/// 与 WebView 解耦的单采样线程。按单调时钟调度，休眠唤醒时不回放积压的采样。
fn start_sampler(handle: AppHandle) {
    ttg_windows::listen();
    thread::spawn(move || {
        let mut next = Instant::now();
        let mut last_title = String::new();
        let mut last_toggle = String::new();
        let mut refresh = 0;
        loop {
            let (alerts, title, toggle) = {
                let state = handle.state::<AppState>();
                let Ok(mut engine) = state.lock() else {
                    return;
                };
                let alerts = engine.step();
                let toggle = if !engine.prefs.started {
                    "首次设置"
                } else if engine.running() {
                    "暂停记录"
                } else {
                    "继续记录"
                };
                let title = if refresh == 0 || last_toggle != toggle {
                    engine.tooltip().ok()
                } else {
                    None
                };
                (alerts, title, toggle)
            };
            if let Some(title) = title
                && title != last_title
            {
                if let Some(tray) = handle.tray_by_id("usage") {
                    let _ = tray.set_tooltip(Some(&title));
                }
                let _ = handle
                    .state::<shell::TrayMenu>()
                    .summary
                    .set_text(title.replace('\n', "  "));
                last_title = title;
            }
            if toggle != last_toggle {
                let _ = handle.state::<shell::TrayMenu>().toggle.set_text(toggle);
                last_toggle = toggle.into();
            }
            if !alerts.is_empty() {
                let _ = handle
                    .notification()
                    .builder()
                    .title("Ttg · 使用提醒")
                    .body(alerts.join("\n"))
                    .show();
            }
            refresh = (refresh + 1) % 15;
            next += Duration::from_secs(1);
            let now = Instant::now();
            if next <= now {
                next = now + Duration::from_secs(1);
            }
            thread::sleep(next.saturating_duration_since(now));
        }
    });
}

fn main() {
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _| {
            if !args.iter().any(|s| s == "--background") {
                shell::reopen(app);
            }
        }))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            commands::config,
            commands::open_releases,
            commands::choose_updates,
            commands::acknowledge_update,
            commands::open_version,
            commands::open_upgrade_backups,
            commands::live,
            commands::report,
            commands::web_report,
            commands::configure,
            commands::configure_web,
            commands::toggle,
            commands::retry,
            commands::network_service_status,
            commands::repair_network_service,
            commands::adopt_legacy,
            commands::save_file,
            commands::clear_web,
            commands::clear_history
        ])
        .setup(|app| {
            let path = app
                .path()
                .local_data_dir()?
                .join("Ttg")
                .join(if cfg!(debug_assertions) {
                    "development"
                } else {
                    "v2"
                });
            let engine = match Engine::open(path) {
                Ok(e) => e,
                Err(e) => {
                    app.dialog()
                        .message(format!("无法打开本地数据库，未重置数据。\n{e}"))
                        .title("Ttg 启动失败")
                        .kind(MessageDialogKind::Error)
                        .blocking_show();
                    return Err(e.into());
                }
            };
            let show = !std::env::args().any(|s| s == "--background") || !engine.prefs.started;
            app.manage(Mutex::new(engine));
            shell::tray(app.handle())?;
            start_sampler(app.handle().clone());
            updates::start(app.handle().clone());
            if show {
                shell::open(app.handle())?;
            }
            Ok(())
        })
        .build(tauri::generate_context!());
    let app = match result {
        Ok(app) => app,
        Err(e) => {
            eprintln!("Ttg 启动失败 {e}");
            return;
        }
    };
    app.run(|app, event| match event {
        RunEvent::ExitRequested {
            code: None, api, ..
        } => {
            // 窗口可以正常销毁。只有退出应用的请求受托盘选项控制。
            if app
                .state::<AppState>()
                .lock()
                .is_ok_and(|engine| engine.prefs.started && engine.prefs.close_to_tray)
            {
                api.prevent_exit();
            }
        }
        RunEvent::Exit => {
            if let Ok(mut engine) = app.state::<AppState>().lock() {
                let _ = engine.stop();
            }
        }
        _ => {}
    });
}
