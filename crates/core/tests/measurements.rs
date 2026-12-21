use chrono::{NaiveDate, Utc};
use std::collections::HashMap;
use ttg_core::*;

fn prefs() -> Settings {
    Settings::default()
}
fn window() -> Window {
    Window::new(Some(true), Some(0), 5, "reader".into())
}
fn sample(at: i64, rx: i64) -> Sample {
    Sample {
        at,
        tick: at * 1000,
        window: window(),
        adapters: HashMap::from([(1, Bytes { rx, tx: rx * 2 })]),
        live: true,
    }
}
fn flow(at: i64, app: &str) -> Flow {
    Flow {
        at,
        app: app.into(),
        bytes: Channels {
            direct: Bytes { rx: 20, tx: 30 },
            proxy: Bytes { rx: 10, tx: 1 },
        },
    }
}

#[test]
fn no_recording_by_default() {
    assert!(!prefs().recording());
}
#[test]
fn idle_reading_is_screen_time() {
    let w = Window::new(Some(true), Some(300_000), 5, "reader".into());
    assert_eq!(w.state, Presence::Idle);
    assert!(w.state.lit());
    assert_eq!(w.classify("reader"), Context::Away);
}
#[test]
fn no_input_status_keeps_screen_time() {
    let w = Window::new(Some(true), None, 5, "app".into());
    assert!(w.state.lit());
    assert_eq!(w.classify("app"), Context::Unknown);
}
#[test]
fn off_discards_name() {
    assert!(
        Window::new(Some(false), None, 5, "private".into())
            .app
            .is_empty()
    );
}
#[test]
fn unknown_display_is_not_counted() {
    assert!(!Window::new(None, None, 5, "".into()).state.lit());
}
#[test]
fn normalizes_exe() {
    assert_eq!(app_key("  SpotIFY.EXE "), "spotify");
}
#[test]
fn rejects_paths() {
    for raw in [
        "C:\\a.exe",
        "path/foo",
        "a\nb",
        ":system",
        "",
        &"a".repeat(261),
    ] {
        assert_eq!(app_key(raw), UNKNOWN);
    }
}
#[test]
fn validates_settings() {
    let mut p = Settings {
        idle_minutes: 0,
        ..prefs()
    };
    assert!(p.validate().is_err());
    p.idle_minutes = 120;
    p.monthly_mib = -1;
    assert!(p.validate().is_err());
}
#[test]
fn rejects_invalid_alias() {
    let mut p = prefs();
    p.rules.insert(
        "good".into(),
        Rule {
            label: "x\ny".into(),
            ..Rule::default()
        },
    );
    assert!(p.validate().is_err());
}
#[test]
fn foreground_and_background() {
    assert_eq!(window().classify("other"), Context::Background);
    assert_eq!(window().classify("reader"), Context::Foreground);
    assert_eq!(window().classify(UNKNOWN), Context::Unknown);
}
#[test]
fn reset_adapter_is_missing() {
    assert_eq!(delta(&sample(1, 3).adapters, &sample(2, 2).adapters), None);
}
#[test]
fn measured_zero_is_present() {
    assert_eq!(
        delta(&sample(1, 3).adapters, &sample(2, 3).adapters),
        Some(Bytes::default())
    );
}
#[test]
fn skips_new_or_missing_adapters() {
    let mut a = sample(1, 3).adapters;
    a.insert(2, Bytes { rx: 10, tx: 10 });
    let mut b = sample(2, 6).adapters;
    b.insert(3, Bytes { rx: 100, tx: 100 });
    assert_eq!(delta(&a, &b).unwrap().rx, 3);
}
#[test]
fn cross_minute_preserves_bytes() {
    let mut s = Sampler::default();
    s.observe(sample(59, 10), vec![], 0, &prefs());
    s.observe(sample(62, 15), vec![], 0, &prefs());
    assert_eq!(s.pending.minutes[&0].bytes.rx, 2);
    assert_eq!(s.pending.minutes[&60].bytes.rx, 3);
    s.pending = Batch::default();
    s.observe(sample(63, 17), vec![], 0, &prefs());
    assert_eq!(s.pending.minutes[&60].bytes.rx, 2);
}
#[test]
fn same_second_does_not_move_counter() {
    let mut s = Sampler::default();
    s.observe(sample(60, 1), vec![], 0, &prefs());
    let mut b = sample(60, 4);
    b.window.app = "next".into();
    s.observe(b, vec![], 0, &prefs());
    s.observe(sample(61, 5), vec![], 0, &prefs());
    assert_eq!(s.pending.minutes[&60].bytes.rx, 4);
    assert_eq!(s.pending.activities[0].window.app, "next");
}
#[test]
fn sleep_is_not_backfilled() {
    let mut s = Sampler::default();
    s.observe(sample(10, 0), vec![], 0, &prefs());
    s.observe(sample(20, 10), vec![], 0, &prefs());
    assert!(s.pending.is_empty());
}
#[test]
fn time_adjustment_breaks_baseline() {
    let mut s = Sampler::default();
    s.observe(sample(10, 0), vec![], 0, &prefs());
    let mut b = sample(11, 3);
    b.tick += 9000;
    s.observe(b, vec![], 0, &prefs());
    assert!(s.pending.is_empty());
}
#[test]
fn pause_breaks_network() {
    let mut s = Sampler::default();
    s.observe(sample(10, 0), vec![], 0, &prefs());
    s.reset();
    s.observe(sample(12, 80), vec![flow(11, "reader")], 0, &prefs());
    assert!(s.pending.is_empty());
}
#[test]
fn delayed_flow_uses_original_foreground() {
    let mut s = Sampler::default();
    s.observe(sample(59, 1), vec![], 0, &prefs());
    let mut b = sample(60, 2);
    b.window.app = "other".into();
    s.observe(b, vec![], 0, &prefs());
    s.observe(
        sample(61, 3),
        vec![flow(59, "reader"), flow(60, "reader")],
        2,
        &prefs(),
    );
    assert_eq!(
        s.pending.flows[&(0, "reader".into(), Context::Foreground)]
            .direct
            .rx,
        20
    );
    assert_eq!(
        s.pending.flows[&(60, "reader".into(), Context::Background)]
            .proxy
            .rx,
        10
    );
    assert_eq!(s.pending.minutes[&60].lost, 2);
}
#[test]
fn hidden_mask_before_storage() {
    let mut p = prefs();
    p.rules.insert(
        "reader".into(),
        Rule {
            hidden: true,
            ..Rule::default()
        },
    );
    let mut s = Sampler::default();
    s.observe(sample(10, 0), vec![], 0, &p);
    s.observe(sample(11, 1), vec![flow(10, "reader")], 0, &p);
    assert_eq!(s.pending.activities[0].window.app, PRIVATE);
    assert_eq!(s.pending.flows.keys().next().unwrap().1, PRIVATE);
    s.observe(sample(13, 3), vec![], 0, &p);
    let (seconds, rates) = s.app_rates();
    assert_eq!(seconds, 1);
    assert_eq!(rates.len(), 1);
    assert_eq!(rates[PRIVATE].proxy.rx, 10);
}

/// 一帧含多个事件秒、两个通道、已过窗及未来事件，累计用量与实时均速分别验算。
#[test]
fn app_rates_use_event_time_not_arrival_time() {
    let mut s = Sampler::default();
    for at in 57..=62 {
        s.observe(sample(at, 0), vec![], 0, &prefs());
    }
    let events = [56, 57, 58, 59, 60, 61, 62, 63, 64]
        .into_iter()
        .map(|at| flow(at, "reader"))
        .chain([flow(59, "once")])
        .collect();
    s.observe(sample(63, 3), events, 0, &prefs());
    let (seconds, rates) = s.app_rates();
    assert_eq!(seconds, 3);
    assert_eq!(rates["reader"], flow(58, "reader").bytes);
    assert_eq!(rates["once"].direct, Bytes { rx: 7, tx: 10 });
    assert_eq!(rates["once"].proxy, Bytes { rx: 3, tx: 0 });
    assert_eq!(
        s.pending.flows[&(0, "reader".into(), Context::Foreground)]
            .direct
            .rx,
        60
    );
    assert_eq!(
        s.pending.flows[&(60, "reader".into(), Context::Foreground)]
            .proxy
            .rx,
        40
    );
    s.observe(sample(66, 8), vec![flow(58, "late")], 0, &prefs());
    assert_eq!(
        s.app_rates().1,
        std::collections::BTreeMap::from([("reader".into(), flow(61, "reader").bytes)])
    );
    assert_eq!(
        s.pending.flows[&(0, "late".into(), Context::Background)]
            .direct
            .tx,
        30
    );
    s.observe(sample(69, 9), vec![], 0, &prefs());
    assert_eq!(s.app_rates(), (3, Default::default()));
}

/// 首次连接的等待秒可收到真实流量，但不凭此假定这一整秒都已覆盖。
#[test]
fn confirmed_request_recovers_only_its_own_first_events() {
    let mut s = Sampler::default();
    let mut waiting = sample(100, 2);
    waiting.live = false;
    s.observe(waiting, vec![], 0, &prefs());
    s.confirm_network(100);
    s.observe(
        sample(101, 5),
        vec![flow(99, "old"), flow(100, "reader")],
        0,
        &prefs(),
    );
    assert_eq!(s.pending.flows.len(), 1);
    assert_eq!(s.pending.minutes[&60].perapp, 0);
    assert_eq!(s.app_rates(), (0, Default::default()));
    s.observe(sample(103, 7), vec![], 0, &prefs());
    assert_eq!(s.app_rates().0, 1);
    assert_eq!(s.app_rates().1["reader"].direct.rx, 20);
    s.reset_network();
    assert_eq!(s.app_rates(), (0, Default::default()));
    s.observe(sample(104, 11), vec![flow(103, "previous")], 0, &prefs());
    assert_eq!(s.pending.flows.len(), 1);
    assert_eq!(s.pending.minutes[&60].perapp, 2);
    assert_eq!(s.pending.minutes[&60].device, 4);
    assert_eq!(s.pending.minutes[&60].bytes.rx, 9);
}

/// 跨心跳故障、休眠和暂停不得出现旧应用或过期的零速。
#[test]
fn app_rates_invalidate_on_loss_and_clock_breaks() {
    for stop in ["offline", "sleep", "pause"] {
        let mut s = Sampler::default();
        s.observe(sample(10, 0), vec![flow(10, "reader")], 0, &prefs());
        s.observe(sample(13, 0), vec![], 0, &prefs());
        assert_eq!(s.app_rates().1.len(), 1);
        match stop {
            "offline" => {
                let mut lost = sample(14, 0);
                lost.live = false;
                s.observe(lost, vec![], 0, &prefs());
            }
            "sleep" => {
                s.observe(sample(21, 0), vec![], 0, &prefs());
            }
            _ => s.reset(),
        }
        assert_eq!(s.app_rates(), (0, Default::default()));
    }
}
#[test]
fn missing_service_still_counts_device() {
    let mut s = Sampler::default();
    let mut a = sample(1, 1);
    a.live = false;
    s.observe(a, vec![], 0, &prefs());
    s.observe(sample(2, 4), vec![flow(1, "x")], 0, &prefs());
    assert_eq!(s.pending.minutes[&0].perapp, 0);
    assert!(s.pending.flows.is_empty());
}
#[test]
fn old_events_not_replayed() {
    let mut s = Sampler::default();
    s.observe(
        sample(31, 0),
        vec![flow(30, "x"), flow(32, "x")],
        0,
        &prefs(),
    );
    assert!(s.pending.is_empty());
}

fn date(day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 5, day).unwrap()
}
#[test]
fn dst_spring_day_has_23_hours() {
    let d = NaiveDate::from_ymd_opt(2026, 3, 8).unwrap();
    assert_eq!(
        Period::in_zone(&chrono_tz::America::New_York, d, d, 0)
            .unwrap()
            .slots
            .len(),
        23
    );
}
#[test]
fn dst_autumn_day_has_25_hours() {
    let d = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
    assert_eq!(
        Period::in_zone(&chrono_tz::America::New_York, d, d, 0)
            .unwrap()
            .slots
            .len(),
        25
    );
}
#[test]
fn shifted_boundary_clips_crossing() {
    let p = Period::in_zone(&Utc, date(2), date(2), 4).unwrap();
    let mut data = Batch::default();
    data.activities.push(Activity {
        start: p.span.start - 60,
        end: p.span.start + 30,
        window: window(),
    });
    let mut r = Report::new(&p);
    r.add(&p, &data, &prefs(), None, true);
    assert_eq!(r.total.screen, 30);
    assert_eq!(r.timeline[0].start, p.span.start);
}
#[test]
fn reversed_date_rejected() {
    assert!(Period::new(date(2), date(1), 0).is_err());
}
#[test]
fn daily_and_monthly_slots_agree() {
    let p = Period::in_zone(&Utc, date(1), date(30), 0).unwrap();
    let mut data = Batch::default();
    for slot in &p.slots {
        data.flows.insert(
            (slot.start, "reader".into(), Context::Foreground),
            flow(0, "").bytes,
        );
    }
    let mut r = Report::new(&p);
    r.add(&p, &data, &prefs(), None, false);
    assert_eq!(r.total.traffic.direct.rx, 600);
    assert_eq!(r.total.traffic.proxy.rx, 300);
    assert_eq!(
        r.slots
            .iter()
            .map(|x| x.values.traffic.direct.rx)
            .sum::<i64>(),
        600
    );
    assert_eq!(r.total.net.bytes.rx, 0);
}
#[test]
fn csv_defuses_formula_and_quotes() {
    let p = Period::new(date(1), date(1), 0).unwrap();
    let mut r = Report::new(&p);
    r.apps.insert("=cmd(\"foo\")".into(), Totals::default());
    let csv = export(&r, &prefs());
    assert!(csv.contains("\"'=cmd(\"\"foo\"\")\""));
    assert!(csv.ends_with(",,,,\r\n"));
}
#[test]
fn filtering_chart_keeps_global_totals() {
    let p = Period::new(date(1), date(1), 0).unwrap();
    let mut data = Batch::default();
    data.activities.push(Activity {
        start: p.span.start,
        end: p.span.start + 70,
        window: window(),
    });
    let mut r = Report::new(&p);
    r.add(&p, &data, &prefs(), Some("other"), true);
    assert_eq!(r.total.active, 70);
    assert_eq!(r.slots[0].values.screen, 0);
    assert!(r.timeline.is_empty());
}

#[test]
fn missing_status_is_not_exported_as_measured_zero() {
    let p = Period::new(date(1), date(1), 0).unwrap();
    let mut r = Report::new(&p);
    r.total.net.observed = 60;
    r.total.unknown = 60;
    let columns = |report: &Report| {
        export(report, &prefs())
            .lines()
            .nth(1)
            .unwrap()
            .split(',')
            .map(str::to_string)
            .collect::<Vec<_>>()
    };
    assert_eq!(&columns(&r)[6..9], &["", "", ""]);
    r.total.unknown = 0;
    assert_eq!(&columns(&r)[6..9], &["0", "0", "0"]);
    r.total.screen = 60;
    assert_eq!(&columns(&r)[6..9], &["60", "", ""]);
}
