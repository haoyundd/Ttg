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
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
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
fn verify_timing(prefs: &Settings, app: &str, pages: Vec<WebPage>, store: &mut Store) {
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

/// 真实经过十秒，按正式采集频率读取前台应用和当前标签，每五秒写入一次临时数据库。
/// 失焦直接终止测试，不能把测试以外的窗口记入样本，也不连接流量服务。
fn verify_elapsed(
    prefs: &Settings,
    app: &str,
    pid: u32,
    probe: &mut BrowserProbe,
    store: &mut Store,
) {
    let mut sampler = Sampler::default();
    let salt = store.web_salt().unwrap();
    // 采样点放在秒中间，避免系统调度的几毫秒抖动跨过秒边界。
    let base = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 1;
    let mut elapsed = Instant::now();
    for step in 0..=10 {
        let target = UNIX_EPOCH + Duration::from_secs(base + step) + Duration::from_millis(500);
        sleep(target.duration_since(SystemTime::now()).unwrap_or_default());
        if step == 0 {
            elapsed = Instant::now();
        }
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        assert_eq!(at, (base + step) as i64);
        if owned_window(pid).is_none() {
            assert_eq!(probe.read(prefs, app, pid, &salt), Reading::Waiting);
            panic!("{app} 第 {step} 秒测试窗口失焦，未读其他窗口");
        }
        let (window, owner) = ttg_windows::foreground(prefs.idle_minutes, at);
        assert!(owner == pid && window.app == app && window.state.lit());
        let sample = Sample {
            at,
            tick: ttg_windows::ticks(),
            window,
            adapters: Adapters::default(),
            live: false,
        };
        let Reading::Page(page) = probe.read(prefs, app, owner, &salt) else {
            panic!("{app} 第 {step} 秒未识别测试页");
        };
        assert_eq!(page.title, "TTG-one");
        sampler.observe_page(sample, vec![], 0, prefs, Some(page));
        if step == 5 || step == 10 {
            store.write(&sampler.pending).unwrap();
            sampler.pending = Default::default();
        }
    }
    let span = Span {
        start: base as i64,
        end: base as i64 + 10,
    };
    let reader = store.reader().unwrap();
    let rows = reader.web_report(span, prefs, &Default::default()).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].browser, app);
    assert_eq!(rows[0].title, "TTG-one");
    assert_eq!(rows[0].screen, 10);
    assert_eq!(rows[0].segments, 1);
    assert_eq!(reader.summary(span).unwrap().0, 10);
    eprintln!(
        "{app} elapsed={:?}, web=10s, screen=10s, segments=1",
        elapsed.elapsed()
    );
}

#[derive(Clone, Copy, Debug)]
enum Profile {
    Clean,
    Named,
    Multiple,
    Private,
    NamedPrivate,
    Guest,
}

/// 在一次性目录内创建合成资料。单资料时头像显示姓名，多资料时可访问性标题也附带姓名。
fn prepare_profile(path: &std::path::Path, profile: Profile) {
    let extra = match profile {
        Profile::Named => "",
        Profile::Multiple | Profile::NamedPrivate => {
            r#","Profile 1":{"name":"课程","is_using_default_name":false,"is_using_default_avatar":true,"avatar_icon":"chrome://theme/IDR_PROFILE_AVATAR_1"}"#
        }
        _ => return,
    };
    let local = r#"{"profile":{"last_used":"Default","info_cache":{"Default":{"name":"小张","is_using_default_name":false,"is_using_default_avatar":true,"avatar_icon":"chrome://theme/IDR_PROFILE_AVATAR_0"}EXTRA}}}"#;
    std::fs::write(path.join("Local State"), local.replace("EXTRA", extra)).unwrap();
    std::fs::create_dir(path.join("Default")).unwrap();
    std::fs::write(
        path.join("Default/Preferences"),
        r#"{"profile":{"name":"小张","using_default_name":false}}"#,
    )
    .unwrap();
}

/// 普通、访客与隐私窗口都包含两个域名，其中一个域名有两篇文章。
fn run_window(app: &str, kind: Profile, port: u16) {
    let profile = tempfile::tempdir().unwrap();
    prepare_profile(profile.path(), kind);
    let private = matches!(
        kind,
        Profile::Private | Profile::NamedPrivate | Profile::Guest
    );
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
    if matches!(
        kind,
        Profile::Named | Profile::Multiple | Profile::NamedPrivate
    ) {
        cmd.arg("--profile-directory=Default");
    }
    if matches!(kind, Profile::Guest) {
        cmd.arg("--guest");
    } else if private {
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
            "{app} profile={kind:?} tried_focus={tried_focus} skipped={skipped} unavailable={unavailable}"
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
        "{app} profile={kind:?} tried_focus={tried_focus} skipped={skipped} unavailable={unavailable}"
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
    // 传入不再拥有前台的进程，确认刚成功读取的网页不会被缓存到下一次采样。
    assert_eq!(
        probe.read(&prefs, app, std::process::id(), &salt),
        Reading::Waiting
    );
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
            // 选择动作可能在浏览器完成切换后才返回超时。以选中状态为准，不向系统发送按键。
            for _ in 0..3 {
                if action.CurrentIsSelected().is_ok_and(|v| v.as_bool()) {
                    break;
                }
                assert!(owned_window(pid).is_some(), "测试窗口失焦，取消标签切换");
                let _ = action.Select();
                sleep(Duration::from_millis(120));
            }
            assert!(
                action.CurrentIsSelected().unwrap().as_bool(),
                "测试标签未选中"
            );
            // 选择操作返回时，标题、标签和地址栏可能还处在不同加载阶段。
            // 必须连续两次确认同一目标，超时报告失败类型，不输出用户输入的文本。
            let mut previous = None;
            let mut reason = "未就绪";
            let deadline = Instant::now() + Duration::from_secs(6);
            loop {
                assert!(
                    Instant::now() < deadline,
                    "{app} {kind:?} 索引 {index} 切换超时：{reason}"
                );
                sleep(Duration::from_millis(140));
                let at = Instant::now();
                reason = match probe.read(&prefs, app, pid, &salt) {
                    Reading::Page(page)
                        if page.title == format!("TTG-{target}")
                            && page.host == format!("{site}.test") =>
                    {
                        if let Some((prior, duration)) = previous.take()
                            && page == prior
                        {
                            elapsed += at.elapsed() + duration;
                            samples.push(page);
                            break;
                        }
                        previous = Some((page, at.elapsed()));
                        reason = "等第二次确认";
                        continue;
                    }
                    Reading::Page(_) => "仍在其他页面",
                    Reading::Skipped => "识别条件未通过",
                    Reading::Unavailable => "工具栏读取失败",
                    Reading::Waiting => "测试窗口失去焦点",
                };
                previous = None;
            }
        }
        assert_ne!(samples[0].page_id, samples[1].page_id);
        assert_eq!(samples[0], samples[3]);
        verify_timing(&prefs, app, samples, &mut store);
        if matches!(
            (app, kind),
            ("chrome", Profile::Named) | ("msedge", Profile::Multiple)
        ) {
            verify_elapsed(&prefs, app, pid, &mut probe, &mut store);
        }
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

/// 此项不进入无人值守 CI。所有窗口顺序执行，避免多个测试争抢前台焦点。
#[test]
#[ignore = "需要 Windows 交互桌面、本机 Chrome 和 Edge，运行期间请勿切换前台窗口"]
fn isolated_browsers() {
    ttg_windows::listen();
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
    for app in ["msedge", "chrome"] {
        for profile in [
            Profile::Multiple,
            Profile::Named,
            Profile::Clean,
            Profile::Private,
            Profile::NamedPrivate,
            Profile::Guest,
        ] {
            run_window(app, profile, port);
        }
    }
    unsafe {
        CoUninitialize();
    }
    stop.store(true, Ordering::Relaxed);
    server.join().unwrap();
}
