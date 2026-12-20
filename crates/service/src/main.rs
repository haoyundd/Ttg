//! 服务以独立进程运行。没有通过身份校验且持续发送心跳的客户端就不启用 ETW。
mod install;
mod trace;
mod traffic;

use anyhow::{Result, ensure};
use std::{
    ffi::OsString,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};
use ttg_windows::{
    pipe::{Pipe, SERVICE},
    protocol::{Failure, HEARTBEAT, ports},
};
use windows_service::{
    define_windows_service,
    service::{
        ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus,
        ServiceType,
    },
    service_control_handler::{self, ServiceControlHandlerResult},
    service_dispatcher,
};

static STOP: AtomicBool = AtomicBool::new(false);

fn main() -> windows_service::Result<()> {
    if let Some(action) = std::env::args().nth(1) {
        if let Err(error) = install::manage(&action) {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return Ok(());
    }
    service_dispatcher::start(SERVICE, dispatch)
}
define_windows_service!(dispatch, service_main);

/// 只响应系统停止和关机通知。退出时先释放跟踪会话和命名管道，再向 SCM 报告。
fn service_main(_: Vec<OsString>) {
    let Ok(status) = service_control_handler::register(SERVICE, |event| match event {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            STOP.store(true, Ordering::Release);
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    }) else {
        return;
    };
    let update = |state: ServiceState| {
        status.set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state: state,
            controls_accepted: if state == ServiceState::Running {
                ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
            } else {
                ServiceControlAccept::empty()
            },
            exit_code: ServiceExitCode::Win32(0),
            checkpoint: 0,
            wait_hint: Duration::ZERO,
            process_id: None,
        })
    };
    if update(ServiceState::Running).is_err() {
        return;
    }
    while !STOP.load(Ordering::Acquire) {
        let _ = serve();
        thread::sleep(Duration::from_millis(250));
    }
    let _ = update(ServiceState::Stopped);
}

/// 出错时留出一次心跳的读取时间，防止断开时丢掉诊断。客户端退出或服务停止时立即返回。
fn report_failure(pipe: &Pipe, stage: Failure, error: &anyhow::Error) {
    let code = error
        .downcast_ref::<std::io::Error>()
        .and_then(|e| e.raw_os_error())
        .unwrap_or_default();
    if pipe.send(&stage.encode(code as u32)).is_err() {
        return;
    }
    let start = Instant::now();
    let mut buf = [0; HEARTBEAT];
    while !STOP.load(Ordering::Acquire) && start.elapsed() < Duration::from_secs(2) {
        if pipe.receive(&mut buf).is_err() {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// 单客户端、单内核会话，未连接时休眠；已连接时只有收到明确请求才开始计数。
fn serve() -> Result<()> {
    let pipe = Pipe::listen()?;
    while !pipe.connected()? {
        if STOP.load(Ordering::Acquire) {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(300));
    }
    let peer = pipe
        .authenticate()
        .inspect_err(|e| report_failure(&pipe, Failure::Identity, e))?;
    let mut trace: Option<trace::Trace> = None;
    let mut last = Instant::now();
    let mut buf = [0; HEARTBEAT];
    while !STOP.load(Ordering::Acquire) {
        if let Some(request) = pipe.receive(&mut buf)? {
            let local = ports(request)?;
            let session = match trace.as_mut() {
                Some(active) => active,
                None => trace.insert(
                    trace::Trace::start(local.clone())
                        .inspect_err(|e| report_failure(&pipe, Failure::TraceStart, e))?,
                ),
            };
            let mut frame = session
                .take(local)
                .inspect_err(|e| report_failure(&pipe, Failure::TraceRead, e))?;
            frame.rows.retain_mut(|row| {
                if let Some(id) = peer.visible_pid(row.pid, row.at) {
                    row.pid = id;
                    true
                } else {
                    false
                }
            });
            pipe.send(&frame.encode()?)?;
            last = Instant::now();
        }
        ensure!(last.elapsed() < Duration::from_secs(4), "客户端已离线");
        thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}
