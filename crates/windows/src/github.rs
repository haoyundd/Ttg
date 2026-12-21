//! 可选的匿名版本查询。固定主机、路径和请求头，沿用 Windows 证书校验及系统代理。
use anyhow::{Result, ensure};
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use ttg_core::updates::{MAX_RESPONSE, Release, parse_latest};
use windows_sys::{Win32::Networking::WinHttp::*, w};

struct Handle(*mut c_void);

impl Handle {
    /// WinHTTP 句柄不能交给普通的 CloseHandle。
    fn take(raw: *mut c_void) -> Result<Self> {
        ensure!(!raw.is_null(), "无法创建版本检查请求");
        Ok(Self(raw))
    }
}

impl Drop for Handle {
    /// 依据 Rust 局部变量的逆序析构先释放请求，再释放连接和会话。
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

#[derive(Clone, Copy)]
enum Source {
    Api,
    LatestPage,
}

/// 只从固定大小的缓冲读取指定响应头，不跟随地址，也不记录其他响应信息。
fn header(request: &Handle, key: *const u16) -> Option<String> {
    let mut value = [0u16; 256];
    let mut bytes = size_of_val(&value) as u32;
    let ok = unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_CUSTOM,
            key,
            value.as_mut_ptr().cast(),
            &mut bytes,
            null_mut(),
        )
    };
    if ok == 0 || !bytes.is_multiple_of(2) {
        return None;
    }
    String::from_utf16(value.get(..bytes as usize / 2)?).ok()
}

/// 只有明确的匿名额度耗尽才使用发布页。离线、拒绝访问和其他 HTTP 失败均不追加请求。
fn exhausted(status: u32, remaining: Option<&str>) -> bool {
    matches!(status, 403 | 429) && remaining == Some("0")
}

/// 发布页只读响应头。不允许外部站点、其他仓库、预发布、查询参数或编码过的路径。
fn page_release(status: u32, location: &str) -> Result<Release> {
    ensure!(status == 302, "发布页响应无效");
    let version = location
        .rsplit_once("/v")
        .map_or("", |(_, version)| version);
    ensure!(
        ttg_core::updates::release_url(version)? == location,
        "发布页来源不符"
    );
    Ok(Release {
        version: version.into(),
        notes: String::new(),
    })
}

/// 单次匿名查询，禁用自动跳转、自动认证和 Cookie。仅 API 配额耗尽时返回空值。
fn request(source: Source) -> Result<Option<Release>> {
    let started = Instant::now();
    let (host, verb, path) = match source {
        Source::Api => (
            w!("api.github.com"),
            w!("GET"),
            w!("/repos/haoyundd/Ttg/releases/latest"),
        ),
        Source::LatestPage => (
            w!("github.com"),
            w!("HEAD"),
            w!("/haoyundd/Ttg/releases/latest"),
        ),
    };
    // 所有指针均指向本次同步调用期间有效的缓冲区或静态 UTF-16 字面量。
    unsafe {
        let session = Handle::take(WinHttpOpen(
            w!("Ttg-Desktop"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        ensure!(
            WinHttpSetTimeouts(session.0, 4000, 5000, 5000, 7000) != 0,
            "无法设置网络超时"
        );
        let connection = Handle::take(WinHttpConnect(
            session.0,
            host,
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        ))?;
        let req = Handle::take(WinHttpOpenRequest(
            connection.0,
            verb,
            path,
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let disabled =
            WINHTTP_DISABLE_AUTHENTICATION | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS;
        ensure!(
            WinHttpSetOption(
                req.0,
                WINHTTP_OPTION_DISABLE_FEATURE,
                (&raw const disabled).cast(),
                size_of::<u32>() as u32
            ) != 0,
            "无法限制版本检查请求"
        );
        ensure!(
            WinHttpSendRequest(req.0, null(), 0, null(), 0, 0, 0) != 0
                && WinHttpReceiveResponse(req.0, null_mut()) != 0,
            "无法访问 GitHub"
        );
        let mut status = 0_u32;
        let mut len = size_of::<u32>() as u32;
        ensure!(
            WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&raw mut status).cast(),
                &mut len,
                null_mut()
            ) != 0,
            "GitHub 暂不可用"
        );
        if matches!(source, Source::LatestPage) {
            let location = header(&req, w!("Location")).unwrap_or_default();
            return page_release(status, &location).map(Some);
        }
        if status != 200 && exhausted(status, header(&req, w!("X-RateLimit-Remaining")).as_deref())
        {
            return Ok(None);
        }
        ensure!(status == 200, "GitHub 暂不可用");
        let mut result = Vec::new();
        let mut buffer = [0_u8; 8192];
        loop {
            ensure!(started.elapsed() < Duration::from_secs(20), "检查超时");
            let mut n = 0;
            ensure!(
                WinHttpReadData(
                    req.0,
                    buffer.as_mut_ptr().cast(),
                    buffer.len() as u32,
                    &mut n
                ) != 0,
                "读取版本失败"
            );
            if n == 0 {
                return parse_latest(&result).map(Some);
            }
            ensure!(result.len() + n as usize <= MAX_RESPONSE, "响应过大");
            result.extend_from_slice(&buffer[..n as usize]);
        }
    }
}

/// 查询正式发布的版本和说明。调用方根据用户的最新授权决定是否启用受限备用查询。
pub fn latest() -> Result<Option<Release>> {
    request(Source::Api)
}

/// 只获取本项目最新正式发布的版本号，不重试受限的 API。
pub fn latest_from_page() -> Result<Release> {
    request(Source::LatestPage)?.ok_or_else(|| anyhow::anyhow!("未获取到公开版本"))
}

#[test]
fn require_explicit_limit_and_canonical_release() {
    for code in [403, 429] {
        assert!(exhausted(code, Some("0")));
        assert!(!exhausted(code, None));
        assert!(!exhausted(code, Some("12")));
    }
    for code in [200, 301, 401, 404, 500] {
        assert!(!exhausted(code, Some("0")));
    }
    let url = "https://github.com/haoyundd/Ttg/releases/tag/v0.3.10";
    let release = page_release(302, url).unwrap();
    assert_eq!(release.version, "0.3.10");
    assert!(release.notes.is_empty());
    assert!(page_release(200, url).is_err());
    for link in [
        url.replace("https:", "http:"),
        url.replace("github.com", "github.com.example.org"),
        url.replace("haoyundd", "another"),
        url.replace("v0.3.10", "v0.03.10"),
        format!("{url}-rc1"),
        format!("{url}?next=/v0.3.10"),
        format!("{url}#abc"),
        format!("{url}%2f.."),
        String::new(),
    ] {
        assert!(page_release(302, &link).is_err());
    }
}

#[test]
#[ignore = "手动验证公开的 GitHub 发布元数据，离线测试不访问外网"]
fn public_release_metadata() {
    let result = latest()
        .unwrap()
        .unwrap_or_else(|| latest_from_page().unwrap());
    eprintln!(
        "GitHub latest v{}，说明长度 {}",
        result.version,
        result.notes.chars().count()
    );
    assert!(ttg_core::updates::release_url(&result.version).is_ok());
}

#[test]
#[ignore = "单独验收 GitHub 官方最新发布页，无需访问 REST 接口"]
fn public_release_page() {
    let result = latest_from_page().unwrap();
    eprintln!("GitHub release page v{}", result.version);
    assert!(ttg_core::updates::release_url(&result.version).is_ok());
}
