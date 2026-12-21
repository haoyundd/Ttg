use ttg_core::*;

/// 测试完全使用保留域名，不访问网站。
fn enabled(mode: WebMode) -> Settings {
    Settings {
        started: true,
        paused: false,
        web: WebSettings {
            mode,
            ..Default::default()
        },
        ..Default::default()
    }
}

fn page(address: &str, title: &str) -> WebPage {
    WebPage::identify(address, title, &enabled(WebMode::Pages).web, &[1; 32]).unwrap()
}

#[test]
fn opt_in_precedes_browser_access() {
    for app in ["chrome", "msedge"] {
        let mut prefs = enabled(WebMode::Off);
        assert!(!can_read_browser(&prefs, app));
        prefs.web.mode = WebMode::Sites;
        assert!(can_read_browser(&prefs, app));
        prefs.paused = true;
        assert!(!can_read_browser(&prefs, app));
        prefs.paused = false;
        prefs.started = false;
        assert!(!can_read_browser(&prefs, app));
        prefs.started = true;
        prefs.rules.insert(
            app.into(),
            Rule {
                hidden: true,
                ..Default::default()
            },
        );
        assert!(!can_read_browser(&prefs, app));
    }
    for unsupported in [
        "",
        ":private",
        "360se",
        "firefox",
        "msedgewebview2",
        "chromedriver",
    ] {
        assert!(!can_read_browser(&enabled(WebMode::Pages), unsupported));
    }
}

#[test]
fn sites_keep_no_title_or_identifier() {
    let addr = "https://News.Example.test:8443/secret?q=private#key";
    assert!(WebPage::identify(addr, "private", &WebSettings::default(), &[1; 32]).is_none());
    let site = WebPage::identify(addr, "private", &enabled(WebMode::Sites).web, &[1; 32]).unwrap();
    assert_eq!(
        site,
        WebPage {
            host: "news.example.test".into(),
            page_id: String::new(),
            title: String::new()
        }
    );
}

#[test]
fn invalid_and_local_locations_are_skipped() {
    let options = enabled(WebMode::Pages).web;
    for raw in [
        "",
        "about:blank",
        "file:///D:/photo",
        "chrome://settings",
        "edge://history",
        "chrome-extension://a.test/new",
        "ftp://foo.test/admin",
        "127.0.0.1:3456",
        "http://[::1]/",
        "localhost",
        "https://router.lan",
        "home.local",
        "http://private.internal",
        "user:pass@site.test",
        "https://u@site.test",
        "https:////example.test",
        "search words",
        "one.test\n/x",
        r"test.example\foo",
        "//example.test",
        "?x=1",
        "https://-a.example",
    ] {
        assert!(
            WebPage::identify(raw, "test", &options, &[42; 32]).is_none(),
            "accepted {raw:?}"
        );
    }
}

#[test]
fn only_safe_domains_can_enter_lists() {
    let mut options = enabled(WebMode::Sites).web;
    options.only_listed = true;
    assert!(options.validate().is_err());
    assert!(!options.permits("example.test"));
    for raw in [
        "https://one.test",
        "one.test/private",
        "one.test?word=abc",
        "*.test",
        "127.0.0.1",
        "user@abc.test",
        "bad..test",
        "localhost",
        "abc.test:80",
        "abc.test#x",
        "two test",
    ] {
        options.domains = vec![raw.to_string()];
        assert!(options.validate().is_err(), "{raw}");
    }
    options.domains = vec!["Example.TEST.".to_string(), "例子.测试".to_string()];
    assert!(options.validate().is_ok());
    assert!(options.permits("example.test"));
    assert!(options.permits("www.example.test"));
    assert!(options.permits("xn--fsqu00a.xn--0zwm56d"));
    assert!(!options.permits("badexample.test"));
    options.only_listed = false;
    assert!(!options.permits("www.example.test"));
    assert!(options.permits("badexample.test"));
}

#[test]
fn path_identity_stays_local_and_ignores_query_strings() {
    let a = page("https://demo.test/lesson/1?token=abc#chapter", "Lesson");
    let b = page("demo.test/lesson/1?token=def", "Lesson (2)");
    let c = page("demo.test/lesson/2", "Lesson");
    assert_eq!(a.page_id, b.page_id);
    assert_eq!(a.page_id.len(), 32);
    assert_ne!(a.page_id, c.page_id);
    let other = WebPage::identify(
        "demo.test/lesson/1",
        "Lesson",
        &enabled(WebMode::Pages).web,
        &[2; 32],
    )
    .unwrap();
    assert_ne!(a.page_id, other.page_id);
    assert!(!format!("{a:?}").contains("token"));
}

#[test]
fn video_numbers_can_separate_pages_without_storing_the_url() {
    let a = page("youtube.com/watch?v=video_123&token=abc", "Title");
    assert_eq!(
        a.page_id,
        page("youtube.com/watch?v=video_123#t", "Title").page_id
    );
    assert_ne!(
        a.page_id,
        page("youtube.com/watch?v=video_456", "Title").page_id
    );
    let b = page("bilibili.com/video/BV123", "Title");
    assert_eq!(
        b.page_id,
        page("bilibili.com/video/BV123?p=1", "Title").page_id
    );
    assert_ne!(
        b.page_id,
        page("bilibili.com/video/BV123?p=2", "Title").page_id
    );
}

#[test]
fn url_echoes_and_control_characters_do_not_become_titles() {
    for raw in [
        "https://demo.test/x",
        "demo.test/x",
        "/x",
        "key?word=test",
        "other.test:8080/path/to/key",
        "回跳到 cdn.test/private",
        "demo.test#fragment",
        "文件 #token=abc",
        "本机 10.0.0.1/user",
        r"D:\test",
    ] {
        assert!(page("demo.test/x", raw).title.is_empty());
    }
    assert_eq!(page("demo.test/x", "  读\n书\u{202e} ").title, "读书");
    assert_eq!(
        page("demo.test/x", &"书".repeat(500)).title.chars().count(),
        150
    );
}

#[test]
fn title_punctuation_and_redirect_parameters_do_not_hide_a_real_page() {
    for title in [
        "What is Rust?",
        "C# 教程",
        "问题 #42",
        "How to test? - Course",
    ] {
        let a = page("demo.test/lesson?next=https://secret.test/k", title);
        assert_eq!(a.title, title);
        assert_eq!(a.host, "demo.test");
        assert_eq!(a.page_id, page("demo.test/lesson", "同一篇文章").page_id);
    }
}

/// 以与生产一致的秒和毫秒时钟采样，不依赖真实系统时间。
fn sample(at: i64, app: &str, state: Presence) -> Sample {
    Sample {
        at,
        tick: at * 1000,
        window: Window {
            app: app.to_string(),
            state,
        },
        adapters: Adapters::default(),
        live: false,
    }
}

#[test]
fn active_only_keeps_browser_time_but_skips_idle_unknown_and_resumes_on_the_new_page() {
    let mut prefs = enabled(WebMode::Pages);
    prefs.web.active_only = true;
    let mut sampler = Sampler::default();
    // 注入多余的网页来验证落库前的第二道检查。跳过的时段不应串进新标题。
    for (at, state) in [
        Presence::Active,
        Presence::Idle,
        Presence::Idle,
        Presence::InputUnknown,
        Presence::Active,
        Presence::Off,
    ]
    .into_iter()
    .enumerate()
    {
        let current = page("reader.test/unit", &format!("合成课程{at}"));
        sampler.observe_page(
            sample(120 + at as i64, "chrome", state),
            vec![],
            0,
            &prefs,
            Some(current),
        );
    }
    let visits = &sampler.pending.visits;
    assert_eq!(visits.len(), 2);
    assert_eq!(
        (
            visits[0].start,
            visits[0].end,
            visits[0].page.title.as_str()
        ),
        (120, 121, "合成课程0")
    );
    assert_eq!(
        (
            visits[1].start,
            visits[1].end,
            visits[1].page.title.as_str()
        ),
        (124, 125, "合成课程4")
    );
    assert_eq!(
        sampler
            .pending
            .activities
            .iter()
            .map(|x| x.end - x.start)
            .sum::<i64>(),
        5
    );
    assert_eq!(sampler.pending.minutes[&120].observed, 5);
}

#[test]
fn web_activity_policy_never_counts_a_locked_screen() {
    let mut web = enabled(WebMode::Sites).web;
    for strict in [false, true] {
        web.active_only = strict;
        assert!(web.records(Presence::Active));
        assert_eq!(web.records(Presence::Idle), !strict);
        assert_eq!(web.records(Presence::InputUnknown), !strict);
        assert!(!web.records(Presence::Off));
        assert!(!web.records(Presence::DisplayUnknown));
    }
    web.mode = WebMode::Off;
    assert!(!web.records(Presence::Active));
}

#[test]
fn visits_partition_browser_time_without_inflating_screen_totals() {
    let mut s = Sampler::default();
    let p = enabled(WebMode::Pages);
    for (i, (key, state, address)) in [
        ("chrome", Presence::Active, "demo.test/a"),
        ("chrome", Presence::Active, "demo.test/a"),
        ("chrome", Presence::Idle, "demo.test/a"),
        ("chrome", Presence::Active, "demo.test/b"),
        ("chrome", Presence::Active, ""),
        ("editor", Presence::Active, ""),
        ("", Presence::Off, ""),
        ("msedge", Presence::InputUnknown, "demo.test/c"),
        ("editor", Presence::Active, ""),
    ]
    .into_iter()
    .enumerate()
    {
        let item = (!address.is_empty()).then(|| page(address, "Test"));
        s.observe_page(sample(i as i64, key, state), vec![], 0, &p, item);
    }
    let batch = &s.pending;
    assert_eq!(batch.visits.len(), 4);
    assert_eq!(batch.visits[0].end - batch.visits[0].start, 2);
    assert_eq!(batch.visits[1].state, Presence::Idle);
    assert_eq!(batch.visits.iter().map(|v| v.end - v.start).sum::<i64>(), 5);
    assert_eq!(
        batch
            .activities
            .iter()
            .filter(|v| v.window.state.lit())
            .map(|v| v.end - v.start)
            .sum::<i64>(),
        7
    );
    assert_eq!(batch.minutes[&0].observed, 8);
}

#[test]
fn no_replay_across_pause_sleep_clock_adjustment_or_privacy_change() {
    let p = enabled(WebMode::Pages);
    for scenario in 0..7 {
        let mut s = Sampler::default();
        s.observe_page(
            sample(100, "chrome", Presence::Active),
            vec![],
            0,
            &p,
            Some(page("demo.test/a", "Lesson")),
        );
        let mut current = p.clone();
        let mut next = sample(101, "chrome", Presence::Active);
        match scenario {
            0 => s.reset(),
            1 => s.reset_page(),
            2 => next.tick += 60_000,
            3 => next.at = 99,
            4 => current.paused = true,
            5 => current.web.mode = WebMode::Sites,
            _ => current.web.domains.push("demo.test".into()),
        }
        s.observe_page(next, vec![], 0, &current, None);
        assert!(s.pending.visits.is_empty());
        if scenario == 1 {
            assert_eq!(s.pending.activities.len(), 1)
        }
    }
}
