//! NSIS 只把管理助手放到受保护目录。服务镜像只由同目录内的助手复制，不能指定外部文件。
use anyhow::{Result, ensure};
use std::{
    fs::File,
    io::{self, Seek},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use ttg_windows::{
    network_install::{IMAGE, Installation, SETUP, check_config, regular, service_dir},
    pipe::SERVICE,
};
use windows_service::{
    Error,
    service::{
        Service, ServiceAccess, ServiceErrorControl, ServiceInfo, ServiceStartType, ServiceState,
        ServiceType,
    },
    service_manager::{ServiceManager, ServiceManagerAccess},
};
use windows_sys::Win32::Foundation::ERROR_SERVICE_DOES_NOT_EXIST;

/// 无论从客户端还是安装向导调用，都只允许固定位置的管理助手管理固定服务。
fn location() -> Result<PathBuf> {
    let dir = service_dir()?;
    let tool = dir.join(SETUP);
    ensure!(
        std::env::current_exe()?.canonicalize()? == dir.canonicalize()?.join(SETUP)
            && regular(&tool)?,
        "仅允许使用系统程序目录内的网络安装助手"
    );
    Ok(dir)
}

/// 写入同卷的新文件，校验后才原子替换，不能就地写入原目录中已有的链接或非普通文件。
fn replace_image(
    mut source: File,
    target: &Path,
    verify: impl Fn(&Path) -> Result<()>,
) -> Result<()> {
    if target.try_exists()? {
        ensure!(regular(target)? && target.is_file(), "网络服务文件路径异常");
    }
    let dir = target
        .parent()
        .ok_or_else(|| anyhow::anyhow!("无效服务目录"))?;
    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    source.rewind()?;
    io::copy(&mut source, temp.as_file_mut())?;
    temp.as_file().sync_all()?;
    let temp = temp.into_temp_path();
    verify(&temp)?;
    temp.persist(target)?;
    Ok(())
}

/// 系统停止通知可能稍晚到达。设定截止时间，避免安装器长期等待。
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

/// 停止时等待服务释放内核跟踪句柄；已经停止的服务允许重复修复和卸载。
fn stop(service: &Service) -> Result<()> {
    match service.query_status()?.current_state {
        ServiceState::Stopped => return Ok(()),
        ServiceState::StopPending => (),
        _ => {
            service.stop()?;
        }
    }
    wait(service, ServiceState::Stopped)
}

/// 全新安装与同版本修复使用同一份配置，以便恢复被停用的自有服务。
fn config(target: &Path) -> ServiceInfo {
    ServiceInfo {
        name: SERVICE.into(),
        display_name: "Ttg 分应用网络统计".into(),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: target.into(),
        launch_arguments: vec![],
        dependencies: vec![],
        account_name: None,
        account_password: None,
    }
}

/// 只操作路径、账户和类型均匹配的服务。启动失败时撤销本次新建的服务条目。
pub fn manage(action: &str) -> Result<()> {
    ensure!(
        matches!(
            action,
            "--install" | "--stop" | "--remove" | "--cleanup-legacy"
        ),
        "无效安装操作"
    );
    let dir = location()?;
    let target = dir.join(IMAGE);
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
    let existing = match manager.open_service(SERVICE, access) {
        Err(Error::Winapi(e)) if e.raw_os_error() == Some(ERROR_SERVICE_DOES_NOT_EXIST as i32) => {
            None
        }
        result => Some(result?),
    };
    if let Some(service) = &existing {
        check_config(&service.query_config()?, &target)?;
    }

    // 清理与服务启停完全分开。必须由已配对的受保护助手执行，不接受外部路径。
    if action == "--cleanup-legacy" {
        let install = Installation::read()?;
        let _helper = install.component(&dir.join(SETUP))?;
        return install.cleanup_legacy(&dir);
    }

    if action != "--install" {
        if let Some(service) = &existing {
            stop(service)?;
            if action == "--remove" {
                service.delete()?;
            }
        }
        return Ok(());
    }
    // 先核对新版本，再动当前服务。禁止从主程序所在的自定义目录提权运行或复制可执行文件。
    let install = Installation::read()?;
    let source = install.component(&dir.join(SETUP))?;
    if let Some(service) = &existing {
        stop(service)?;
    }
    if install.component(&target).is_err() {
        replace_image(source, &target, |p| install.component(p).map(drop))?;
    }
    let _image = install.component(&target)?;
    let created = existing.is_none();
    let info = config(&target);
    let service = match existing {
        Some(service) => {
            if service.query_config()?.start_type != ServiceStartType::AutoStart {
                service.change_config(&info)?;
            }
            service
        }
        None => manager.create_service(&info, access)?,
    };
    let result = (|| -> Result<()> {
        check_config(&service.query_config()?, &target)?;
        service
            .set_description("仅在 Ttg 已授权记录时汇总当前会话的网络字节数，不保存通信正文。")?;
        service.start::<&str>(&[])?;
        wait(&service, ServiceState::Running)
    })();
    if created && result.is_err() {
        let _ = service.stop();
        let _ = service.delete();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn developer_build_cannot_register_as_service() {
        assert!(location().is_err());
        assert!(manage(r"D:\Ttg\ttg-network.exe").is_err());
    }

    #[test]
    fn new_install_repair_and_failed_validation_preserve_only_verified_files() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let helper = temp.path().join(SETUP);
        let target = temp.path().join(IMAGE);
        std::fs::write(&helper, b"version one")?;
        replace_image(File::open(&helper)?, &target, |_| Ok(()))?;
        std::fs::write(&helper, b"version two")?;
        assert!(
            replace_image(File::open(&helper)?, &target, |_| anyhow::bail!("校验失败")).is_err()
        );
        assert_eq!(std::fs::read(&target)?, b"version one");
        replace_image(File::open(&helper)?, &target, |_| Ok(()))?;
        assert_eq!(std::fs::read(&target)?, b"version two");
        assert_eq!(std::fs::read_dir(temp.path())?.count(), 2);
        Ok(())
    }
}
