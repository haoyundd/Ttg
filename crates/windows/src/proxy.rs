use std::{net::IpAddr, ptr::null_mut};
use windows_sys::{Win32::System::Registry::*, core::w};

/// 在交互用户的 HKCU 下读取显式本机代理，只传递端口。不读取访问记录、不执行 PAC。
pub fn proxy_ports() -> Vec<u16> {
    let key = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings");
    let mut enabled = 0u32;
    let mut n = 4u32;
    let mut buf = [0u16; 2048];
    unsafe {
        if RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            w!("ProxyEnable"),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&mut enabled as *mut u32).cast(),
            &mut n,
        ) != 0
            || enabled != 1
        {
            return vec![];
        }
        n = size_of_val(&buf) as u32;
        if RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            w!("ProxyServer"),
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut n,
        ) != 0
        {
            return vec![];
        }
    }
    parse_ports(String::from_utf16_lossy(&buf[..n as usize / 2]).trim_end_matches('\0'))
}

/// 允许 localhost、IPv4/IPv6 回环及带协议前缀的配置，不解析域名或远程凭据。
pub fn parse_ports(settings: &str) -> Vec<u16> {
    let mut ports = Vec::new();
    for entry in settings.split(';') {
        let entry = entry.split_once('=').map_or(entry, |(_, v)| v).trim();
        let value = entry
            .split_once("://")
            .map_or(entry, |(_, v)| v)
            .trim_end_matches('/');
        let Some((host, port)) = value.rsplit_once(':') else {
            continue;
        };
        let host = host.trim_matches(['[', ']']);
        let local = host.eq_ignore_ascii_case("localhost")
            || host
                .parse::<IpAddr>()
                .is_ok_and(|ip| ip.to_canonical().is_loopback());
        if local
            && let Ok(n) = port.parse::<u16>()
            && n > 0
            && !ports.contains(&n)
            && ports.len() < 16
        {
            ports.push(n);
        }
    }
    ports
}
