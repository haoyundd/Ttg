//! 仅处理当前前台网页。原始地址只在解析函数内短暂存在，不进报表、日志或持久化类型。
use crate::{Presence, Settings};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::{Host, Url};

#[derive(Default, Debug, Copy, Clone, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WebMode {
    #[default]
    Off,
    Sites,
    Pages,
}

/// 默认不开启。名单采用完整域名及其子域名，空的允许名单绝不退回全部记录。
#[derive(Default, Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct WebSettings {
    pub mode: WebMode,
    /// 仅在用户选择后跳过空闲时段。旧记录和升级前的前台计时规则不变。
    pub active_only: bool,
    pub only_listed: bool,
    pub domains: Vec<String>,
}

impl WebSettings {
    /// 读取地址栏和写入网页时段共用此规则。输入状态未知时不能推断为活跃。
    pub fn records(&self, state: Presence) -> bool {
        self.mode != WebMode::Off && state.lit() && (!self.active_only || state == Presence::Active)
    }

    /// 不允许把用户复制的整条网址、凭证或查询参数当成名单项持久化。
    pub fn validate(&self) -> Result<()> {
        ensure!(self.domains.len() <= 256, "网站名单最多包含 256 个域名");
        ensure!(
            !self.only_listed || !self.domains.is_empty() || self.mode == WebMode::Off,
            "请至少指定一个要记录的网站"
        );
        for value in &self.domains {
            ensure!(
                domain(value).is_some(),
                "请输入有效域名，例如 example.com，无需协议、路径或端口"
            );
        }
        Ok(())
    }

    /// 后缀匹配要检查点边界，避免 notexample.com 意外命中 example.com。
    pub fn permits(&self, host: &str) -> bool {
        if self.mode == WebMode::Off {
            return false;
        }
        let listed = self
            .domains
            .iter()
            .filter_map(|s| domain(s))
            .any(|pattern| {
                host == pattern
                    || host
                        .strip_suffix(&pattern)
                        .is_some_and(|prefix| prefix.ends_with('.'))
            });
        self.only_listed == listed
    }
}

/// 只接受正式域名，跳过浏览器内部页、IP、回环、局域网单标签和用户输入中的非法字符。
pub fn domain(value: &str) -> Option<String> {
    if value.is_empty()
        || value.len() > 1024
        || value.contains([':', '/', '\\', '?', '#', '@', '%', '*'])
        || value.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    let Host::Domain(host) = Host::parse(value.strip_suffix('.').unwrap_or(value)).ok()? else {
        return None;
    };
    if !host.contains('.')
        || host.len() > 253
        || [".localhost", ".local", ".internal", ".lan", ".home.arpa"]
            .iter()
            .any(|s| host.ends_with(s))
        || !host.split('.').all(|s| {
            !s.is_empty()
                && s.len() <= 63
                && !s.starts_with('-')
                && !s.ends_with('-')
                && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
    {
        return None;
    }
    Some(host)
}

/// 明确支持的进程白名单。应用隐私规则比网页设置拥有更高优先级。
pub fn can_read_browser(prefs: &Settings, app: &str) -> bool {
    prefs.recording()
        && prefs.web.mode != WebMode::Off
        && matches!(app, "chrome" | "msedge")
        && !prefs.rules.get(app).is_some_and(|r| r.hidden)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WebPage {
    pub host: String,
    /// 空串表示当时仅记录网站，不包含任何页面信息。
    pub page_id: String,
    pub title: String,
}

impl WebPage {
    /// 只在页面模式下给路径生成加盐标识。普通查询参数和锚点不参与分组。
    pub fn identify(
        address: &str,
        title: &str,
        settings: &WebSettings,
        salt: &[u8; 32],
    ) -> Option<Self> {
        if settings.mode == WebMode::Off
            || address.is_empty()
            || address.len() > 8192
            || address.chars().any(|c| c.is_control())
            || address.contains('\\')
        {
            return None;
        }
        // Chromium 常省略协议。参数里的回跳网址不能被误认成当前地址的协议或域名。
        let (explicit, rest) = match address.split_once("://") {
            Some((scheme, rest)) if !scheme.contains(['/', '?', '#']) => {
                if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
                    return None;
                }
                (true, rest)
            }
            _ => (false, address),
        };
        let authority = rest.split(['/', '?', '#']).next()?;
        if authority.is_empty() || authority.contains(['@', '%']) || authority.trim() != authority {
            return None;
        }
        let full = if explicit {
            Url::parse(address).ok()?
        } else {
            Url::parse(&format!("https://{address}")).ok()?
        };
        if !full.username().is_empty() || full.password().is_some() {
            return None;
        }
        let host = domain(full.host_str()?)?;
        if !settings.permits(&host) {
            return None;
        }
        let mut page = Self {
            host,
            page_id: String::new(),
            title: String::new(),
        };
        if settings.mode == WebMode::Sites {
            return Some(page);
        }
        let mut hash = Sha256::new();
        hash.update(salt);
        hash.update(page.host.as_bytes());
        hash.update([0]);
        if let Some(port) = full.port() {
            hash.update(port.to_be_bytes())
        }
        hash.update([0]);
        hash.update(full.path().as_bytes());
        // 仅对白名单视频站的公开内容编号做摘要，不把搜索词、分享标记或登录令牌写进标识。
        let key = match page.host.as_str() {
            "youtube.com" | "www.youtube.com" | "m.youtube.com" if full.path() == "/watch" => {
                Some("v")
            }
            "bilibili.com" | "www.bilibili.com" if full.path().starts_with("/video/") => Some("p"),
            _ => None,
        };
        if let Some(k) = key
            && let Some((_, id)) = full.query_pairs().find(|(key, _)| key == k)
            && (1..=32).contains(&id.len())
            && id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            && !(k == "p" && id == "1")
        {
            hash.update([0]);
            hash.update(id.as_bytes());
        }
        let digest = hash.finalize();
        page.page_id = digest[..16].iter().map(|b| format!("{b:02x}")).collect();
        // 加载中的浏览器有时把地址本身用作标题。宁可显示短标识也不要把它写入历史。
        page.title = title
            .trim()
            .chars()
            .filter(|&c| safe_char(c))
            .take(150)
            .collect();
        if !page.valid_title() || page.title.contains(address) {
            page.title.clear();
        }
        Some(page)
    }

    /// 标题在写入前再次检查，挡住常见的自动回显地址及方向控制字符。
    pub fn valid_title(&self) -> bool {
        let text = &self.title;
        text.is_empty()
            || (text.chars().count() <= 150
                && text.chars().all(safe_char)
                && !text.to_lowercase().contains(&format!("{}/", self.host))
                && !text.split_whitespace().any(looks_like_location))
    }
}

/// 拒绝地址、路径、查询串和锚点的常见回显形式。保留问句、C# 和「问题 #42」等正常标题。
fn looks_like_location(word: &str) -> bool {
    let token = word.trim_start_matches(['(', '[', '<', '「', '（', '"']);
    if token.contains("://")
        || token.contains('\\')
        || token.starts_with('/')
        || token
            .split_once('?')
            .is_some_and(|(_, query)| !query.is_empty())
        || token.split_once('#').is_some_and(|(prefix, fragment)| {
            fragment.contains('=') || (!prefix.is_empty() && !fragment.is_empty())
        })
    {
        return true;
    }
    // 标题也可能包含与当前域名不同的裸链接，或者浏览器省略了 www 和端口。
    token
        .split_once(['/', '?', '#'])
        .is_some_and(|(prefix, _)| {
            let host = prefix.split(':').next().unwrap_or_default();
            domain(host).is_some() || host.parse::<std::net::IpAddr>().is_ok()
        })
}

/// 保留正常中英文与标点，删除可能伪装域名、干扰界面布局的字符。
fn safe_char(c: char) -> bool {
    !c.is_control()
        && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'|'\u{200b}'..='\u{200f}')
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebVisit {
    pub start: i64,
    pub end: i64,
    pub browser: String,
    pub state: Presence,
    pub page: WebPage,
}

impl WebVisit {
    /// 同一页面的标题可能因未读数或播放进度频繁变化，标题不参与片段划分。
    pub fn consecutive(&self, next: &Self) -> bool {
        self.end == next.start
            && self.browser == next.browser
            && self.state == next.state
            && self.page.host == next.page.host
            && self.page.page_id == next.page.page_id
    }
}
