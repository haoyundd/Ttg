//! 非阻塞本地消息管道，双方校验身份。客户端的固定请求只有心跳和本机代理端口。
use super::{creation_second, image_path, owned, process_handle, protocol::*, session, user_sid};
use anyhow::{Result, ensure};
use std::{
    io,
    os::windows::io::{AsRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Security::{Authorization::*, SECURITY_ATTRIBUTES},
        Storage::FileSystem::*,
        System::{Pipes::*, Services::*},
    },
    core::w,
};

pub const SERVICE: &str = "TtgNetwork";
#[cfg(test)]
const PIPE: windows_sys::core::PCWSTR = w!("\\\\.\\pipe\\Ttg.Test.Transport.v3");
#[cfg(not(test))]
const PIPE: windows_sys::core::PCWSTR = w!("\\\\.\\pipe\\Ttg.Network.v3");

pub struct Pipe(OwnedHandle);

impl Pipe {
    fn raw(&self) -> HANDLE {
        self.0.as_raw_handle()
    }

    /// 限制到系统账户和本机交互式用户，客户端无创建第二个管道实例的权限。
    pub fn listen() -> Result<Self> {
        unsafe {
            let mut desc = null_mut();
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                w!("D:P(A;;GA;;;SY)(A;;0x120183;;;IU)"),
                SDDL_REVISION_1,
                &mut desc,
                null_mut(),
            ) == 0
            {
                return Err(io::Error::last_os_error().into());
            }
            let attrs = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: desc,
                bInheritHandle: 0,
            };
            let result = owned(CreateNamedPipeW(
                PIPE,
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_MESSAGE
                    | PIPE_READMODE_MESSAGE
                    | PIPE_NOWAIT
                    | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                (CAPACITY * 2) as u32,
                1024,
                0,
                &attrs,
            ));
            LocalFree(desc);
            Ok(Self(result?))
        }
    }
    pub fn connected(&self) -> Result<bool> {
        unsafe {
            if ConnectNamedPipe(self.raw(), null_mut()) != 0 {
                return Ok(true);
            }
            match GetLastError() {
                ERROR_PIPE_CONNECTED => Ok(true),
                ERROR_PIPE_LISTENING => Ok(false),
                _ => Err(io::Error::last_os_error().into()),
            }
        }
    }

    /// 使用管道对端的真实进程与会话，校验整机安装记录和打包摘要。客户端可以安装在其他盘。
    pub fn authenticate(&self) -> Result<Peer> {
        let (mut pid, mut id) = (0, 0);
        unsafe {
            ensure!(
                GetNamedPipeClientProcessId(self.raw(), &mut pid) != 0
                    && GetNamedPipeClientSessionId(self.raw(), &mut id) != 0
                    && id > 0
                    && Some(id) == session(pid),
                "无效会话"
            );
        }
        let handle = process_handle(pid)?;
        let path = image_path(&handle).ok_or_else(|| anyhow::anyhow!("无法校验应用"))?;
        let sid = user_sid(&handle).ok_or_else(|| anyhow::anyhow!("无法校验用户"))?;
        let client = crate::network_install::Installation::read()?.client(&path)?;
        Ok(Peer {
            id,
            sid,
            _process: handle,
            _client: client,
        })
    }

    /// 客户端验证管道服务端 PID 与系统服务管理器中的进程一致，防止本地冒充。
    pub fn connect() -> Result<Self> {
        let pid = service_pid()?;
        Self::open(pid).map_err(|_| {
            anyhow::anyhow!("TtgNetwork 正在运行，连接尚未就绪。请确认其他 Windows 会话没有占用服务，再重试或修复。")
        })
    }

    fn open(pid: u32) -> Result<Self> {
        unsafe {
            let pipe = Self(owned(CreateFileW(
                PIPE,
                FILE_READ_DATA | FILE_WRITE_DATA | FILE_WRITE_ATTRIBUTES | SYNCHRONIZE,
                0,
                null(),
                OPEN_EXISTING,
                SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                null_mut(),
            ))?);
            let mut actual = 0;
            ensure!(
                GetNamedPipeServerProcessId(pipe.raw(), &mut actual) != 0 && actual == pid,
                "网络服务身份不符"
            );
            let mode = PIPE_READMODE_MESSAGE | PIPE_NOWAIT;
            ensure!(
                SetNamedPipeHandleState(pipe.raw(), &mode, null(), null()) != 0,
                "无法设置管道状态"
            );
            Ok(pipe)
        }
    }

    pub fn send(&self, bytes: &[u8]) -> Result<()> {
        let mut written = 0;
        let ok = unsafe {
            WriteFile(
                self.raw(),
                bytes.as_ptr(),
                bytes.len() as u32,
                &mut written,
                null_mut(),
            )
        };
        ensure!(
            ok != 0 && written as usize == bytes.len(),
            "网络服务写入中断"
        );
        Ok(())
    }

    /// 一条消息恰好对应一帧。非阻塞读空与对端退出分开处理。
    pub fn receive<'a>(&self, buf: &'a mut [u8]) -> Result<Option<&'a [u8]>> {
        let mut size = 0;
        let ok = unsafe {
            ReadFile(
                self.raw(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                &mut size,
                null_mut(),
            )
        };
        if ok == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_NO_DATA as i32) {
                return Ok(None);
            }
            return Err(error.into());
        }
        ensure!(size > 0, "管道消息为空");
        Ok(Some(&buf[..size as usize]))
    }
}

/// 服务只返回当前用户会话的 PID。系统服务统一归到系统，其他用户的数据不发送。
pub struct Peer {
    id: u32,
    sid: String,
    _process: OwnedHandle,
    _client: std::fs::File,
}
impl Peer {
    pub fn visible_pid(&self, pid: u32, at: i64) -> Option<u32> {
        if pid == 0 || pid == 4 {
            return Some(pid);
        }
        match session(pid) {
            Some(0) => Some(4),
            Some(id) if id == self.id => {
                let process = process_handle(pid).ok()?;
                if user_sid(&process).as_ref() != Some(&self.sid) {
                    return None;
                }
                if creation_second(&process)? > at {
                    Some(0)
                } else {
                    Some(pid)
                }
            }
            _ => None,
        }
    }
}

/// 不向普通应用授予控制系统服务的权限，只查询运行状态。
fn service_pid() -> Result<u32> {
    unsafe {
        let mgr = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        ensure!(
            !mgr.is_null(),
            "无法访问 Windows 服务管理器，请检查当前账户的服务查询权限。"
        );
        let svc = OpenServiceW(mgr, w!("TtgNetwork"), SERVICE_QUERY_STATUS);
        let error = GetLastError();
        CloseServiceHandle(mgr);
        if svc.is_null() {
            return Err(service_error(error));
        }
        let mut status = SERVICE_STATUS_PROCESS::default();
        let mut needed = 0;
        let ok = QueryServiceStatusEx(
            svc,
            SC_STATUS_PROCESS_INFO,
            (&mut status as *mut SERVICE_STATUS_PROCESS).cast(),
            size_of::<SERVICE_STATUS_PROCESS>() as u32,
            &mut needed,
        );
        CloseServiceHandle(svc);
        ensure!(ok != 0, "无法查询 TtgNetwork 的运行状态。");
        ensure!(
            status.dwCurrentState == SERVICE_RUNNING && status.dwProcessId != 0,
            "TtgNetwork 已停止。请在设置中修复网络服务。"
        );
        Ok(status.dwProcessId)
    }
}

/// 确实未安装时才建议安装。没有服务查询权限与未安装是两种不同故障。
fn service_error(code: WIN32_ERROR) -> anyhow::Error {
    if code == ERROR_SERVICE_DOES_NOT_EXIST {
        anyhow::anyhow!("未安装 TtgNetwork。请在设置中安装网络服务，无需移动主程序。")
    } else {
        anyhow::anyhow!("无法打开 TtgNetwork（Windows 错误 {code}），请检查服务权限。")
    }
}

#[derive(Default)]
pub struct Client {
    pipe: Option<Pipe>,
    last: Option<Instant>,
    retry: Option<Instant>,
    diagnostic: Option<String>,
    live: bool,
    buffer: Vec<u8>,
    requested_at: Option<i64>,
}
impl Client {
    pub fn live(&self) -> bool {
        self.live
    }
    pub fn diagnostic(&self) -> Option<&str> {
        self.diagnostic.as_deref()
    }

    pub fn waiting(&self) -> bool {
        self.pipe.is_some() && !self.live
    }
    /// 只在收到首个合法回包后暴露连接起点，连接失败不能产生有效采样。
    pub fn confirmed_start(&self) -> Option<i64> {
        self.requested_at.filter(|_| self.live)
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// 每秒一次心跳。失败后退避，手动重试立即生效，绝不阻塞屏幕和整机采样。
    pub fn tick(&mut self, now: i64, ports: &[u16]) -> Frame {
        if self.retry.is_some_and(|t| t > Instant::now()) {
            return Frame::default();
        }
        match self.try_tick(now, ports) {
            Ok(frame) => {
                self.diagnostic = None;
                frame
            }
            Err(error) => {
                self.reset();
                self.diagnostic = Some(error.to_string());
                self.retry = Some(Instant::now() + Duration::from_secs(10));
                Frame::default()
            }
        }
    }
    /// 代理端口与界面状态共享同一次读取，避免两份缓存分别过期。
    fn try_tick(&mut self, now: i64, ports: &[u16]) -> Result<Frame> {
        if self.pipe.is_none() {
            self.pipe = Some(Pipe::connect()?);
            self.requested_at = Some(now);
            self.last = Some(Instant::now());
            self.buffer.resize(CAPACITY, 0);
        }
        let pipe = self.pipe.as_ref().unwrap();
        pipe.send(&request(ports))?;
        let mut result = Frame::default();
        for _ in 0..5 {
            let Some(buf) = pipe.receive(&mut self.buffer)? else {
                break;
            };
            let frame = Frame::decode(buf)?;
            result.lost = result.lost.saturating_add(frame.lost);
            result.rows.extend(frame.rows);
            self.last = Some(Instant::now());
            self.live = true;
        }
        ensure!(
            self.last.is_some_and(|t| t.elapsed().as_secs() < 5),
            "网络服务心跳已超时"
        );
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_unavailable_messages_are_actionable() {
        assert!(
            service_error(ERROR_SERVICE_DOES_NOT_EXIST)
                .to_string()
                .contains("未安装")
        );
        let denied = service_error(ERROR_ACCESS_DENIED).to_string();
        assert!(denied.contains("权限") && !denied.contains("未安装"));
    }

    /// 使用独立测试管道核验真实 Windows ACL、读写权限、服务端身份和断开行为。
    #[test]
    fn windows_pipe_round_trip() -> Result<()> {
        if session(std::process::id()) == Some(0) {
            return Ok(());
        }
        let server = Pipe::listen()?;
        assert!(!server.connected()?);
        let client = Pipe::open(std::process::id())?;
        assert!(server.connected()?);
        assert!(
            server.authenticate().is_err(),
            "测试程序不能作为正式客户端获得系统统计"
        );
        let mut buf = [0; HEARTBEAT];
        assert!(server.receive(&mut buf)?.is_none());
        client.send(&request(&[7888, 1888]))?;
        assert_eq!(ports(server.receive(&mut buf)?.unwrap())?, vec![7888, 1888]);
        let record = Record {
            pid: 38,
            at: 46,
            traffic: Default::default(),
        };
        let frame = Frame {
            lost: 0,
            rows: vec![record; LIMIT],
        };
        server.send(&frame.encode()?)?;
        let mut result = vec![0; CAPACITY];
        assert_eq!(Frame::decode(client.receive(&mut result)?.unwrap())?, frame);
        drop(client);
        assert!(server.receive(&mut buf).is_err());
        drop(server);
        let server = Pipe::listen()?;
        assert!(!server.connected()?);
        assert!(Pipe::open(0).is_err());
        Ok(())
    }
}
