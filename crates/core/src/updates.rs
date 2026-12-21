//! 公开版本元数据。只允许稳定版本和本仓库的固定发布页，不把远程 URL 传给界面。
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

pub const MAX_RESPONSE: usize = 256 * 1024;
const NOTE_LENGTH: usize = 3000;
const DAY: i64 = 86_400;
const CURRENT: &str = env!("CARGO_PKG_VERSION");

/// 仅接受无前导零的三段十进制版本号。拒绝符号、预发布后缀和路径片段。
fn numbers(version: &str) -> Option<[u32; 3]> {
    let mut input = version.split('.');
    let mut parts = [0; 3];
    for part in &mut parts {
        let text = input.next()?;
        if text.len() > 1 && text.starts_with('0') || !text.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        *part = text.parse().ok()?;
    }
    input.next().is_none().then_some(parts)
}

/// 链接始终由本地常量和已核实的纯数字版本拼成。
pub fn release_url(version: &str) -> Result<String> {
    ensure!(numbers(version).is_some(), "版本号无效");
    Ok(format!(
        "https://github.com/haoyundd/Ttg/releases/tag/v{version}"
    ))
}

#[derive(Deserialize)]
struct Metadata {
    tag_name: String,
    html_url: String,
    draft: bool,
    prerelease: bool,
    body: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Release {
    pub version: String,
    pub notes: String,
}

/// 限制通知的体积。保留换行和纯文本，过滤控制字符和改变文本方向的标记。
fn plain(text: &str) -> String {
    let mut chars = text.trim().chars().filter(|c| {
        *c == '\n'
            || (!c.is_control() && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
    });
    let mut note: String = chars.by_ref().take(NOTE_LENGTH).collect();
    if chars.next().is_some() {
        note.push('…');
    }
    note
}

/// 只解析更新提醒需要的字段。外部链接、附件地址和 HTML 均不参与跳转。
pub fn parse_latest(bytes: &[u8]) -> Result<Release> {
    ensure!(bytes.len() <= MAX_RESPONSE, "响应过大");
    let meta: Metadata = serde_json::from_slice(bytes)?;
    ensure!(!meta.draft && !meta.prerelease, "不是正式发布版本");
    let version = meta.tag_name.strip_prefix('v').unwrap_or_default();
    ensure!(meta.html_url == release_url(version)?, "发布页来源不符");
    Ok(Release {
        version: version.into(),
        notes: plain(meta.body.as_deref().unwrap_or_default()),
    })
}

/// 与统计数据分开保存。先记录尝试时间再发请求，离线、限流或中途退出均不立即重试。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UpdateLog {
    pub attempted: Option<i64>,
    pub succeeded: bool,
    shown: Option<String>,
    pending: Option<Release>,
}

impl UpdateLog {
    /// 发生系统回拨时保留原时间。应用重启也不得绕开一天一次的限制。
    pub fn due(&self, now: i64) -> bool {
        now > 0 && self.attempted.is_none_or(|t| now.saturating_sub(t) >= DAY)
    }

    /// 在副本上预留请求，调用方必须在持久化成功后才能联网。
    pub fn reserve(&self, now: i64) -> Option<Self> {
        self.due(now).then(|| Self {
            attempted: Some(now),
            succeeded: false,
            ..self.clone()
        })
    }

    /// 已看过的更高版本和当前软件版本都不能再次触发提醒。
    fn newer(&self, version: &str) -> bool {
        let Some(candidate) = numbers(version) else {
            return false;
        };
        numbers(CURRENT).is_some_and(|current| candidate > current)
            && self
                .shown
                .as_deref()
                .and_then(numbers)
                .is_none_or(|seen| candidate > seen)
    }

    /// 有效响应覆盖待展示内容，已撤回的版本不再推介。请求失败时不调用此方法。
    pub fn complete(&mut self, release: Release) {
        self.succeeded = true;
        self.pending = self.newer(&release.version).then_some(release);
    }

    /// 重新检查本地缓存，避免升级后旧通知仍显示。
    pub fn pending(&self) -> Option<&Release> {
        self.pending
            .as_ref()
            .filter(|r| self.newer(&r.version) && r.notes.chars().count() <= NOTE_LENGTH + 1)
    }

    /// 只确认当前已挂载到可见窗口的版本。过期窗口不应吞掉后到的新版。
    pub fn acknowledge(&mut self, version: &str) -> Result<()> {
        ensure!(
            self.pending().is_some_and(|p| p.version == version),
            "版本提醒已变化"
        );
        self.shown = Some(version.to_owned());
        self.pending = None;
        Ok(())
    }

    /// 用户撤回许可时丢弃未读说明，保留限频和已读信息。
    pub fn dismiss(&mut self) {
        self.pending = None;
    }

    /// 只允许界面请求打开当前或刚展示过的版本。
    pub fn announced(&self, version: &str) -> bool {
        self.shown.as_deref() == Some(version)
            || self.pending().is_some_and(|p| p.version == version)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// 构造独立于公开仓库的稳定版响应。
    fn sample(version: &str) -> serde_json::Value {
        json!({"tag_name":format!("v{version}"),"draft":false,"prerelease":false,
            "html_url":format!("https://github.com/haoyundd/Ttg/releases/tag/v{version}"),"body":null})
    }

    /// 模拟界面外部无法控制的 JSON 序列化过程。
    fn parsed(value: serde_json::Value) -> Result<Release> {
        parse_latest(&serde_json::to_vec(&value)?)
    }

    #[test]
    fn rejects_foreign_links_bad_tags_and_unstable_releases() {
        for v in [
            "",
            "+1.0.0",
            "0.3.05",
            "0..3",
            "0.3.5/..",
            "0.4",
            "1.2.3.4",
            "0.3.5-rc1",
            "4294967296.0.0",
        ] {
            assert!(parsed(sample(v)).is_err(), "{v}");
            assert!(release_url(v).is_err());
        }
        for name in ["draft", "prerelease"] {
            let mut meta = sample("0.3.5");
            meta[name] = json!(true);
            assert!(parsed(meta).is_err());
        }
        for url in [
            "https://github.com/other/Ttg/releases/tag/v0.3.5",
            "https://github.com/haoyundd/Ttg/releases/tag/v0.3.4",
            "javascript:alert(1)",
        ] {
            let mut meta = sample("0.3.5");
            meta["html_url"] = json!(url);
            assert!(parsed(meta).is_err());
        }
        assert!(parse_latest(b"{}").is_err());
        assert!(parse_latest(&vec![b' '; MAX_RESPONSE + 1]).is_err());
    }

    #[test]
    fn strips_controls_and_bounds_unicode_without_parsing_markup() {
        let mut meta = sample("0.3.5");
        meta["body"] = json!(format!("<b>说明</b>\r\n\u{202e}\0{}", "文".repeat(5000)));
        let note = parsed(meta).unwrap().notes;
        assert!(note.starts_with("<b>说明</b>\n文"));
        assert_eq!(note.chars().count(), NOTE_LENGTH + 1);
        assert!(note.ends_with('…'));
    }

    #[test]
    fn compares_numerically_and_deduplicates_across_restarts() {
        let mut log = UpdateLog::default();
        let mut seen = vec![];
        assert!(numbers("0.3.10") > numbers("0.3.5"));
        // 旧公开版、内部候选版和当前版本均不应触发升级提示，未来版本按数值比较。
        let (first, second) = if CURRENT == "0.3.5" {
            ("0.3.6", "0.3.10")
        } else {
            ("999.0.5", "999.0.10")
        };
        for v in [
            "0.3.1", "0.3.3", "0.3.4", CURRENT, first, first, second, first,
        ] {
            log.complete(parsed(sample(v)).unwrap());
            log = serde_json::from_slice(&serde_json::to_vec(&log).unwrap()).unwrap();
            if log.pending().is_some() {
                assert!(log.acknowledge("1.0.0").is_err());
                seen.push(v);
                log.acknowledge(v).unwrap();
                assert!(log.pending().is_none());
            }
        }
        assert_eq!(seen, [first, second]);
    }

    #[test]
    fn reserves_before_network_and_tolerates_clock_rollback() {
        let log = UpdateLog::default().reserve(100_000).unwrap();
        for now in [1, 99_999, 100_000, 186_399] {
            assert!(log.reserve(now).is_none());
        }
        assert_eq!(log.reserve(186_400).unwrap().attempted, Some(186_400));
    }
}
