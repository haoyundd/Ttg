use ttg_core::{Bytes, Channels};
use ttg_windows::{protocol::*, *};

#[test]
fn wraps_input_clock() {
    assert_eq!(elapsed(4, u32::MAX - 10), Some(15));
}
#[test]
fn out_of_order_input_is_unknown() {
    assert_eq!(elapsed(1, 4), None);
}
#[test]
fn excludes_virtual_and_down() {
    for (flags, status, kind) in [
        (0, 1, 6),
        (3, 1, 6),
        (129, 1, 6),
        (1, 2, 6),
        (1, 1, 24),
        (1, 1, 131),
    ] {
        assert!(!included(flags, status, kind));
    }
    assert!(included(1, 1, 6));
}
#[test]
fn local_only() {
    assert_eq!(
        parse_ports(
            "http=127.0.0.1:1234;https=http://localhost:8888;socks=[::1]:5555;127.0.0.1:1234"
        ),
        vec![1234, 8888, 5555]
    );
}
#[test]
fn ignores_invalid_proxy() {
    assert!(
        parse_ports("https://host:555;192.168.1.1:8888;localhost:0;bad@127.0.0.1:42;::1:65536")
            .is_empty()
    );
}
#[test]
fn heartbeat_is_bounded() {
    let values = (1..=40).collect::<Vec<_>>();
    assert_eq!(ports(&request(&values)).unwrap(), values[..16]);
    assert!(ports(&[0; HEARTBEAT]).is_err());
}
#[test]
fn protocol_round_trip() {
    let f = Frame {
        lost: 1,
        rows: vec![Record {
            pid: 7,
            at: 50,
            traffic: Channels {
                direct: Bytes { rx: 100, tx: 20 },
                proxy: Bytes { rx: 3, tx: 4 },
            },
        }],
    };
    assert_eq!(Frame::decode(&f.encode().unwrap()).unwrap(), f);
}
#[test]
fn malformed_frames() {
    let f = Frame {
        lost: 0,
        rows: vec![Record {
            pid: 1,
            at: 0,
            traffic: Channels::default(),
        }],
    };
    let mut b = f.encode().unwrap();
    for i in 0..b.len() {
        assert!(Frame::decode(&b[..i]).is_err());
    }
    b[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(Frame::decode(&b).is_err());
}
#[test]
fn negative_counter_rejected() {
    let f = Frame {
        lost: 0,
        rows: vec![Record {
            pid: 5,
            at: 0,
            traffic: Channels {
                proxy: Bytes { rx: -1, tx: 0 },
                ..Channels::default()
            },
        }],
    };
    assert!(Frame::decode(&f.encode().unwrap()).is_err());
}
#[test]
fn self_identity_resolves() {
    let pid = std::process::id();
    let h = process_handle(pid).unwrap();
    assert!(user_sid(&h).unwrap().starts_with("S-1-"));
    assert!(session(pid).is_some());
    assert_ne!(name_at(pid, i64::MAX), ttg_core::UNKNOWN);
    assert_eq!(name_at(pid, 0), ttg_core::UNKNOWN);
}

/// 同一帧共用进程信息时，仍按各自的事件秒判断 PID 是否已创建。
#[test]
fn shared_identity_checks_each_event_time() {
    let pid = std::process::id();
    let identity = ProcessIdentity::read(pid);
    let created = creation_second(&process_handle(pid).unwrap()).unwrap();
    assert_eq!(identity.name_at(created), name_at(pid, created));
    assert_ne!(identity.name_at(created), ttg_core::UNKNOWN);
    assert_eq!(identity.name_at(created - 1), ttg_core::UNKNOWN);
    assert_eq!(ProcessIdentity::read(4).name_at(created), ttg_core::SYSTEM);
    assert_eq!(ProcessIdentity::read(0).name_at(created), ttg_core::UNKNOWN);
}
#[test]
fn same_recorder_cannot_be_claimed_twice() {
    let _first = claim_recorder();
    assert!(claim_recorder().is_err());
}
#[test]
fn elapsed_clock_moves() {
    let now = ticks();
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert!(ticks() > now);
}
#[test]
fn adapter_read_does_not_overflow() {
    for data in adapters().values() {
        assert!(data.rx >= 0 && data.tx >= 0);
    }
}
/// 仅输出系统状态类别和接口数。不会输出或保存前台应用名。
#[test]
#[ignore = "本地交互式桌面检查，不适用于无桌面的 CI"]
fn real_desktop_probe() {
    listen();
    std::thread::sleep(std::time::Duration::from_secs(2));
    let time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let (window, _) = foreground(5, time);
    println!(
        "display={:?}, physical_adapters={}, proxy_configured={}",
        window.state,
        adapters().len(),
        !proxy_ports().is_empty()
    );
    assert_ne!(window.state, ttg_core::Presence::DisplayUnknown);
    assert!(!adapters().is_empty());
}

/// 持续读取真实桌面和网卡。进程名立即替换，结果只输出各项有效采样秒数和合计。
#[test]
#[ignore = "仅用于本机非提权连续采样验收"]
fn sustained_desktop_probe() {
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
    use ttg_core::{PRIVATE, Sample, Sampler, Settings};
    listen();
    std::thread::sleep(Duration::from_secs(1));
    let begin = Instant::now();
    let mut sampler = Sampler::default();
    let p = Settings::default();
    for i in 0..=180 {
        let at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        let (mut window, _) = foreground(5, at);
        if window.state.lit() {
            window.app = PRIVATE.into();
        }
        let s = Sample {
            at,
            tick: ticks(),
            adapters: adapters(),
            window,
            live: false,
        };
        sampler.observe(s, vec![], 0, &p);
        if i < 180 {
            std::thread::sleep(Duration::from_secs(i + 1).saturating_sub(begin.elapsed()));
        }
    }
    let seconds = sampler
        .pending
        .minutes
        .values()
        .map(|m| m.observed)
        .sum::<i64>();
    let covered = sampler
        .pending
        .minutes
        .values()
        .map(|m| m.device)
        .sum::<i64>();
    let amount = sampler
        .pending
        .minutes
        .values()
        .map(|m| m.bytes.total())
        .sum::<i64>();
    let accounted = sampler
        .pending
        .activities
        .iter()
        .map(|a| a.end - a.start)
        .sum::<i64>();
    println!(
        "probe: seconds={seconds}, activity={accounted}, valid_adapter_seconds={covered}, total_bytes={amount}"
    );
    assert_eq!(accounted, seconds);
    assert!((178..=182).contains(&seconds));
    assert!(covered > 0 && amount > 0);
}
