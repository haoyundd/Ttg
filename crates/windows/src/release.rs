//! 用户主动打开官方发布页或升级备份。这里不下载或执行更新包。
use anyhow::{Result, ensure};
use std::{ffi::OsStr, os::windows::ffi::OsStrExt, path::Path, ptr};
use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};

const RELEASES: &str = "https://github.com/haoyundd/Ttg/releases/latest";

/// 只传递独立的文件或链接参数，不经过命令行解释器。保留中文路径和空格。
fn open(target: &OsStr) -> Result<()> {
    let path: Vec<_> = target.encode_wide().chain([0]).collect();
    let status = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            windows_sys::w!("open"),
            path.as_ptr(),
            ptr::null(),
            ptr::null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    ensure!(
        status > 32,
        "系统无法打开目标，请检查默认应用设置（{status}）"
    );
    Ok(())
}

/// 更新地址固定，界面无法指定其他网址。
pub fn releases() -> Result<()> {
    open(OsStr::new(RELEASES))
}

/// 从内核校验过的纯数字版本构造固定仓库页面，不允许传入任意 URL。
pub fn version(version: &str) -> Result<()> {
    open(OsStr::new(&ttg_core::updates::release_url(version)?))
}

/// 防止备份目录被替换为同名程序后意外执行该文件。
pub fn backups(folder: &Path) -> Result<()> {
    ensure!(folder.is_dir(), "没有找到升级备份目录");
    open(folder.as_os_str())
}

#[test]
fn rejects_missing_directory_and_file_without_launching() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("备份 目录");
    assert!(backups(&path).is_err());
    std::fs::write(&path, []).unwrap();
    assert!(backups(&path).is_err());
}
