//! 使用真实 WebView2 和内嵌构建产物验证 IPC。测试不注册托盘、自启、单实例或系统采样器。
use super::{AppState, Engine, commands};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder};
use ttg_core::{Activity, Batch, Period, Presence, WebMode, WebPage, WebVisit, Window, today};
use ttg_storage::Store;

/// 在临时库写入 67 秒示例活动，随后暂停，防止测试期间发生系统采样。
fn seed(engine: &mut Engine) -> anyhow::Result<()> {
    let prefs = &mut engine.prefs;
    prefs.started = true;
    prefs.network = false;
    prefs.auto_updates = Some(false);
    prefs.paused = false;
    prefs.web.mode = WebMode::Pages;
    engine.store.save_settings(prefs)?;
    let day = today(0);
    let start = Period::new(day, day, 0)?.span.start;
    let end = start + 67;
    let page = WebPage::identify(
        "course.test/unit/1?demo=1",
        "本机示例课程",
        &prefs.web,
        &engine.store.web_salt()?,
    )
    .unwrap();
    engine.store.write(&Batch {
        activities: vec![Activity {
            start,
            end,
            window: Window {
                app: "chrome".into(),
                state: Presence::Active,
            },
        }],
        visits: vec![WebVisit {
            start,
            end,
            page,
            state: Presence::Active,
            browser: "chrome".into(),
        }],
        ..Default::default()
    })?;
    prefs.paused = true;
    engine.store.save_settings(prefs)?;
    Ok(())
}

// 只驱动临时窗口的公开界面，不模拟接口响应。结果经测试窗口标题返回以便捕获渲染失败。
const CHECK: &str = r#"
window.addEventListener('DOMContentLoaded', async () => {
  // 原生命令失败时立即终止，不输出可能带路径的错误内容，也不空等超时。
  const find=(selector,text)=>new Promise((resolve,reject)=>{
    const observer=new MutationObserver(check)
    function check(){
      if(document.querySelector('.warning[role=alert]')){observer.disconnect();reject();return}
      const match=[...document.querySelectorAll(selector)].find(el=>el.textContent.includes(text))
      if(match){observer.disconnect();resolve(match)}
    }
    observer.observe(document.body,{childList:true,subtree:true,characterData:true})
    check()
  })
  try{
    await find('.metric','屏幕使用')
    document.title='TTG-STEP-1';
    (await find('nav button','网站')).click()
    await find('.web-total','00:01:07')
    document.title='TTG-STEP-2';
    (await find('.web-domain','course.test')).click()
    await find('.web-page-name','本机示例课程')
    document.title='TTG-STEP-3';
    (await find('button','网站设置')).click();
    (await find('.web-choices button','仅记录域名')).click();
    document.querySelector('input[name="active-only"]').click();
    (await find('dialog button','保存网站设置')).click()
    await find('.web-status','仅记录域名')
    // 非正式安装的测试程序不能获得可点击的提权入口，诊断仍需经真实 IPC 返回。
    document.title='TTG-STEP-4';
    (await find('nav button','设置')).click()
    await find('.network-service','完整安装包')
    if(document.querySelector('.service-action')) throw Error('unexpected elevation')
    // 使用真实设置表单提交一次联网选择。测试没有调度线程，绝不会发起网络请求。
    const updates = [...document.querySelectorAll('label')].find(el => el.textContent.includes('自动检查新版'))
    updates.querySelector('input').click();
    (await find('button','保存设置')).click()
    // 上一次网站保存的提示可能尚未消失，必须等当前偏好从 Rust 回读。
    await find('.control small','等待首次检查')
    document.title='TTG-OK'
  }catch{document.title='TTG-FAIL'}
})
"#;

#[test]
#[ignore = "先构建 Vue 页面，再使用 custom-protocol 功能在本机 WebView2 中验收"]
fn webview_round_trip() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("test-profile");
    let mut engine = Engine::open(path.clone())?;
    seed(&mut engine)?;
    let webview_dir = dir.path().join("webview");
    let ok = Arc::new(AtomicBool::new(false));
    let passed = ok.clone();
    let app = tauri::Builder::default()
        .any_thread()
        .manage(AppState::new(engine))
        .invoke_handler(tauri::generate_handler![
            commands::config,
            commands::live,
            commands::report,
            commands::web_report,
            commands::configure,
            commands::configure_web,
            commands::network_service_status
        ])
        .setup(move |app| {
            WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title("Ttg Test")
                .inner_size(1280., 820.)
                .visible(false)
                .data_directory(webview_dir)
                .initialization_script(CHECK)
                .on_document_title_changed(move |window, title| {
                    if title.starts_with("TTG-") {
                        eprintln!("{title}");
                    }
                    if title == "TTG-OK" || title == "TTG-FAIL" {
                        passed.store(title == "TTG-OK", Ordering::Release);
                        window.app_handle().exit(0);
                    }
                })
                .build()?;
            Ok(())
        })
        .build(tauri::generate_context!())?;
    let handle = app.handle().clone();
    let (done, rx) = mpsc::channel();
    let timeout = thread::spawn(move || {
        if rx.recv_timeout(Duration::from_secs(30)).is_err() {
            handle.exit(1)
        }
    });
    let exit = app.run_return(|_, _| {});
    let _ = done.send(());
    timeout.join().unwrap();
    assert_eq!(exit, 0, "WebView2 验收超时");
    assert!(ok.load(Ordering::Acquire), "页面或命令调用失败");
    let settings = Store::open(&path.join("usage.db"))?.settings()?;
    assert_eq!(settings.web.mode, WebMode::Sites);
    assert!(settings.web.active_only);
    assert_eq!(settings.auto_updates, Some(true));
    assert!(settings.paused);
    Ok(())
}
