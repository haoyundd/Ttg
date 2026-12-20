//! 只识别历史 x64 安装包在主程序目录留下的旧网络镜像。此模块绝不执行旧文件。
use super::*;
use std::{
    io::{Error, ErrorKind},
    os::windows::io::AsRawHandle,
};
use windows_sys::Win32::{
    Foundation::GENERIC_READ,
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_DISPOSITION_INFO,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
        FILE_SHARE_WRITE, FILE_TYPE_DISK, FileDispositionInfo, GetFileInformationByHandle,
        GetFileType, GetFinalPathNameByHandleW, SetFileInformationByHandle,
    },
};

// 由两份原始安装包解出的 ttg-network.exe，按字节长度和 SHA-256 双重匹配。
// 0.3.3 已改由 Program Files 安装，不在这里追加现役服务摘要。
const KNOWN: &[(u64, &str)] = &[
    (
        411136,
        "42203082195b9f567c299e537050b87418b9546dbd484251618d080c96467148",
    ),
    (
        412160,
        "20533f15d4672b391c3a948aa77c8877a1e1f200e750143d3c7142cbf1def2b7",
    ),
];

/// 同时检查卷、文件编号和链接数，路径的大小写或短文件名不能绕开系统目录排除规则。
fn info(file: &File) -> Result<BY_HANDLE_FILE_INFORMATION> {
    let mut value = BY_HANDLE_FILE_INFORMATION::default();
    ensure!(
        unsafe { GetFileType(file.as_raw_handle()) } == FILE_TYPE_DISK
            && unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut value) } != 0,
        "无法核实文件身份"
    );
    ensure!(
        value.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "拒绝链接或目录联接"
    );
    Ok(value)
}

/// 从已经打开的对象获取规范路径，不再从文件名二次打开目标文件。
fn final_path(file: &File) -> Result<PathBuf> {
    let mut buf = vec![0_u16; 32768];
    let n = unsafe {
        GetFinalPathNameByHandleW(file.as_raw_handle(), buf.as_mut_ptr(), buf.len() as u32, 0)
    } as usize;
    ensure!(n != 0 && n < buf.len(), "无法确定最终文件路径");
    Ok(PathBuf::from(OsString::from_wide(&buf[..n])))
}

/// 自上而下固定沿途目录句柄，拒绝各层的重解析点，核验结束前不允许重命名或删除。
fn pin_directory(dir: &Path) -> Result<Vec<File>> {
    ensure!(dir.is_absolute() && dir.parent().is_some(), "拒绝卷根目录");
    let mut pinned = Vec::new();
    let parents: Vec<_> = dir.ancestors().filter(|p| p.parent().is_some()).collect();
    for path in parents.into_iter().rev() {
        let folder = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        ensure!(
            info(&folder)?.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0,
            "安装路径必须是目录"
        );
        pinned.push(folder);
    }
    Ok(pinned)
}

/// 已存在的文件只允许按固定短名独占打开一次。校验和删除使用同一内核句柄，任何不确定性均保留原文件。
fn remove_known(dir: &Path, system: &Path, known: &[(u64, &str)]) -> Result<()> {
    let pinned = pin_directory(dir)?;
    let protected = pin_directory(system)?;
    let custom = pinned
        .last()
        .ok_or_else(|| anyhow::anyhow!("缺少安装目录"))?;
    let target = protected
        .last()
        .ok_or_else(|| anyhow::anyhow!("缺少系统目录"))?;
    let a = info(custom)?;
    let b = info(target)?;
    ensure!(
        (a.dwVolumeSerialNumber, a.nFileIndexHigh, a.nFileIndexLow)
            != (b.dwVolumeSerialNumber, b.nFileIndexHigh, b.nFileIndexLow),
        "不能清理系统网络服务目录"
    );

    let mut file = match OpenOptions::new()
        .access_mode(GENERIC_READ | DELETE)
        .share_mode(0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(dir.join(IMAGE))
    {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        r => r?,
    };
    let before = info(&file)?;
    ensure!(
        before.nNumberOfLinks == 1 && before.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0,
        "非独立普通文件，已保留"
    );
    ensure!(
        final_path(&file)? == final_path(custom)?.join(IMAGE),
        "旧文件位置不符，已保留"
    );
    let size = file.metadata()?.len();
    ensure!(
        known.iter().any(|(len, _)| *len == size),
        "旧文件大小不符，已保留"
    );
    let digest = digest(&mut file)?;
    ensure!(
        known.contains(&(size, digest.as_str())),
        "无法确认旧版本，已保留"
    );
    ensure!(info(&file)?.nNumberOfLinks == 1, "文件链接发生变化，已保留");
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
    if unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            FileDispositionInfo,
            (&raw const disposition).cast(),
            size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    } == 0
    {
        return Err(Error::last_os_error().into());
    }
    Ok(())
}

impl Installation {
    /// 只接受安装器从旧版核实并保存在 HKLM 的同一路径，配对主程序必须仍然在位。
    pub fn cleanup_legacy(&self, system: &Path) -> Result<()> {
        let key = LOCAL_MACHINE.open(UNINSTALL)?;
        let prior = key.get_string("TtgLegacyLocation")?;
        let old = local_client(&prior)?;
        ensure!(old == self.client, "旧安装目录与当前程序不符");
        let _client = self.client(&old)?;
        remove_known(Path::new(&prior), system, KNOWN)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    /// 只在本次测试创建的目录中放置样本，不接触真实服务和卸载记录。
    fn fixture() -> (TempDir, PathBuf, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("自定义 目录").join("Ttg");
        let system = root.path().join("模拟系统目录").join("Ttg");
        fs::create_dir_all(&dir).unwrap();
        fs::create_dir_all(&system).unwrap();
        fs::write(system.join(IMAGE), b"test").unwrap();
        fs::write(dir.join("keep.txt"), b"keep").unwrap();
        (root, dir, system)
    }

    // 测试样本为四字节文本。生产入口只接受 KNOWN 内的两个历史指纹。
    const TEST: &[(u64, &str)] = &[(
        4,
        "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
    )];

    #[test]
    fn matches_both_length_and_hash_without_touching_protected_or_other_files() {
        let (_root, dir, system) = fixture();
        let path = dir.join(IMAGE);
        remove_known(&dir, &system, TEST).unwrap();
        for data in [b"different".as_slice(), b"else"] {
            fs::write(&path, data).unwrap();
            assert!(remove_known(&dir, &system, TEST).is_err());
            assert_eq!(fs::read(&path).unwrap(), data);
        }
        fs::write(&path, b"test").unwrap();
        assert!(remove_known(&dir, &system, KNOWN).is_err());
        assert!(remove_known(&system, &system, TEST).is_err());
        remove_known(&dir, &system, TEST).unwrap();
        assert!(!path.exists());
        assert_eq!(fs::read(system.join(IMAGE)).unwrap(), b"test");
        assert_eq!(fs::read(dir.join("keep.txt")).unwrap(), b"keep");
    }

    #[test]
    fn in_use_files_are_preserved_and_retry_succeeds() {
        let (_root, dir, system) = fixture();
        let path = dir.join(IMAGE);
        fs::write(&path, b"test").unwrap();
        let handle = File::open(&path).unwrap();
        assert!(remove_known(&dir, &system, TEST).is_err());
        drop(handle);
        assert_eq!(fs::read(&path).unwrap(), b"test");
        remove_known(&dir, &system, TEST).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn hard_links_and_directories_are_never_removed() {
        let (root, dir, system) = fixture();
        let path = dir.join(IMAGE);
        fs::hard_link(system.join(IMAGE), &path).unwrap();
        assert!(remove_known(&dir, &system, TEST).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"test");
        assert_eq!(fs::read(system.join(IMAGE)).unwrap(), b"test");
        let other = root.path().join("普通文件夹");
        fs::create_dir_all(other.join(IMAGE)).unwrap();
        assert!(remove_known(&other, &system, TEST).is_err());
        assert!(other.join(IMAGE).is_dir());
    }

    #[test]
    fn junction_in_ancestor_cannot_redirect_cleanup() -> Result<()> {
        use std::{os::windows::process::CommandExt, process::Command};
        let (root, dir, system) = fixture();
        fs::write(dir.join(IMAGE), b"test")?;
        let link = root.path().join("目录联接");
        // 普通权限在本次临时目录创建联接，目标与服务均为临时样本，不借助管理员权限。
        let result = Command::new("powershell.exe")
            .creation_flags(0x08000000)
            .env("TTG_LINK",&link)
            .env("TTG_TARGET",dir.parent().unwrap())
            .args(["-NoProfile","-NonInteractive","-Command",
                "New-Item -ItemType Junction -Path $env:TTG_LINK -Target $env:TTG_TARGET -ErrorAction Stop | Out-Null"])
            .status()?;
        assert!(result.success() && link.join("Ttg").join(IMAGE).is_file());
        assert!(remove_known(&link.join("Ttg"), &system, TEST).is_err());
        assert_eq!(fs::read(dir.join(IMAGE))?, b"test");
        assert_eq!(fs::read(system.join(IMAGE))?, b"test");
        Ok(())
    }

    #[test]
    #[ignore = "需保留已核验的 0.3.1 和 0.3.2 原安装包，仅在临时目录解包处理，不执行旧组件"]
    fn historical_packages_match_and_cleanup_only_the_copy() -> Result<()> {
        use std::{os::windows::process::CommandExt, process::Command};
        let packages = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../artifacts");
        let seven_zip =
            PathBuf::from(std::env::var_os("ProgramFiles").unwrap()).join("7-Zip/7z.exe");
        for v in ["0.3.1", "0.3.2"] {
            let (_root, dir, system) = fixture();
            let package = packages.join(v).join(format!("Ttg_{v}_x64-setup.exe"));
            let manifest = fs::read_to_string(package.with_extension("exe.sha256"))?;
            let hash = hex::encode(Sha256::digest(fs::read(&package)?));
            ensure!(
                manifest
                    .split_whitespace()
                    .next()
                    .is_some_and(|s| s.eq_ignore_ascii_case(&hash)),
                "历史安装包摘要不符"
            );
            let out = Command::new(&seven_zip)
                .creation_flags(0x08000000)
                .args(["e", "-so"])
                .arg(package)
                .arg(IMAGE)
                .output()?;
            ensure!(
                out.status.success() && !out.stdout.is_empty(),
                "未取到旧文件"
            );
            let path = dir.join(IMAGE);
            fs::write(&path, &out.stdout)?;
            remove_known(&dir, &system, KNOWN)?;
            assert!(!path.exists());
            assert_eq!(fs::read(system.join(IMAGE))?, b"test");
        }
        Ok(())
    }
}
