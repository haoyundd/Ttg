//! 仅供安装包在已获管理员确认时调用。固定名称、固定目录，不接受外部路径或命令。
use anyhow::{Result, ensure};
use std::{
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    ptr::null_mut,
    time::{Duration, Instant},
};
use ttg_windows::pipe::SERVICE;
use windows_service::{
    Error,
    service::{
        Service, ServiceAccess, ServiceErrorControl, ServiceInfo, ServiceStartType, ServiceState,
        ServiceType,
    },
    service_manager::{ServiceManager, ServiceManagerAccess},
};
use windows_sys::Win32::{
    Foundation::ERROR_SERVICE_DOES_NOT_EXIST,
    System::Com::CoTaskMemFree,
    UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath},
};

/// 不能让高权限服务引用用户可写的便携包路径或经目录联接重定向的路径。
fn location() -> Result<PathBuf> {
    let mut text = null_mut();
    let root = unsafe {
        ensure!(
            SHGetKnownFolderPath(&FOLDERID_ProgramFiles, 0, null_mut(), &mut text) == 0
                && !text.is_null(),
            "无法定位系统程序目录"
        );
        let mut n = 0;
        while *text.add(n) != 0 {
            n += 1;
        }
        let path = PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(text, n)));
        CoTaskMemFree(text.cast());
        path
    };
    let dir = root.join("Ttg");
    let target = dir.join("ttg-network.exe");
    let canonical = root.canonicalize()?.join("Ttg").join("ttg-network.exe");
    ensure!(
        std::env::current_exe()?.canonicalize()? == canonical
            && target.canonicalize()? == canonical,
        "仅允许在系统程序目录管理 Ttg 服务"
    );
    Ok(target)
}

fn wait(service: &Service, expected: ServiceState) -> Result<()> {
    let start = Instant::now();
    while service.query_status()?.current_state != expected {
        ensure!(
            start.elapsed() < Duration::from_secs(12),
            "网络服务状态变更超时"
        );
        std::thread::sleep(Duration::from_millis(150));
    }
    Ok(())
}

/// 仅管理已核对镜像路径的自有服务。新装后启动失败时移除未就绪的服务条目。
pub fn manage(action: &str) -> Result<()> {
    ensure!(
        matches!(action, "--install" | "--stop" | "--remove"),
        "无效安装操作"
    );
    let target = location()?;
    let manager = ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    )?;
    let access = ServiceAccess::QUERY_STATUS
        | ServiceAccess::QUERY_CONFIG
        | ServiceAccess::CHANGE_CONFIG
        | ServiceAccess::START
        | ServiceAccess::STOP
        | ServiceAccess::DELETE;
    let mut created = false;
    let service = match manager.open_service(SERVICE, access) {
        Err(Error::Winapi(e)) if e.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32) => {
            if action != "--install" {
                return Ok(());
            }
            created = true;
            let config = ServiceInfo {
                name: SERVICE.into(),
                display_name: "Ttg 分应用网络统计".into(),
                service_type: ServiceType::OWN_PROCESS,
                start_type: ServiceStartType::AutoStart,
                error_control: ServiceErrorControl::Normal,
                executable_path: target.clone(),
                launch_arguments: vec![],
                dependencies: vec![],
                account_name: None,
                account_password: None,
            };
            manager.create_service(&config, access)?
        }
        other => other?,
    };
    let config = service.query_config()?;
    let path = config.executable_path.to_string_lossy();
    ensure!(
        path.as_ref() == format!("\"{}\"", target.display())
            && config.service_type == ServiceType::OWN_PROCESS,
        "同名服务的路径不匹配，已取消操作"
    );
    if action == "--install" {
        let result = (|| -> Result<()> {
            service.set_description(
                "仅在 Ttg 客户端授权连接后汇总当前会话的网络字节数，不保存通信内容。",
            )?;
            if service.query_status()?.current_state == ServiceState::Stopped {
                service.start::<&str>(&[])?;
            }
            wait(&service, ServiceState::Running)
        })();
        if created && result.is_err() {
            let _ = service.stop();
            let _ = service.delete();
        }
        return result;
    }
    let state = service.query_status()?.current_state;
    if state != ServiceState::Stopped {
        if state != ServiceState::StopPending {
            service.stop()?;
        }
        wait(&service, ServiceState::Stopped)?;
    }
    if action == "--remove" {
        service.delete()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn developer_build_cannot_register_as_service() {
        // 只做目录校验，测试本身绝不访问服务管理器的写接口。
        assert!(super::location().is_err());
    }
}
