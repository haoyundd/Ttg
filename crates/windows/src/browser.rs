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

impl Browser {
    /// 匹配真实窗口根节点的产品后缀。隐私、来宾及未知后缀一律在读取地址前拒绝。
    fn ordinary_title(self, name: &str) -> Option<&str> {
        let suffix = match self {
            Self::Chrome => " - Google Chrome",
            Self::Edge => " - Microsoft Edge",
        };
        let title = name.strip_suffix(suffix)?.trim();
        if title.is_empty() || private_marker(title) {
            None
        } else {
            Some(title)
        }
    }

    /// 用户配置按钮是第二个独立信号。遇到未验证的语言或控件形态时宁可缺测。
    fn ordinary_profile(self, profile: &str) -> bool {
        let name = profile.trim().to_lowercase();
        if name.is_empty() || private_marker(&name) {
            return false;
        }
        match self {
            Self::Chrome => {
                matches!(name.as_str(), "您" | "你" | "you" | "个人" | "個人")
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

    /// 沿已验证的浏览器工具栏路径逐级查找，私密和无法判断的窗口一律不读地址。
    fn inspect(&self, req: &Request) -> WinResult<Reading> {
        if !req.current() {
            return Ok(Reading::Skipped);
        }
        let (frame, bar, profile) = match req.browser {
            Browser::Chrome => ("BrowserFrameViewWin", "ToolbarView", "AvatarToolbarButton"),
            Browser::Edge => (
                "EdgeBrowserFrameViewWin",
                "EdgeToolbarView",
                "EdgeAvatarToolbarButton",
            ),
        };
        unsafe {
            let root = self.0.ElementFromHandle(HWND(req.hwnd as *mut _))?;
            if root.CurrentProcessId()? as u32 != req.pid {
                return Ok(Reading::Skipped);
            }
            let view = self.child(&root, "BrowserRootView")?;
            let name = view.CurrentName()?.to_string();
            let Some(title) = req.browser.ordinary_title(&name) else {
                return Ok(Reading::Skipped);
            };
            let mut toolbar = view.clone();
            for class in [
                "NonClientView",
                frame,
                "BrowserView",
                "TopContainerView",
                bar,
            ] {
                toolbar = self.child(&toolbar, class)?;
            }
            if toolbar.CurrentControlType()? != UIA_ToolBarControlTypeId
                || toolbar.CurrentIsOffscreen()?.as_bool()
            {
                return Ok(Reading::Skipped);
            }
            let avatar = self.child(&toolbar, profile)?;
            if avatar.CurrentControlType()? != UIA_ButtonControlTypeId
                || !req
                    .browser
                    .ordinary_profile(&avatar.CurrentName()?.to_string())
            {
                return Ok(Reading::Skipped);
            }
            let location = self.child(&toolbar, "LocationBarView")?;
            let edit = self.child(&location, "OmniboxViewViews")?;
            // 用户正在输入时不得读取文本。跨进程服务失败或状态改变时也不能沿用旧地址。
            if !req.current()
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
                || !req.current()
            {
                return Ok(Reading::Skipped);
            }
            let label = if req.options.mode == WebMode::Pages {
                title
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
        assert_eq!(
            Browser::Chrome.ordinary_title("课程 - Google Chrome"),
            Some("课程")
        );
        assert!(Browser::Edge.ordinary_profile("个人 个人资料，请检查通知"));
        assert!(Browser::Chrome.ordinary_profile("您"));
        assert!(
            Browser::Edge
                .ordinary_title("课程 - Google Chrome")
                .is_none()
        );
        assert!(!Browser::Chrome.ordinary_profile("未验证的名称"));
        assert!(!Browser::Edge.ordinary_profile(""));
    }

    #[test]
    fn reject_private_guest_and_unknown_window_markers() {
        for label in [
            "访客",
            "無痕模式",
            "Guest profile",
            "Incognito",
            "InPrivate 浏览",
            "来宾个人资料",
        ] {
            assert!(!Browser::Chrome.ordinary_profile(label));
            assert!(!Browser::Edge.ordinary_profile(label));
        }
        assert!(
            Browser::Chrome
                .ordinary_title("页面 - Google Chrome（无痕）")
                .is_none()
        );
        assert!(
            Browser::Edge
                .ordinary_title("页面 - Microsoft Edge (InPrivate)")
                .is_none()
        );
        assert!(
            Browser::Edge
                .ordinary_title("Guest - Microsoft Edge")
                .is_none()
        );
    }
}
