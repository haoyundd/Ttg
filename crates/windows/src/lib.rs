//! Windows 专属适配层。系统原始句柄在本层内获取和释放。
pub mod browser;
mod desktop;
pub mod github;
mod icons;
pub mod network_install;
pub mod network_setup;
pub mod pipe;
pub mod protocol;
mod proxy;
pub mod release;
pub mod startup;
pub use desktop::*;
pub use icons::app_icon;
pub use proxy::{parse_ports, proxy_ports};

use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::PathBuf,
    ptr::null_mut,
};
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization::ConvertSidToStringSidW, *},
    System::{RemoteDesktop::ProcessIdToSessionId, Threading::*},
};

/// 处理空句柄和 INVALID_HANDLE_VALUE，调用方必须交出唯一所有权。
pub(crate) fn owned(h: HANDLE) -> std::io::Result<OwnedHandle> {
    if h.is_null() || h == INVALID_HANDLE_VALUE {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(unsafe { OwnedHandle::from_raw_handle(h) })
    }
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub fn session(pid: u32) -> Option<u32> {
    let mut id = 0;
    (unsafe { ProcessIdToSessionId(pid, &mut id) } != 0).then_some(id)
}

pub fn process_handle(pid: u32) -> std::io::Result<OwnedHandle> {
    owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) })
}

/// 文件路径仅用于从系统读取图标、校验服务身份和提取短名，不传递给界面或日志。
pub fn image_path(process: &OwnedHandle) -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut path = [0u16; 2048];
    let mut n = path.len() as u32;
    (unsafe { QueryFullProcessImageNameW(process.as_raw_handle(), 0, path.as_mut_ptr(), &mut n) }
        != 0)
        .then(|| PathBuf::from(std::ffi::OsString::from_wide(&path[..n as usize])))
}

/// 获取进程创建时间，避开已经退出且 PID 被复用的情况。
pub fn creation_second(process: &OwnedHandle) -> Option<i64> {
    let mut times = [FILETIME::default(); 4];
    if unsafe {
        GetProcessTimes(
            process.as_raw_handle(),
            &mut times[0],
            &mut times[1],
            &mut times[2],
            &mut times[3],
        )
    } == 0
    {
        return None;
    }
    Some(
        (((times[0].dwHighDateTime as i64) << 32) | times[0].dwLowDateTime as i64) / 10_000_000
            - 11_644_473_600,
    )
}

/// 读取进程令牌的用户 SID。避免读取用户名、命令行或窗口标题。
pub fn user_sid(process: &OwnedHandle) -> Option<String> {
    unsafe {
        let mut raw = null_mut();
        if OpenProcessToken(process.as_raw_handle(), TOKEN_QUERY, &mut raw) == 0 {
            return None;
        }
        let token = owned(raw).ok()?;
        let mut info = [0usize; 128];
        let mut size = 0;
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            info.as_mut_ptr().cast(),
            size_of_val(&info) as u32,
            &mut size,
        ) == 0
        {
            return None;
        }
        let sid = (*info.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        let mut text = null_mut();
        if ConvertSidToStringSidW(sid, &mut text) == 0 {
            return None;
        }
        let mut n = 0;
        while *text.add(n) != 0 {
            n += 1;
        }
        let value = String::from_utf16_lossy(std::slice::from_raw_parts(text, n));
        LocalFree(text.cast());
        Some(value)
    }
}

/// 只在当前帧内复用短名和创建时间，不缓存句柄、完整路径或跨帧的 PID 映射。
pub struct ProcessIdentity {
    created: i64,
    key: String,
}

impl ProcessIdentity {
    /// 同一批延迟事件只打开一次进程。系统和未归属流量无需访问进程。
    pub fn read(pid: u32) -> Self {
        let resolve = || {
            let handle = process_handle(pid).ok()?;
            let created = creation_second(&handle)?;
            let path = image_path(&handle)?;
            Some(Self {
                created,
                key: ttg_core::app_key(&path.file_name()?.to_string_lossy()),
            })
        };
        if pid != 0
            && pid != 4
            && let Some(identity) = resolve()
        {
            return identity;
        }
        Self {
            created: i64::MIN,
            key: if pid == 4 {
                ttg_core::SYSTEM
            } else {
                ttg_core::UNKNOWN
            }
            .into(),
        }
    }

    /// 每条事件独立校验创建时间，避免把 PID 复用前的流量归到现在的进程。
    pub fn name_at(&self, at: i64) -> &str {
        if self.created <= at {
            &self.key
        } else {
            ttg_core::UNKNOWN
        }
    }
}

/// 单次前台查询与流量批处理沿用相同的创建时间校验。
pub fn name_at(pid: u32, at: i64) -> String {
    ProcessIdentity::read(pid).name_at(at).into()
}

/// 沿用旧版的单用户互斥量，防止同时写入两份使用记录。
pub fn claim_recorder() -> anyhow::Result<OwnedHandle> {
    let sid = user_sid(&process_handle(std::process::id())?)
        .ok_or_else(|| anyhow::anyhow!("无法确认登录身份"))?;
    let key = wide(&format!("Local\\Ttg.{sid}"));
    let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, key.as_ptr()) };
    let exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let lock = owned(mutex)?;
    anyhow::ensure!(!exists, "旧版 Ttg 仍在运行，请先从旧版托盘退出，然后重试。");
    Ok(lock)
}
