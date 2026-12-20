//! 只读取已经授权的前台浏览器工具栏。禁止用整棵可访问性树搜寻编辑框，避免命中网页输入框。
//! 所有 UIA 接口在独立 MTA 线程内创建、使用和释放，主采样器只接收已脱敏结果。
use std::{
    sync::mpsc::{self, SyncSender},
    thread,
    time::{Duration, Instant},
};
use ttg_core::{Settings, WebMode, WebPage, WebSettings, can_read_browser};
use windows::{
    Win32::{
        Foundation::HWND,
        System::{Com::*, Variant::VARIANT},
        UI::Accessibility::*,
    },
    core::Result as WinResult,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Browser {
    Chrome,
    Edge,
}

/// 仅本次 UIA 查询借用资料名来交叉校验窗口。传给计时器的只有网页标题。
struct Caption<'a> {
    title: &'a str,
    profile: Option<&'a str>,
}

impl Browser {
    /// 多资料窗口会把姓名放在品牌之后。只信任视图和顶层窗口一致的标题，
    /// 不能把「网页标题 - 品牌 - 资料名」整个保存，也不能只用 contains 判断普通模式。
    fn caption<'a>(self, view: &'a str, frame: &'a str) -> Option<Caption<'a>> {
        if private_marker(view) || private_marker(frame) {
            return None;
        }
        let brand = match self {
            Self::Chrome => " - Google Chrome",
            Self::Edge => " - Microsoft Edge",
        };
        let (title, suffix) = view.rsplit_once(brand)?;
        if title.trim().is_empty() {
            return None;
        }
        let mut profile = if suffix.is_empty() {
            None
        } else {
            Some(profile_name(suffix.strip_prefix(" - ")?)?)
        };
        match self {
            Self::Chrome => {
                if frame.strip_suffix(brand)? != title {
                    return None;
                }
            }
            Self::Edge => {
                // Edge 的原生标题将资料名放在品牌之前，产品名中还可能含零宽空格。
                let native = frame
                    .strip_suffix(" - Microsoft\u{200b} Edge")
                    .or_else(|| frame.strip_suffix(brand))?;
                // 多标签页还会在顶层标题中插入“和另外 2 个页面”，视图标题中没有。
                let tail = native.strip_prefix(title)?;
                let account = edge_account(tail)?;
                if profile.is_some() && profile != account {
                    return None;
                }
                profile = account;
            }
        }
        Some(Caption {
            title: title.trim(),
            profile,
        })
    }

    /// Chrome 单资料模式的头像可能只显示用户自定义名称。仅在双标题一致、
    /// 控件身份匹配，且多资料名称也吻合时才允许这种无固定文案的按钮。
    fn ordinary_profile(self, button: &str, id: &str, caption: &Caption<'_>) -> bool {
        let text = button.trim();
        if text.is_empty() || private_marker(text) {
            return false;
        }
        let name = text.to_lowercase();
        match self {
            Self::Chrome => {
                if let Some(expected) = caption.profile {
                    return expected == text;
                }
                id == "view_1018"
                    || matches!(name.as_str(), "您" | "你" | "you" | "个人" | "個人")
                    || [
                        "个人资料",
                        "個人資料",
                        "用户",
                        "使用者",
                        "profile",
                        "person ",
                    ]
                    .iter()
                    .any(|s| name.contains(s))
            }
            Self::Edge => ["个人资料", "用户配置", "個人資料", "設定檔", "profile"]
                .iter()
                .any(|s| name.contains(s)),
        }
    }

    /// Edge 精简视图没有头像。限定为已从原生标题确认资料的普通窗口和唯一的原生地址栏。
    fn direct_omnibox(self, caption: &Caption<'_>, class: &str, id: &str) -> bool {
        self == Self::Edge
            && caption.profile.is_some()
            && class == "OmniboxViewViews"
            && id == "view_1017"
    }
}

/// 只接受 Edge 的标签计数格式。标题从“课程”变到“课程 2”时不能把后者误当成标签数。
fn edge_tab_count(text: &str) -> bool {
    [
        (" 和另外 ", " 个页面"),
        (" 和另外 ", " 個頁面"),
        (" and ", " more page"),
        (" and ", " more pages"),
    ]
    .iter()
    .any(|(start, end)| {
        text.strip_prefix(start)
            .and_then(|v| v.strip_suffix(end))
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    })
}

/// 从去除标题与品牌后的尾部验证资料名。没有资料名时仍需完整工具栏的头像校验。
fn edge_account(tail: &str) -> Option<Option<&str>> {
    if tail.is_empty() || edge_tab_count(tail) {
        return Some(None);
    }
    let (counter, account) = tail.split_once(" - ")?;
    if !counter.is_empty() && !edge_tab_count(counter) {
        return None;
    }
    Some(Some(profile_name(account)?))
}

/// 方括号状态、控制字符和空名称不能作为普通资料的依据。
fn profile_name(name: &str) -> Option<&str> {
    let name = name.trim();
    if name.is_empty()
        || name.starts_with(['[', '【', '(', '（'])
        || name.chars().any(char::is_control)
    {
        return None;
    }
    Some(name)
}

/// 浏览器标题和头像按钮都拒绝无痕和来宾提示。
fn private_marker(value: &str) -> bool {
    let lower = value.to_lowercase();
    [
        "无痕",
        "無痕",
        "隐身",
        "隱私",
        "隐私浏览",
        "访客",
        "訪客",
        "来宾",
        "來賓",
        "incognito",
        "inprivate",
        "guest",
        "private browsing",
    ]
    .iter()
    .any(|v| lower.contains(v))
}

/// HWND 与 PID 一起校验，窗口切换、锁屏或浏览器退出时不回用上一次的结果。
fn foreground(pid: u32) -> Option<usize> {
    unsafe {
        let hwnd = GetForegroundWindow();
        let mut owner = 0;
        let mut class = [0u16; 64];
        if hwnd.is_null()
            || GetWindowThreadProcessId(hwnd, &mut owner) == 0
            || owner != pid
            || IsWindowVisible(hwnd) == 0
            || IsIconic(hwnd) != 0
        {
            return None;
        }
        let n = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
        (n > 0
            && class[..n as usize]
                .iter()
                .copied()
                .eq("Chrome_WidgetWin_1".encode_utf16()))
        .then_some(hwnd as usize)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Reading {
    /// 本秒仅有符合设置的前台网页会生成记录。
    Page(WebPage),
    Waiting,
    Skipped,
    Unavailable,
}

struct Request {
    hwnd: usize,
    pid: u32,
    browser: Browser,
    options: WebSettings,
    salt: [u8; 32],
    deadline: Instant,
    reply: SyncSender<Reading>,
}
impl Request {
    /// 核对请求时效和前台所有权。失焦后的结果不能被交给采样器。
    fn current(&self) -> bool {
        Instant::now() < self.deadline && foreground(self.pid) == Some(self.hwnd)
    }
}

struct Inspector(IUIAutomation2);
impl Inspector {
    /// COM 超时限制单次调用。发送方还有独立的整次读取时限。
    fn new() -> WinResult<Self> {
        unsafe {
            let uia: IUIAutomation2 =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            uia.SetConnectionTimeout(300)?;
            uia.SetTransactionTimeout(250)?;
            Ok(Self(uia))
        }
    }

    /// 始终只查直接子级。网页内容、侧栏和其他窗口都不在这条路径上。
    fn child(&self, root: &IUIAutomationElement, class: &str) -> WinResult<IUIAutomationElement> {
        unsafe {
            let filter = self
                .0
                .CreatePropertyCondition(UIA_ClassNamePropertyId, &VARIANT::from(class))?;
            root.FindFirst(TreeScope_Children, &filter)
        }
    }

    /// 只接受两种已核验的工具栏结构。标准工具栏存在时必须通过头像检查，
    /// 不能在头像缺失、隐藏或显示隐私状态时回退到其他编辑框。
    fn address_bar(
        &self,
        browser: Browser,
        top: &IUIAutomationElement,
        caption: &Caption<'_>,
    ) -> WinResult<Option<IUIAutomationElement>> {
        let (bar, profile) = match browser {
            Browser::Chrome => ("ToolbarView", "AvatarToolbarButton"),
            Browser::Edge => ("EdgeToolbarView", "EdgeAvatarToolbarButton"),
        };
        unsafe {
            let filter = self
                .0
                .CreatePropertyCondition(UIA_ClassNamePropertyId, &VARIANT::from(bar))?;
            let bars = top.FindAll(TreeScope_Children, &filter)?;
            match bars.Length()? {
                1 => {
                    let toolbar = bars.GetElement(0)?;
                    if toolbar.CurrentControlType()? != UIA_ToolBarControlTypeId
                        || toolbar.CurrentIsOffscreen()?.as_bool()
                    {
                        return Ok(None);
                    }
                    let avatar = self.child(&toolbar, profile)?;
                    if avatar.CurrentControlType()? != UIA_ButtonControlTypeId
                        || avatar.CurrentIsOffscreen()?.as_bool()
                        || !browser.ordinary_profile(
                            &avatar.CurrentName()?.to_string(),
                            &avatar.CurrentAutomationId()?.to_string(),
                            caption,
                        )
                    {
                        return Ok(None);
                    }
                    let location = self.child(&toolbar, "LocationBarView")?;
                    Ok(Some(self.child(&location, "OmniboxViewViews")?))
                }
                0 if browser == Browser::Edge && caption.profile.is_some() => {
                    // Edge 有时只暴露一个原生地址栏。限定直属、唯一子项和固定标识，
                    // 绝不从页面、侧栏、搜索弹窗或地址栏候选项查找替代输入框。
                    let items = top.FindAll(TreeScope_Children, &self.0.CreateTrueCondition()?)?;
                    if items.Length()? != 1 {
                        return Ok(None);
                    }
                    let edit = items.GetElement(0)?;
                    if !browser.direct_omnibox(
                        caption,
                        &edit.CurrentClassName()?.to_string(),
                        &edit.CurrentAutomationId()?.to_string(),
                    ) {
                        return Ok(None);
                    }
                    Ok(Some(edit))
                }
                _ => Ok(None),
            }
        }
    }

    /// 沿已验证的浏览器工具栏路径逐级查找，私密和无法判断的窗口一律不读地址。
    fn inspect(&self, req: &Request) -> WinResult<Reading> {
        if !req.current() {
            return Ok(Reading::Skipped);
        }
        let frame = match req.browser {
            Browser::Chrome => "BrowserFrameViewWin",
            Browser::Edge => "EdgeBrowserFrameViewWin",
        };
        unsafe {
            let root = self.0.ElementFromHandle(HWND(req.hwnd as *mut _))?;
            if root.CurrentProcessId()? as u32 != req.pid {
                return Ok(Reading::Skipped);
            }
            let view = self.child(&root, "BrowserRootView")?;
            let name = view.CurrentName()?.to_string();
            let native = root.CurrentName()?.to_string();
            let Some(caption) = req.browser.caption(&name, &native) else {
                return Ok(Reading::Skipped);
            };
            let mut top = view.clone();
            for class in ["NonClientView", frame, "BrowserView", "TopContainerView"] {
                top = self.child(&top, class)?;
            }
            let Some(edit) = self.address_bar(req.browser, &top, &caption)? else {
                return Ok(Reading::Skipped);
            };
            // 用户正在输入时不得读取文本。跨进程服务失败或状态改变时也不能沿用旧地址。
            if !req.current()
                || edit.CurrentProcessId()? as u32 != req.pid
                || edit.CurrentControlType()? != UIA_EditControlTypeId
                || edit.CurrentIsOffscreen()?.as_bool()
                || edit.CurrentIsPassword()?.as_bool()
                || edit.CurrentHasKeyboardFocus()?.as_bool()
            {
                return Ok(Reading::Skipped);
            }
            let pattern: IUIAutomationValuePattern =
                edit.GetCurrentPatternAs(UIA_ValuePatternId)?;
            if !req.current() || edit.CurrentHasKeyboardFocus()?.as_bool() {
                return Ok(Reading::Skipped);
            }
            let address = pattern.CurrentValue()?.to_string();
            if edit.CurrentHasKeyboardFocus()?.as_bool()
                || name != view.CurrentName()?
                || native != root.CurrentName()?
                || !req.current()
            {
                return Ok(Reading::Skipped);
            }
            let label = if req.options.mode == WebMode::Pages {
                caption.title
            } else {
                ""
            };
            Ok(WebPage::identify(&address, label, &req.options, &req.salt)
                .map_or(Reading::Skipped, Reading::Page))
        }
    }
}

/// 离开浏览器一段时间后回收 COM。至多一个等待项，旧请求过期后不会在新页面上补读。
fn start() -> Option<SyncSender<Request>> {
    let (tx, rx) = mpsc::sync_channel::<Request>(1);
    thread::Builder::new()
        .name("ttg-browser".into())
        .spawn(move || {
            if unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_err() {
                return;
            }
            if let Ok(inspector) = Inspector::new() {
                while let Ok(req) = rx.recv_timeout(Duration::from_secs(60)) {
                    let result = inspector.inspect(&req).unwrap_or(Reading::Unavailable);
                    let _ = req.reply.try_send(result);
                }
            }
            unsafe { CoUninitialize() }
        })
        .ok()?;
    Some(tx)
}

#[derive(Default)]
pub struct BrowserProbe {
    sender: Option<SyncSender<Request>>,
}
impl BrowserProbe {
    /// 断开请求队列，工作线程随之释放 COM 对象。
    pub fn reset(&mut self) {
        self.sender = None;
    }

    /// 未开启、非目标进程、应用隐藏或失去焦点时不启动 UIA。超时结果直接丢弃。
    pub fn read(&mut self, prefs: &Settings, app: &str, pid: u32, salt: &[u8; 32]) -> Reading {
        if !can_read_browser(prefs, app) || pid == 0 {
            return Reading::Waiting;
        }
        let Some(hwnd) = foreground(pid) else {
            return Reading::Waiting;
        };
        let browser = if app == "chrome" {
            Browser::Chrome
        } else {
            Browser::Edge
        };
        let (reply, rx) = mpsc::sync_channel(1);
        let timeout = Duration::from_millis(160);
        let req = Request {
            hwnd,
            pid,
            browser,
            options: prefs.web.clone(),
            salt: *salt,
            deadline: Instant::now() + timeout,
            reply,
        };
        let deadline = req.deadline;
        // 长时间离开浏览器后工作线程可能已被回收。直接转发当前请求，避免漏记返回后的第一秒。
        let unsent = if let Some(sender) = &self.sender {
            match sender.try_send(req) {
                Ok(()) => None,
                Err(mpsc::TrySendError::Full(_)) => return Reading::Unavailable,
                Err(mpsc::TrySendError::Disconnected(req)) => Some(req),
            }
        } else {
            Some(req)
        };
        if let Some(req) = unsent {
            self.sender = start();
            if !self
                .sender
                .as_ref()
                .is_some_and(|s| s.try_send(req).is_ok())
            {
                return Reading::Unavailable;
            }
        }
        let result = rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .unwrap_or(Reading::Unavailable);
        if foreground(pid) == Some(hwnd) {
            result
        } else {
            Reading::Skipped
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_windows_require_a_known_brand_and_profile() {
        let frame = "课程 - Google Chrome";
        let chrome = Browser::Chrome.caption(frame, frame).unwrap();
        assert_eq!(chrome.title, "课程");
        assert!(Browser::Chrome.ordinary_profile("您", "", &chrome));
        assert!(Browser::Chrome.ordinary_profile("小张", "view_1018", &chrome));
        assert!(!Browser::Chrome.ordinary_profile("未验证的名称", "", &chrome));
        assert!(!Browser::Chrome.ordinary_profile("", "view_1018", &chrome));
        assert!(Browser::Edge.caption(frame, frame).is_none());
        let edge = Browser::Edge
            .caption(
                "课程 - Microsoft Edge",
                "课程 - 用户配置 1 - Microsoft\u{200b} Edge",
            )
            .unwrap();
        assert!(Browser::Edge.ordinary_profile("个人 个人资料，请检查通知", "view_1009", &edge));
        assert!(!Browser::Edge.ordinary_profile("", "view_1009", &edge));
    }

    #[test]
    fn profile_name_and_tab_count_are_never_part_of_the_page_title() {
        let frame = "课程 - Google Chrome";
        let chrome = Browser::Chrome
            .caption("课程 - Google Chrome - 小张", frame)
            .unwrap();
        assert_eq!(chrome.title, "课程");
        assert!(Browser::Chrome.ordinary_profile("小张", "view_1018", &chrome));
        assert!(!Browser::Chrome.ordinary_profile("小李", "view_1018", &chrome));
        for count in ["", " 和另外 2 个页面", " and 1 more page"] {
            let frame = format!("课程 - 下集{count} - 小张 - Microsoft\u{200b} Edge");
            let edge = Browser::Edge
                .caption("课程 - 下集 - Microsoft Edge - 小张", &frame)
                .unwrap();
            assert_eq!(edge.title, "课程 - 下集");
            assert_eq!(edge.profile, Some("小张"));
        }
        assert!(
            Browser::Edge
                .caption(
                    "课程 - Microsoft Edge - 小张",
                    "课程 - 小李 - Microsoft Edge"
                )
                .is_none()
        );
        assert!(
            Browser::Edge
                .caption("课程 - Microsoft Edge", "课程二 - 小张 - Microsoft Edge")
                .is_none()
        );
        assert!(
            Browser::Chrome
                .caption("课程 - Google Chrome - ", frame)
                .is_none()
        );
        assert!(
            Browser::Chrome
                .caption(frame, "上一个标签 - Google Chrome")
                .is_none()
        );
    }

    #[test]
    fn compact_edge_only_accepts_confirmed_native_omnibox() {
        let edge = Browser::Edge;
        let caption = edge
            .caption("课程 - Microsoft Edge", "课程 - 小张 - Microsoft Edge")
            .unwrap();
        let plain = edge
            .caption("课程 - Microsoft Edge", "课程 - Microsoft Edge")
            .unwrap();
        assert!(edge.direct_omnibox(&caption, "OmniboxViewViews", "view_1017"));
        assert!(!edge.direct_omnibox(&plain, "OmniboxViewViews", "view_1017"));
        assert!(!edge.direct_omnibox(&caption, "OmniboxViewViews", "view_1012"));
        assert!(!edge.direct_omnibox(&caption, "Textfield", "view_1017"));
        assert!(!Browser::Chrome.direct_omnibox(&caption, "OmniboxViewViews", "view_1017"));
    }

    #[test]
    fn edge_switching_similar_tabs_must_not_mix_up_their_titles() {
        let view = "课程 - Microsoft Edge";
        for tail in [" 2", " 2026 版", " 和另外 x2 个页面", " and 1 secret"] {
            let frame = format!("课程{tail} - 小张 - Microsoft Edge");
            assert!(Browser::Edge.caption(view, &frame).is_none());
        }
        let frame = "课程 和另外 12 个页面 - Microsoft Edge";
        let caption = Browser::Edge.caption(view, frame).unwrap();
        assert_eq!(caption.title, "课程");
        assert!(caption.profile.is_none());
    }

    #[test]
    fn reject_private_guest_and_unknown_window_markers() {
        let ordinary = Caption {
            title: "课程",
            profile: None,
        };
        for label in [
            "访客",
            "無痕模式",
            "Guest profile",
            "Incognito",
            "InPrivate 浏览",
            "来宾个人资料",
        ] {
            assert!(!Browser::Chrome.ordinary_profile(label, "view_1018", &ordinary));
            assert!(!Browser::Edge.ordinary_profile(label, "view_1009", &ordinary));
        }
        for name in [
            "页面 - Google Chrome（无痕）",
            "页面 - Google Chrome（访客）",
            "页面 - Google Chrome (Incognito)",
            "页面 - Google Chrome - 隐身",
            "页面 - Google Chrome（未知状态）",
        ] {
            assert!(
                Browser::Chrome
                    .caption(name, "页面 - Google Chrome")
                    .is_none()
            );
        }
        for (view, frame) in [
            (
                "页面 - Microsoft Edge (InPrivate)",
                "页面 - 个人 - Microsoft Edge",
            ),
            (
                "页面 - Microsoft Edge (来宾)",
                "页面 - [访客] - Microsoft Edge",
            ),
            (
                "页面 - Microsoft Edge",
                "页面 - [InPrivate] - Microsoft\u{200b} Edge",
            ),
            (
                "页面 - Microsoft Edge",
                "页面 - [未知状态] - Microsoft Edge",
            ),
            ("Guest - Microsoft Edge", "Guest - Microsoft Edge"),
        ] {
            assert!(Browser::Edge.caption(view, frame).is_none());
        }
    }
}
