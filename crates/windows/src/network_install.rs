//! 桌面程序允许装到任意本地盘。高权限组件只从系统程序目录加载，身份由安装器写入 HKLM。
mod legacy;
use anyhow::{Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    ffi::{OsStr, OsString},
    fs::{File, OpenOptions},
    io::Read,
    os::windows::{
        ffi::OsStringExt,
        fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Component, Path, PathBuf, Prefix},
    ptr::null_mut,
};
use windows_registry::LOCAL_MACHINE;
use windows_service::service::{ServiceConfig, ServiceType};
use windows_sys::Win32::{
    Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, FILE_SHARE_READ, GetDriveTypeW},
    System::Com::CoTaskMemFree,
    UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath},
};

pub const SETUP: &str = "TtgNetworkSetup.exe";
pub const IMAGE: &str = "ttg-network.exe";
const DESKTOP: &str = "TtgDesktop.exe";
const UNINSTALL: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Ttg";

/// 高权限进程不跟随重解析点，也不从环境变量、前端或命令行取得安装目录。
pub fn service_dir() -> Result<PathBuf> {
    let mut raw = null_mut();
    let root = unsafe {
        ensure!(
            SHGetKnownFolderPath(&FOLDERID_ProgramFiles, 0, null_mut(), &mut raw) == 0
                && !raw.is_null(),
            "无法定位系统程序目录"
        );
        let mut len = 0;
        while *raw.add(len) != 0 {
            len += 1;
        }
        let dir = PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(raw, len)));
        CoTaskMemFree(raw.cast());
        dir
    };
    let dir = root.join("Ttg");
    ensure!(
        dir.canonicalize()? == root.canonicalize()?.join("Ttg"),
        "网络组件目录异常"
    );
    ensure!(regular(&dir)? && dir.is_dir(), "网络组件目录不能是链接");
    Ok(dir)
}

/// 使用链接本身的元数据，不能先跟随链接再判断文件属性。
pub fn regular(path: &Path) -> Result<bool> {
    Ok(path.symlink_metadata()?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0)
}

/// 只识别已有版本创建的独立系统服务。同名但路径、类型或账户不同的服务保持原状。
pub fn check_config(config: &ServiceConfig, image: &Path) -> Result<()> {
    ensure!(
        config.service_type == ServiceType::OWN_PROCESS
            && config.account_name.as_deref() == Some(OsStr::new("LocalSystem"))
            && config.executable_path.as_os_str()
                == OsStr::new(&format!("\"{}\"", image.display())),
        "同名服务的路径、类型或账户不符，已停止操作"
    );
    Ok(())
}

/// 只接受本地盘绝对路径。拒绝网络共享、设备命名空间、相对路径和备用数据流。
fn local_client(folder: &str) -> Result<PathBuf> {
    let path = Path::new(folder);
    let mut components = path.components();
    ensure!(
        matches!(components.next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)))
            && matches!(components.next(), Some(Component::RootDir))
            && components.all(|part| matches!(part, Component::Normal(_)))
            && !folder[2..].contains([':', '"', '\0']),
        "主程序安装目录无效"
    );
    Ok(path.join(DESKTOP))
}

/// 按安装包内最终字节计算摘要。持有只读共享句柄直到身份校验或会话结束，阻止中途替换。
fn verified_file(path: &Path, expected: &str) -> Result<File> {
    ensure!(regular(path)?, "网络组件不能是链接");
    let mut file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .open(path)?;
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && (1..=128 * 1024 * 1024).contains(&meta.len()),
        "组件大小异常"
    );
    ensure!(digest(&mut file)? == expected, "组件与安装包不匹配");
    Ok(file)
}

/// 从当前持有的句柄分段读取，不在校验后重新按文件名打开。
fn digest(file: &mut File) -> Result<String> {
    let mut hash = Sha256::new();
    let mut buf = [0; 32768];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(hex::encode(hash.finalize()))
}

/// 由受保护的整机卸载记录提供路径和两个构建期摘要，不能对可写目录内的程序现场签发信任。
pub struct Installation {
    client: PathBuf,
    desktop_hash: String,
    network_hash: String,
}

impl Installation {
    /// 桌面程序、管理工具和服务必须属于同一次安装。
    pub fn read() -> Result<Self> {
        let key = LOCAL_MACHINE.open(UNINSTALL)?;
        ensure!(
            key.get_string("DisplayName")? == "Ttg"
                && key.get_string("Publisher")? == "Ttg"
                && key.get_string("MainBinaryName")? == DESKTOP
                && key.get_string("DisplayVersion")? == env!("CARGO_PKG_VERSION"),
            "安装记录与本版本不符"
        );
        let dir = key.get_string("InstallLocation")?;
        let folder = dir
            .strip_prefix('"')
            .and_then(|d| d.strip_suffix('"'))
            .ok_or_else(|| anyhow::anyhow!("未找到主程序安装目录"))?;
        let item = Self {
            client: local_client(folder)?,
            desktop_hash: key.get_string("TtgDesktopSHA256")?,
            network_hash: key.get_string("TtgNetworkSHA256")?,
        };
        for value in [&item.desktop_hash, &item.network_hash] {
            ensure!(
                value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()),
                "安装校验信息无效"
            );
        }
        Ok(item)
    }

    /// 先匹配管道对端进程的真实路径，再核对文件内容，绝不在服务中执行客户端程序。
    pub fn client(&self, process: &Path) -> Result<File> {
        ensure!(
            process
                .as_os_str()
                .eq_ignore_ascii_case(self.client.as_os_str()),
            "客户端不属于此安装"
        );
        let drive = super::wide(&self.client.to_string_lossy()[..3]);
        // DRIVE_REMOVABLE、DRIVE_FIXED 和 DRIVE_RAMDISK 均为本机卷。
        ensure!(
            matches!(unsafe { GetDriveTypeW(drive.as_ptr()) }, 2 | 3 | 6),
            "仅支持本地安装"
        );
        for parent in self.client.ancestors().skip(1) {
            ensure!(regular(parent)?, "客户端安装路径包含链接");
        }
        verified_file(&self.client, &self.desktop_hash)
    }

    /// 管理工具与服务由同一个已校验的镜像生成，文件名由调用方固定。
    pub fn component(&self, path: &Path) -> Result<File> {
        verified_file(path, &self.network_hash)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_local_absolute_installations_are_allowed() {
        assert_eq!(
            local_client(r"D:\常用 软件\Ttg").unwrap(),
            Path::new(r"D:\常用 软件\Ttg\TtgDesktop.exe")
        );
        for dir in [
            "",
            "Ttg",
            r"D:ttg",
            r"\\server\ttg",
            r"\\?\D:\Ttg",
            r"D:\X\..\Ttg",
            r"D:\Ttg:alt",
        ] {
            assert!(local_client(dir).is_err());
        }
    }

    #[test]
    fn only_the_original_system_service_may_be_repaired() {
        use windows_service::service::{ServiceErrorControl, ServiceStartType};
        let image = Path::new(r"C:\Program Files\Ttg\ttg-network.exe");
        let mut cfg = ServiceConfig {
            service_type: ServiceType::OWN_PROCESS,
            start_type: ServiceStartType::Disabled,
            error_control: ServiceErrorControl::Normal,
            executable_path: PathBuf::from(format!("\"{}\"", image.display())),
            load_order_group: None,
            tag_id: 0,
            dependencies: vec![],
            account_name: Some("LocalSystem".into()),
            display_name: "Ttg 分应用网络统计".into(),
        };
        check_config(&cfg, image).unwrap();
        cfg.account_name = Some("Other".into());
        assert!(check_config(&cfg, image).is_err());
        cfg.account_name = Some("LocalSystem".into());
        cfg.service_type = ServiceType::SHARE_PROCESS;
        assert!(check_config(&cfg, image).is_err());
        cfg.service_type = ServiceType::OWN_PROCESS;
        for command in [
            r#""D:\Ttg\ttg-network.exe""#,
            r#""C:\Program Files\Ttg\ttg-network.exe" --other"#,
        ] {
            cfg.executable_path = PathBuf::from(command);
            assert!(check_config(&cfg, image).is_err());
        }
    }

    #[test]
    fn authentication_pins_location_and_packaged_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(DESKTOP);
        std::fs::write(&path, b"test desktop").unwrap();
        let item = Installation {
            client: path.clone(),
            desktop_hash: hex::encode(Sha256::digest(b"test desktop")),
            network_hash: hex::encode(Sha256::digest(b"network component")),
        };
        let file = item.client(&path).unwrap();
        assert!(std::fs::write(&path, b"new desktop").is_err());
        drop(file);
        let other = dir.path().join("Other.exe");
        std::fs::copy(&path, &other).unwrap();
        assert!(item.client(&other).is_err());
        assert!(item.component(&path).is_err());
        std::fs::write(&path, b"changed").unwrap();
        assert!(item.client(&path).is_err());
    }
}
