use super::name_at;
use std::{
    ptr::{null, null_mut},
    sync::atomic::{AtomicI32, AtomicU64, Ordering},
    thread,
};
use ttg_core::{Adapters, Bytes, Window};
use windows_sys::{
    Win32::{
        Foundation::*,
        NetworkManagement::IpHelper::*,
        System::{
            LibraryLoader::GetModuleHandleW, Power::*, RemoteDesktop::*,
            SystemInformation::GetTickCount64, SystemServices::GUID_SESSION_DISPLAY_STATUS,
        },
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::w,
};

static DISPLAY: AtomicI32 = AtomicI32::new(-1);
static SESSION: AtomicI32 = AtomicI32::new(-1);
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// 仅收取显示器、会话和休眠广播。此窗口与 WebView 生命周期无关。
unsafe extern "system" fn observer(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_POWERBROADCAST => {
            match w as u32 {
                PBT_POWERSETTINGCHANGE if l != 0 => {
                    // Windows 为 WM_POWERBROADCAST 提供的内存只在本回调内有效。
                    let setting = unsafe { &*(l as *const POWERBROADCAST_SETTING) };
                    let guid = setting.PowerSetting;
                    let expected = GUID_SESSION_DISPLAY_STATUS;
                    if guid.data1 == expected.data1
                        && guid.data2 == expected.data2
                        && guid.data3 == expected.data3
                        && guid.data4 == expected.data4
                        && setting.DataLength >= 4
                    {
                        let value = unsafe { setting.Data.as_ptr().cast::<u32>().read_unaligned() };
                        DISPLAY.store(
                            match value {
                                0 => 0,
                                1 | 2 => 1,
                                _ => -1,
                            },
                            Ordering::Release,
                        );
                    }
                }
                PBT_APMSUSPEND | PBT_APMRESUMEAUTOMATIC => {
                    SESSION.store(-1, Ordering::Release);
                    GENERATION.fetch_add(1, Ordering::Relaxed);
                }
                _ => {}
            }
            return 1;
        }
        WM_WTSSESSION_CHANGE => {
            SESSION.store(
                match w as u32 {
                    WTS_SESSION_LOCK | WTS_CONSOLE_DISCONNECT | WTS_REMOTE_DISCONNECT => 0,
                    WTS_SESSION_UNLOCK => 1,
                    _ => -1,
                },
                Ordering::Release,
            );
        }
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

/// 创建非可见顶层窗口以接收电源广播，消息泵不需要启动浏览器。
pub fn listen() {
    thread::spawn(|| unsafe {
        let instance = GetModuleHandleW(null());
        let name = w!("Ttg.UsageObserver");
        let class = WNDCLASSW {
            lpszClassName: name,
            hInstance: instance,
            lpfnWndProc: Some(observer),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return;
        }
        let hwnd = CreateWindowExW(
            0,
            name,
            name,
            0,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if hwnd.is_null() {
            return;
        }
        let display = RegisterPowerSettingNotification(
            hwnd,
            &GUID_SESSION_DISPLAY_STATUS,
            DEVICE_NOTIFY_WINDOW_HANDLE,
        );
        WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&msg);
        }
        if display != 0 {
            UnregisterPowerSettingNotification(display);
        }
        WTSUnRegisterSessionNotification(hwnd);
    });
}

/// 读取连接状态和锁屏标志，结构不匹配时返回未知。
fn session_state() -> i32 {
    unsafe {
        let mut ptr = null_mut();
        let mut size = 0;
        if WTSQuerySessionInformationW(
            null_mut(),
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut ptr,
            &mut size,
        ) == 0
            || ptr.is_null()
        {
            return -1;
        }
        let state =
            if size as usize >= size_of::<WTSINFOEXW>() && (*ptr.cast::<WTSINFOEXW>()).Level == 1 {
                let level = &(*ptr.cast::<WTSINFOEXW>()).Data.WTSInfoExLevel1;
                if level.SessionState == WTSActive {
                    level.SessionFlags
                } else {
                    0
                }
            } else {
                -1
            };
        WTSFreeMemory(ptr.cast());
        state
    }
}

pub fn ticks() -> i64 {
    unsafe { GetTickCount64() as i64 }
}
pub fn generation() -> u64 {
    GENERATION.load(Ordering::Relaxed)
}

/// 系统最后输入时间为 32 位毫秒计数；约 49.7 天回绕一次。
pub fn elapsed(now: u32, last: u32) -> Option<u32> {
    let value = now.wrapping_sub(last);
    (value <= i32::MAX as u32).then_some(value)
}

/// 不安装键鼠钩子。锁屏和显示器关闭时跳过前台应用查询。
pub fn foreground(idle_minutes: u32, at: i64) -> (Window, u32) {
    let mut state = SESSION.load(Ordering::Acquire);
    if state < 0 || at % 5 == 0 {
        state = session_state();
        SESSION.store(state, Ordering::Release);
    }
    let lit = match (state, DISPLAY.load(Ordering::Acquire)) {
        (0, _) | (_, 0) => Some(false),
        (1, 1) => Some(true),
        _ => None,
    };
    if lit != Some(true) {
        return (Window::new(lit, None, idle_minutes, String::new()), 0);
    }
    let mut input = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    let idle = if unsafe { GetLastInputInfo(&mut input) } != 0 {
        elapsed(ticks() as u32, input.dwTime)
    } else {
        None
    };
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
    }
    (Window::new(lit, idle, idle_minutes, name_at(pid, at)), pid)
}

pub fn included(flags: u8, status: i32, kind: u32) -> bool {
    flags & 0x83 == 1 && status == 1 && !matches!(kind, 24 | 131)
}

/// 只看处于运行状态的物理网卡。使用接口 LUID 匹配，排除回环、VPN 和过滤器。
pub fn adapters() -> Adapters {
    let mut result = Adapters::new();
    unsafe {
        let mut table = null_mut();
        if GetIfTable2(&mut table) != 0 || table.is_null() {
            return result;
        }
        let rows =
            std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        for r in rows {
            if included(
                r.InterfaceAndOperStatusFlags._bitfield,
                r.OperStatus,
                r.Type,
            ) && r.InOctets <= i64::MAX as u64
                && r.OutOctets <= i64::MAX as u64
            {
                result.insert(
                    r.InterfaceLuid.Value,
                    Bytes {
                        rx: r.InOctets as i64,
                        tx: r.OutOctets as i64,
                    },
                );
            }
        }
        FreeMibTable(table.cast());
    }
    result
}
