//! 交互式验收使用临时配置和本机网页。只操作由本测试启动且 PID 相符的窗口，绝不发送全局按键。
use std::{
    env,
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, sleep},
    time::{Duration, Instant},
};
use ttg_core::{
    Adapters, Presence, Sample, Sampler, Settings, Span, WebMode, WebPage, WebSettings, Window,
};
use ttg_storage::Store;
use ttg_windows::browser::{BrowserProbe, Reading};
use windows::Win32::{
    Foundation::HWND,
    System::{Com::*, Variant::VARIANT},
    UI::Accessibility::*,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
};

/// 命令行任务通常没有前台权限。只请求本测试新建的可见浏览器窗口成为前台。
fn focus_test_window(pid: u32) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, IsWindowVisible, SetForegroundWindow,
    };
    unsafe extern "system" fn find(hwnd: windows_sys::Win32::Foundation::HWND, data: isize) -> i32 {
        let target = unsafe { &mut *(data as *mut (u32, bool)) };
        let mut owner = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut owner);
        }
        if owner == target.0 && unsafe { IsWindowVisible(hwnd) } != 0 {
            let mut class = [0; 64];
            let n = unsafe { GetClassNameW(hwnd, class.as_mut_ptr(), 64) };
            if n > 0 && String::from_utf16_lossy(&class[..n as usize]) == "Chrome_WidgetWin_1" {
                target.1 = true;
                unsafe {
                    let got_foreground = SetForegroundWindow(hwnd);
                    if got_foreground == 0
                        && let Ok(uia) = CoCreateInstance::<_, IUIAutomation>(
                            &CUIAutomation8,
                            None,
                            CLSCTX_INPROC_SERVER,
                        )
                        && let Ok(element) = uia.ElementFromHandle(HWND(hwnd))
                    {
                        let _ = element.SetFocus();
                    }
                }
                return 0;
            }
        }
        1
    }
    let mut target = (pid, false);
    unsafe {
        EnumWindows(Some(find), (&mut target as *mut (u32, bool)) as isize);
    }
    target.1
}

struct Browser(Child);
impl Drop for Browser {
    /// 正常关闭临时窗口，遇到启动故障也只回收自己的进程句柄。
    fn drop(&mut self) {
        if let Some(hwnd) = owned_window(self.0.id()) {
            unsafe {
                PostMessageW(hwnd.0, WM_CLOSE, 0, 0);
            }
            for _ in 0..30 {
                if self.0.try_wait().ok().flatten().is_some() {
                    return;
                }
                sleep(Duration::from_millis(50));
            }
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// 前台身份检查在任何 UIA 查询之前。
fn owned_window(pid: u32) -> Option<HWND> {
    unsafe {
        let handle = GetForegroundWindow();
        let mut owner = 0;
        GetWindowThreadProcessId(handle, &mut owner);
        (owner == pid).then_some(HWND(handle))
    }
}

/// 将实际识别结果放进确定的计时时钟，验证相同域名不同路径在落盘后仍可分别查到。
fn verify_timing(prefs: &Settings, app: &str, pages: Vec<WebPage>, mut store: Store) {
    let mut sampler = Sampler::default();
    let mut second = 0;
    for page in pages {
        for _ in 0..2 {
            let sample = Sample {
                at: second,
                tick: second * 1000,
                window: Window {
                    app: app.into(),
                    state: Presence::Active,
                },
                adapters: Adapters::default(),
                live: false,
            };
            sampler.observe_page(sample, vec![], 0, prefs, Some(page.clone()));
            second += 1;
        }
    }
    let end = Sample {
        at: second,
        tick: second * 1000,
        window: Window {
            app: "editor".into(),
            state: Presence::Active,
        },
        adapters: Adapters::default(),
        live: false,
    };
    sampler.observe_page(end, vec![], 0, prefs, None);
    store.write(&sampler.pending).unwrap();
    let span = Span {
        start: 0,
        end: second,
    };
    let rows = store.web_report(span, prefs, &Default::default()).unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows.iter().filter(|r| r.host == "one.test").count(), 2);
    assert_eq!(
        rows.iter().find(|r| r.title == "TTG-one").unwrap().screen,
        4
    );
    assert_eq!(rows.iter().map(|r| r.screen).sum::<i64>(), 8);
    assert_eq!(store.summary(span).unwrap().0, 8);
}

/// 普通与隐私窗口都包含两个域名，其中一个域名有两篇文章。
fn run_window(app: &str, private: bool, port: u16) {
    let profile = tempfile::tempdir().unwrap();
    let (relative, flag, tab) = if app == "chrome" {
        (
            r"Google\Chrome\Application\chrome.exe",
            "--incognito",
            "Tab",
        )
    } else {
        (
            r"Microsoft\Edge\Application\msedge.exe",
            "--inprivate",
            "EdgeTab",
        )
    };
    // 同时支持按用户及整机安装。只选择指定浏览器的固定安装路径。
    let exe = ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"]
        .into_iter()
        .filter_map(env::var_os)
        .map(|folder| PathBuf::from(folder).join(relative))
        .find(|file| file.is_file())
        .unwrap_or_else(|| panic!("未找到测试所需的 {app}"));
    let mut cmd = Command::new(exe);
    cmd.args([
        "--no-first-run",
        "--no-default-browser-check",
        "--disable-background-networking",
        "--disable-sync",
        "--disable-component-update",
        "--disable-default-apps",
        "--edge-skip-compat-layer-relaunch",
        "--disable-features=msEdgeFirstRunExperience,msEdgeWelcomePage,HttpsUpgrades",
        "--no-proxy-server",
        "--host-resolver-rules=MAP *.test 127.0.0.1",
        "--window-size=940,680",
        "--new-window",
    ]);
    cmd.arg(format!("--user-data-dir={}", profile.path().display()));
    if private {
        cmd.arg(flag);
    }
    let tabs = [("one", "one"), ("two", "two"), ("one", "article")];
    for (site, label) in tabs {
        cmd.arg(format!("http://{site}.test:{port}/{label}?token=discard"));
    }
    let mut browser = Browser(
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let pid = browser.0.id();
    let mut probe = BrowserProbe::default();
    let mut prefs = Settings {
        started: true,
        paused: false,
        web: WebSettings {
            mode: WebMode::Pages,
            ..Default::default()
        },
        ..Default::default()
    };
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(&temp.path().join("web.db")).unwrap();
    store.save_settings(&prefs).unwrap();
    let salt = store.web_salt().unwrap();
    let start = Instant::now();
    let mut skipped = 0;
    let mut unavailable = 0;
    let mut tried_focus = false;
    loop {
        assert!(
            browser.0.try_wait().unwrap().is_none(),
            "测试浏览器意外退出 {app}"
        );
        assert!(
            start.elapsed() < Duration::from_secs(12),
            "{app} private={private} tried_focus={tried_focus} skipped={skipped} unavailable={unavailable}"
        );
        sleep(Duration::from_millis(175));
        match probe.read(&prefs, app, pid, &salt) {
            Reading::Page(page) => {
                assert!(!private, "隐私窗口不应产生网页记录");
                if !page.title.starts_with("TTG-") {
                    continue;
                }
                assert!(matches!(page.host.as_str(), "one.test" | "two.test"));
                assert!(!page.page_id.is_empty());
                break;
            }
            Reading::Skipped => {
                skipped += 1;
                if private && skipped >= 10 && start.elapsed().as_secs() >= 3 {
                    break;
                }
            }
            Reading::Unavailable => unavailable += 1,
            Reading::Waiting => {
                if !tried_focus && start.elapsed().as_millis() > 950 {
                    tried_focus = focus_test_window(pid);
                }
            }
        }
    }
    eprintln!(
        "{app} private={private} tried_focus={tried_focus} skipped={skipped} unavailable={unavailable}"
    );
    if private {
        // 不能把启动时的空白页或网络错误视作无痕验收成功。
        let hwnd = owned_window(pid).unwrap();
        unsafe {
            let uia: IUIAutomation =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).unwrap();
            let root = uia.ElementFromHandle(hwnd).unwrap();
            assert_eq!(root.CurrentProcessId().unwrap() as u32, pid);
            assert!(root.CurrentName().unwrap().to_string().contains("TTG-"));
            assert_eq!(probe.read(&prefs, app, pid, &salt), Reading::Skipped);
        }
        return;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    assert_eq!(ttg_windows::name_at(pid, now), app);
    let hwnd = owned_window(pid).unwrap();
    // 测试窗口的标签选择通过 SelectionItem 完成，不使用键盘模拟或远程调试端口。
    unsafe {
        let uia: IUIAutomation =
            CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).unwrap();
        let root = uia.ElementFromHandle(hwnd).unwrap();
        assert_eq!(root.CurrentProcessId().unwrap() as u32, pid);
        let class = uia
            .CreatePropertyCondition(UIA_ClassNamePropertyId, &VARIANT::from(tab))
            .unwrap();
        let items = root.FindAll(TreeScope_Descendants, &class).unwrap();
        assert_eq!(items.Length().unwrap(), 3);
        let mut samples = Vec::new();
        let mut elapsed = Duration::ZERO;
        for index in [0, 2, 1, 0] {
            let (site, target) = tabs[index];
            let item = items.GetElement(index as i32).unwrap();
            let action: IUIAutomationSelectionItemPattern = item
                .GetCurrentPatternAs(UIA_SelectionItemPatternId)
                .unwrap();
            action.Select().unwrap();
            for _ in 0..40 {
                sleep(Duration::from_millis(140));
                if let Reading::Page(next) = probe.read(&prefs, app, pid, &salt)
                    && next.title == format!("TTG-{target}")
                {
                    break;
                }
            }
            for pass in 0..2 {
                let at = Instant::now();
                let Reading::Page(next) = probe.read(&prefs, app, pid, &salt) else {
                    panic!("切换标签后未读到网页")
                };
                elapsed += at.elapsed();
                assert_eq!(next.title, format!("TTG-{target}"));
                assert_eq!(next.host, format!("{site}.test"));
                if pass == 1 {
                    samples.push(next);
                }
            }
        }
        assert_ne!(samples[0].page_id, samples[1].page_id);
        assert_eq!(samples[0], samples[3]);
        verify_timing(&prefs, app, samples, store);
        eprintln!(
            "{app} three pages on two sites, timing and storage ok; mean read {:?}",
            elapsed / 8
        );
        prefs.web.mode = WebMode::Sites;
        let Reading::Page(site) = probe.read(&prefs, app, pid, &salt) else {
            panic!("未读到域名")
        };
        assert!(site.title.is_empty() && site.page_id.is_empty());
        prefs.web.domains.push(site.host);
        assert_eq!(probe.read(&prefs, app, pid, &salt), Reading::Skipped);
        prefs.web.domains.clear();
        let filter = uia
            .CreatePropertyCondition(UIA_ClassNamePropertyId, &VARIANT::from("OmniboxViewViews"))
            .unwrap();
        let edit = root.FindFirst(TreeScope_Descendants, &filter).unwrap();
        edit.SetFocus().unwrap();
        sleep(Duration::from_millis(150));
        assert!(edit.CurrentHasKeyboardFocus().unwrap().as_bool());
        assert_eq!(probe.read(&prefs, app, pid, &salt), Reading::Skipped);
    }
}

/// 此项不进入无人值守 CI。人工触发时四个一次性窗口依次取得焦点。
#[test]
#[ignore = "需要 Windows 交互桌面、本机 Chrome 和 Edge，运行期间请勿切换前台窗口"]
fn isolated_browsers() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let stop = Arc::new(AtomicBool::new(false));
    let server_stop = stop.clone();
    let server = thread::spawn(move || {
        while !server_stop.load(Ordering::Relaxed) {
            let Ok((mut stream, _)) = listener.accept() else {
                sleep(Duration::from_millis(15));
                continue;
            };
            let _ = stream.set_nonblocking(false);
            let _ = stream.set_read_timeout(Some(Duration::from_millis(250)));
            let mut buf = [0; 4096];
            if stream.read(&mut buf).unwrap_or(0) == 0 {
                continue;
            }
            if !buf.starts_with(b"GET ") {
                continue;
            }
            let label = if buf.starts_with(b"GET /article?") {
                "article"
            } else if buf.starts_with(b"GET /one?") {
                "one"
            } else {
                "two"
            };

            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n<title>TTG-{label}</title><h1>Ttg test {label}</h1>"
            );
        }
    });
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
    }
    for app in ["chrome", "msedge"] {
        for private in [false, true] {
            run_window(app, private, port);
        }
    }
    unsafe {
        CoUninitialize();
    }
    stop.store(true, Ordering::Relaxed);
    server.join().unwrap();
}
