//! 仅启动 Ttg 自己的实时系统跟踪会话。没有 ETL 输出，不接管其他工具的记录器。
use crate::traffic::Tally;
use anyhow::{Result, ensure};
use std::{
    ptr::null,
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
};
use ttg_windows::{protocol::Frame, wide};
use windows_sys::{
    Win32::{Foundation::ERROR_SUCCESS, System::Diagnostics::Etw::*},
    core::GUID,
};

const NAME: &str = "Ttg.Network.v3";
const ID: GUID = GUID::from_u128(0xb0360673_74ba_4ece_854e_a1e9c6d915de);

#[repr(C)]
struct Properties {
    header: EVENT_TRACE_PROPERTIES,
    name: [u16; 1024],
    file: [u16; 1024],
}
impl Properties {
    fn new() -> Self {
        let mut p = Self {
            header: EVENT_TRACE_PROPERTIES::default(),
            name: [0; 1024],
            file: [0; 1024],
        };
        p.header.Wnode.BufferSize = size_of::<Self>() as u32;
        p.header.Wnode.Guid = ID;
        p.header.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        p.header.Wnode.ClientContext = 1;
        p.header.LogFileMode = EVENT_TRACE_SYSTEM_LOGGER_MODE | EVENT_TRACE_REAL_TIME_MODE;
        p.header.FlushTimer = 1;
        p.header.BufferSize = 64;
        p.header.EnableFlags = EVENT_TRACE_FLAG_NETWORK_TCPIP;
        p.header.LoggerNameOffset = std::mem::offset_of!(Properties, name) as u32;
        p
    }
}

fn same(a: GUID, b: GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

/// 回调的地址和负载仅在本次调用有效，Arc 跟随消费线程，直到 ProcessTrace 返回。
unsafe extern "system" fn event(raw: *mut EVENT_RECORD) {
    let Some(record) = (unsafe { raw.as_ref() }) else {
        return;
    };
    let header = record.EventHeader;
    if (!same(header.ProviderId, TcpIpGuid) && !same(header.ProviderId, UdpIpGuid))
        || record.UserData.is_null()
        || record.UserContext.is_null()
    {
        return;
    }
    let payload = unsafe {
        std::slice::from_raw_parts(record.UserData.cast::<u8>(), record.UserDataLength as usize)
    };
    let tally = unsafe { &*record.UserContext.cast::<Mutex<Tally>>() };
    let seconds = header.TimeStamp / 10_000_000 - 11_644_473_600;
    let d = header.EventDescriptor;
    if let Ok(mut value) = tally.lock() {
        value.add(seconds, d.Version, d.Opcode, payload);
    }
}

pub struct Trace {
    controller: CONTROLTRACE_HANDLE,
    reader: Option<PROCESSTRACE_HANDLE>,
    task: Option<JoinHandle<()>>,
    tally: Arc<Mutex<Tally>>,
    lost: i64,
}
impl Trace {
    /// 先取得独占会话句柄再打开读取端；任何后续错误均由 Drop 负责关闭。
    pub fn start(ports: Vec<u16>) -> Result<Self> {
        let mut name = wide(NAME);
        let mut props = Properties::new();
        let mut controller = CONTROLTRACE_HANDLE::default();
        let status = unsafe { StartTraceW(&mut controller, name.as_ptr(), &mut props.header) };
        ensure!(status == ERROR_SUCCESS, "系统网络跟踪启动失败 {status}");
        let tally = Arc::new(Mutex::new(Tally::new(ports)));
        let mut trace = Self {
            controller,
            reader: None,
            task: None,
            tally: tally.clone(),
            lost: 0,
        };
        let mut log = EVENT_TRACE_LOGFILEW {
            LoggerName: name.as_mut_ptr(),
            Context: Arc::as_ptr(&tally).cast_mut().cast(),
            ..Default::default()
        };
        log.Anonymous1.ProcessTraceMode =
            PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        log.Anonymous2.EventRecordCallback = Some(event);
        let reader = unsafe { OpenTraceW(&mut log) };
        ensure!(reader.Value != u64::MAX, "系统网络跟踪读取失败");
        trace.reader = Some(reader);
        trace.task = Some(
            thread::Builder::new()
                .name("ttg-etw".into())
                .spawn(move || {
                    unsafe {
                        ProcessTrace(&reader, 1, null(), null());
                    }
                    drop(tally);
                })?,
        );
        Ok(trace)
    }

    /// 读取累计丢包量的增量，不能用成功心跳代替数据完整性。
    pub fn take(&mut self, ports: Vec<u16>) -> Result<Frame> {
        ensure!(
            self.task.as_ref().is_some_and(|t| !t.is_finished()),
            "系统跟踪已终止"
        );
        let mut props = Properties::new();
        let status = unsafe {
            ControlTraceW(
                self.controller,
                null(),
                &mut props.header,
                EVENT_TRACE_CONTROL_QUERY,
            )
        };
        ensure!(status == ERROR_SUCCESS, "系统跟踪状态查询失败 {status}");
        let lost = props.header.EventsLost as i64;
        let delta = (lost - self.lost).max(0);
        self.lost = lost;
        let mut tally = self
            .tally
            .lock()
            .map_err(|_| anyhow::anyhow!("采集线程异常"))?;
        Ok(tally.take(delta, ports))
    }
}

impl Drop for Trace {
    fn drop(&mut self) {
        let mut props = Properties::new();
        unsafe {
            ControlTraceW(
                self.controller,
                null(),
                &mut props.header,
                EVENT_TRACE_CONTROL_STOP,
            );
            if let Some(reader) = self.reader.take() {
                CloseTrace(reader);
            }
        }
        if let Some(task) = self.task.take() {
            let _ = task.join();
        }
    }
}
