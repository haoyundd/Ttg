//! 只管理当前用户的登录启动项，不修改任务管理器或其他账户的启用策略。
use anyhow::{Result, ensure};
use windows_registry::CURRENT_USER;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const NAME: &str = "Ttg";

fn command(path: &str) -> Result<String> {
    ensure!(
        !path.is_empty() && !path.contains(['\0', '"']),
        "自启动路径无效"
    );
    let value = format!("\"{path}\" --background");
    ensure!(
        value.encode_utf16().count() <= 260,
        "可执行文件路径过长，请将 Ttg 安装到默认目录"
    );
    Ok(value)
}

fn expected() -> Result<String> {
    let exe = std::env::current_exe()?;
    command(
        exe.to_str()
            .ok_or_else(|| anyhow::anyhow!("无法识别程序路径"))?,
    )
}

fn entry() -> Result<Option<String>> {
    match CURRENT_USER.open(RUN).and_then(|k| k.get_string(NAME)) {
        Ok(value) => Ok(Some(value)),
        Err(e) if e.code().0 == 0x80070002u32 as i32 => Ok(None),
        Err(e) => Err(e.into()),
    }
}

/// 查询启动项是否由本安装创建；检测到外部禁用时只提示用户，不擅自重新授权。
pub fn enabled() -> Result<bool> {
    let Some(value) = entry()? else {
        return Ok(false);
    };
    Ok(value.eq_ignore_ascii_case(&expected()?))
}

pub fn blocked() -> bool {
    CURRENT_USER
        .open(APPROVED)
        .and_then(|k| k.get_value(NAME))
        .is_ok_and(|v| v.len() >= 12 && v[4..12].iter().any(|b| *b != 0))
}

fn owned(value: &str, wanted: &str) -> Result<()> {
    ensure!(
        value.eq_ignore_ascii_case(wanted),
        "发现其他安装的同名启动项，未覆盖。请在原版本中关闭自启。"
    );
    Ok(())
}

/// 先确认归属再写入或删除，操作结束回读验证，拒绝覆盖未知的同名项。
pub fn set(enable: bool) -> Result<()> {
    let value = expected()?;
    let registered = entry()?;
    if let Some(found) = &registered {
        owned(found, &value)?;
    }
    if enable && registered.is_none() {
        CURRENT_USER.create(RUN)?.set_string(NAME, value)?;
    } else if !enable && registered.is_some() {
        CURRENT_USER
            .options()
            .write()
            .open(RUN)?
            .remove_value(NAME)?;
    }
    ensure!(enabled()? == enable, "登录启动项回读失败");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn path_is_quoted() {
        assert_eq!(
            command(r"C:\Program Files\Ttg\TtgDesktop.exe").unwrap(),
            r#""C:\Program Files\Ttg\TtgDesktop.exe" --background"#
        );
    }
    #[test]
    fn foreign_registration_is_not_ours() {
        assert!(owned("other.exe", "ttg.exe").is_err());
    }
    #[test]
    fn unsupported_path_is_rejected() {
        assert!(command("file\"bad").is_err());
        assert!(command(&"路".repeat(260)).is_err());
    }
}
