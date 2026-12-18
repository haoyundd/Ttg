use crate::AppState;
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};
use tauri::{
    AppHandle, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent, Wry,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

#[derive(Serialize, Deserialize, Default)]
struct Placement {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    maximized: bool,
}

/// 显示器移除或分辨率变化后，不恢复到屏幕外。窗口文件不含使用记录。
fn restore(window: &WebviewWindow, file: &PathBuf) -> tauri::Result<()> {
    if let Some(place) = fs::read(file)
        .ok()
        .and_then(|b| serde_json::from_slice::<Placement>(&b).ok())
    {
        for monitor in window.available_monitors()? {
            let area = monitor.work_area();
            let dx = place.x as i64 - area.position.x as i64;
            let dy = place.y as i64 - area.position.y as i64;
            if dx >= 0
                && dy >= 0
                && dx + place.width as i64 <= area.size.width as i64
                && dy + place.height as i64 <= area.size.height as i64
                && place.width > 0
                && place.height > 0
            {
                window.set_position(PhysicalPosition::new(place.x, place.y))?;
                window.set_size(PhysicalSize::new(place.width, place.height))?;
                break;
            }
        }
        if place.maximized {
            window.maximize()?;
        }
    }
    Ok(())
}

/// 首次点击托盘才加载前端；主窗口销毁后可以从同一 Rust 进程重新创建。
pub fn open(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window("main") {
        window.show()?;
        window.unminimize()?;
        window.set_focus()?;
        return Ok(());
    }
    let file = app
        .state::<AppState>()
        .lock()
        .expect("统计状态不可用")
        .folder
        .join("window.json");
    let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("Ttg · 使用统计")
        .inner_size(1280., 820.)
        .min_inner_size(660., 420.)
        .prevent_overflow()
        .center()
        .visible(false)
        .decorations(false)
        .resizable(true)
        .shadow(true)
        .disable_drag_drop_handler()
        .background_color(tauri::window::Color(222, 213, 189, 255))
        .build()?;
    let _ = restore(&window, &file);
    let handle = app.clone();
    window.on_window_event(move |event| {
        if !matches!(event, WindowEvent::CloseRequested { .. }) {
            return;
        }
        if let Some(win) = handle.get_webview_window("main")
            && !win.is_minimized().unwrap_or(false)
            && let (Ok(pos), Ok(size)) = (win.outer_position(), win.inner_size())
        {
            let maximized = win.is_maximized().unwrap_or(false);
            let mut place = Placement {
                x: pos.x,
                y: pos.y,
                width: size.width,
                height: size.height,
                maximized,
            };
            if maximized
                && let Some(old) = fs::read(&file)
                    .ok()
                    .and_then(|b| serde_json::from_slice(&b).ok())
            {
                place = Placement { maximized, ..old };
            }
            if let Ok(bytes) = serde_json::to_vec(&place) {
                let _ = fs::write(&file, bytes);
            }
        }
    });
    window.show()?;
    window.set_focus()?;
    Ok(())
}

/// 从单实例回调或托盘唤回，绕开同步 IPC 内创建 WebView 的死锁。
pub fn reopen(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Err(e) = open(&handle) {
            handle
                .dialog()
                .message(e.to_string())
                .kind(MessageDialogKind::Error)
                .title("无法打开 Ttg")
                .show(|_| {});
        }
    });
}

pub struct TrayMenu {
    pub summary: MenuItem<Wry>,
    pub toggle: MenuItem<Wry>,
}

pub fn tray(app: &AppHandle) -> tauri::Result<()> {
    let summary = MenuItem::with_id(app, "stats", "Ttg · 使用统计", false, None::<&str>)?;
    let open = MenuItem::with_id(app, "open", "打开主窗口", true, None::<&str>)?;
    let toggle = MenuItem::with_id(app, "toggle", "暂停记录", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出 Ttg", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let end = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&summary, &sep, &open, &toggle, &end, &quit])?;
    app.manage(TrayMenu { summary, toggle });
    TrayIconBuilder::with_id("usage")
        .icon(app.default_window_icon().expect("缺少应用图标").clone())
        .tooltip("Ttg · 使用统计")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => reopen(app),
            "toggle" => {
                let result = app
                    .state::<AppState>()
                    .lock()
                    .is_ok_and(|mut s| s.toggle().is_ok());
                if !result {
                    reopen(app);
                }
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                reopen(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}
