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

/// 网络工作线程专用。无令牌、无正文、无设备信息，不接受重定向或自动认证。
pub fn latest() -> Result<Release> {
    let started = Instant::now();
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
            w!("api.github.com"),
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        ))?;
        let req = Handle::take(WinHttpOpenRequest(
            connection.0,
            w!("GET"),
            w!("/repos/haoyundd/Ttg/releases/latest"),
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
            ) != 0
                && status == 200,
            "GitHub 暂不可用"
        );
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
                return parse_latest(&result);
            }
            ensure!(result.len() + n as usize <= MAX_RESPONSE, "响应过大");
            result.extend_from_slice(&buffer[..n as usize]);
        }
    }
}

#[test]
#[ignore = "手动验证公开的 GitHub 发布元数据，离线测试不访问外网"]
fn public_release_metadata() {
    let result = latest().unwrap();
    eprintln!(
        "GitHub latest v{}，说明长度 {}",
        result.version,
        result.notes.chars().count()
    );
    assert!(ttg_core::updates::release_url(&result.version).is_ok());
}
