//! 普通用户只读诊断。只有从设置页明确发起的操作才请求 Windows 管理员确认。
use crate::{
    network_install::{IMAGE, Installation, SETUP, check_config, service_dir},
    owned,
    pipe::SERVICE,
};
use anyhow::{Result, bail, ensure};
use serde::Serialize;
use std::{
    fs::File,
    io,
    os::windows::{ffi::OsStrExt, io::AsRawHandle},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
use windows_service::{
    Error,
    service::{ServiceAccess, ServiceStartType, ServiceState},
    service_manager::{ServiceManager, ServiceManagerAccess},
};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_CANCELLED, ERROR_SERVICE_DOES_NOT_EXIST, WAIT_OBJECT_0},
        System::{
            Com::{
                COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
            },
            Threading::{GetExitCodeProcess, WaitForSingleObject},
        },
        UI::{
            Shell::{
                SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
                ShellExecuteExW,
            },
            WindowsAndMessaging::SW_HIDE,
        },
    },
    core::w,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Missing,
    Stopped,
    Disabled,
    Damaged,
    Running,
    Conflict,
    Unverified,
    Restricted,
}

/// 只有镜像和安装记录可信时可以请求管理权限。服务缺失与无权查询不能混为一谈。
impl Status {
    pub fn manageable(self) -> bool {
        matches!(
            self,
            Self::Missing | Self::Stopped | Self::Disabled | Self::Damaged | Self::Running
        )
    }
}

/// 重试与打开流量页面都不触发安装。单独查询配置，避免每秒采样都计算镜像摘要。
pub fn status() -> Status {
    match inspect() {
        Ok((result, _)) => result,
        Err(_) => Status::Unverified,
    }
}

/// 核对主程序与受保护安装助手，保持助手的只读句柄直到启动完成。
fn inspect() -> Result<(Status, File)> {
    let dir = service_dir()?;
    let install = Installation::read()?;
    let _client = install.client(&std::env::current_exe()?)?;
    let setup = install.component(&dir.join(SETUP))?;
    let result = query(&dir.join(IMAGE), &install).unwrap_or(Status::Restricted);
    Ok((result, setup))
}

/// 不请求服务控制权限。校验已有服务归属后才能将停用、缺文件等状态判为可修复。
fn query(path: &Path, install: &Installation) -> Result<Status> {
    let scm = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)?;
    let service = match scm.open_service(
        SERVICE,
        ServiceAccess::QUERY_CONFIG | ServiceAccess::QUERY_STATUS,
    ) {
        Err(Error::Winapi(e)) if e.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32) => {
            return Ok(Status::Missing);
        }
        result => result?,
    };
    let config = service.query_config()?;
    if check_config(&config, path).is_err() {
        return Ok(Status::Conflict);
    }
    if install.component(path).is_err() {
        return Ok(Status::Damaged);
    }
    if config.start_type == ServiceStartType::Disabled {
        return Ok(Status::Disabled);
    }
    Ok(
        if service.query_status()?.current_state == ServiceState::Running {
            Status::Running
        } else {
            Status::Stopped
        },
    )
}

/// 执行固定的管理动作。前端无法传入路径、参数或命令。等待期间不持有采样器或数据库锁。
pub fn install_or_repair() -> Result<()> {
    static ACTIVE: AtomicBool = AtomicBool::new(false);
    ensure!(
        !ACTIVE.swap(true, Ordering::AcqRel),
        "网络服务正在处理，请稍候"
    );
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            ACTIVE.store(false, Ordering::Release);
        }
    }
    let _guard = Reset;
    let (status, _helper) = inspect()
        .map_err(|_| anyhow::anyhow!("未能核对安装组件。请用当前版本的完整安装包覆盖修复。"))?;
    ensure!(
        status.manageable(),
        "无法安全管理此服务。请先检查服务归属和查询权限。"
    );
    let dir = service_dir()?;
    let exe: Vec<u16> = dir
        .join(SETUP)
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect();
    let cwd: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("runas"),
        lpFile: exe.as_ptr(),
        lpParameters: w!("--install"),
        lpDirectory: cwd.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };
    // ShellExecuteEx 依赖 COM。失败时不尝试其他提权方式，取消后保留原有采集状态。
    let child = unsafe {
        let mode = COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE;
        ensure!(
            CoInitializeEx(std::ptr::null(), mode as u32) >= 0,
            "系统安装窗口初始化失败"
        );
        let ok = ShellExecuteExW(&mut info);
        let error = io::Error::last_os_error();
        CoUninitialize();
        if ok == 0 {
            if error.raw_os_error() == Some(ERROR_CANCELLED as i32) {
                bail!("已取消管理员确认，未更改网络服务。");
            }
            bail!(
                "无法启动网络组件安装程序（系统错误 {}）。",
                error.raw_os_error().unwrap_or_default()
            );
        }
        owned(info.hProcess)?
    };
    let mut code = 1;
    unsafe {
        ensure!(
            WaitForSingleObject(child.as_raw_handle(), 60_000) == WAIT_OBJECT_0,
            "等待安装结果超时。请稍后刷新服务状态。"
        );
        ensure!(
            GetExitCodeProcess(child.as_raw_handle(), &mut code) != 0,
            "无法读取安装结果"
        );
    }
    ensure!(
        code == 0,
        "网络服务未能启动。请检查系统策略或使用完整安装包修复（错误 {code}）。"
    );
    ensure!(
        self::status() == Status::Running,
        "网络服务尚未就绪，请刷新状态后重试。"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_trusted_components_offer_elevation() {
        for s in [
            Status::Missing,
            Status::Stopped,
            Status::Disabled,
            Status::Damaged,
            Status::Running,
        ] {
            assert!(s.manageable());
        }
        for s in [Status::Conflict, Status::Restricted, Status::Unverified] {
            assert!(!s.manageable());
        }
        assert_eq!(
            status(),
            Status::Unverified,
            "测试程序不能成为已安装的客户端"
        );
    }
}
