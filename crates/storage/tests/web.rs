use rusqlite::Connection;
use tempfile::{TempDir, tempdir};
use ttg_core::*;
use ttg_storage::{Store, WebStat};

/// 独立测试库，开启网站记录的操作等同于首次主动在界面保存。
fn setup() -> (TempDir, Store) {
    let dir = tempdir().unwrap();
    let mut store = Store::open(&dir.path().join("test.db")).unwrap();
    store
        .save_settings(&Settings {
            started: true,
            paused: false,
            web: WebSettings {
                mode: WebMode::Pages,
                ..Default::default()
            },
            ..Settings::default()
        })
        .unwrap();
    (dir, store)
}

/// 成对构造前台活动和网页细分，不把地址放入提交批次。
fn sample(store: &Store, start: i64, end: i64, app: &str, state: Presence, host: &str) -> Batch {
    let page = WebPage::identify(
        &format!("https://{host}/private-path?secret=abc"),
        "示例课程",
        &store.settings().unwrap().web,
        &store.web_salt().unwrap(),
    )
    .unwrap();
    Batch {
        activities: vec![Activity {
            start,
            end,
            window: Window {
                app: app.into(),
                state,
            },
        }],
        visits: vec![WebVisit {
            start,
            end,
            browser: app.into(),
            state,
            page,
        }],
        ..Default::default()
    }
}

fn history(store: &Store) -> Vec<WebStat> {
    store
        .web_report(
            Span {
                start: 0,
                end: 200_000,
            },
            &store.settings().unwrap(),
            &Batch::default(),
        )
        .unwrap()
}

#[test]
fn existing_v3_data_upgrades_without_granting_consent() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("v3.db");
    let db = Connection::open(&path).unwrap();
    db.execute_batch(include_str!("../src/schema.sql")).unwrap();
    db.execute_batch(r#"INSERT INTO activity VALUES(120,145,1,'chrome');
        INSERT INTO network VALUES(120,100,500,10,10,0,0);
        INSERT INTO metadata VALUES('imported','1');
        INSERT INTO preferences VALUES(1,'{"started":true,"paused":false,"idleMinutes":9,"autoUpdates":true,"web":{"mode":"pages"}}');"#).unwrap();
    drop(db);
    let store = Store::open(&path).unwrap();
    let prefs = store.settings().unwrap();
    assert_eq!(prefs.web, WebSettings::default());
    assert_eq!(prefs.auto_updates, None);
    assert_eq!(prefs.idle_minutes, 9);
    assert!(prefs.recording());
    assert_eq!(
        store.summary(Span { start: 0, end: 180 }).unwrap(),
        (25, Some(600))
    );
    assert!(history(&store).is_empty());
    assert!(!store.can_import().unwrap());
    let salt = store.web_salt().unwrap();
    drop(store);
    assert_eq!(Store::open(&path).unwrap().web_salt().unwrap(), salt);
}

#[test]
fn failed_upgrade_is_transactional() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("v3.db");
    let db = Connection::open(&path).unwrap();
    db.execute_batch(include_str!("../src/schema.sql")).unwrap();
    db.execute_batch("INSERT INTO metadata VALUES('web_salt','collision'); INSERT INTO activity VALUES(5,20,1,'editor');").unwrap();
    drop(db);
    assert!(Store::open(&path).is_err());
    let db = Connection::open(path).unwrap();
    assert_eq!(
        db.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        3
    );
    assert!(db.prepare("SELECT * FROM web_visit").is_err());
    assert_eq!(
        db.query_row("SELECT count(*) FROM activity", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn pending_cross_midnight_state_and_flush_are_one_segment() {
    let (_dir, mut store) = setup();
    for start in [86395, 86400] {
        store
            .write(&sample(
                &store,
                start,
                start + 5,
                "chrome",
                Presence::Active,
                "demo.test",
            ))
            .unwrap();
    }
    let mut later = sample(&store, 86405, 86410, "chrome", Presence::Idle, "demo.test");
    later.visits[0].page.title = "示例课程 2".into();
    let reader = store.reader().unwrap();
    store.write(&later).unwrap();
    let totals = reader
        .web_report(
            Span {
                start: 86397,
                end: 86408,
            },
            &store.settings().unwrap(),
            &later,
        )
        .unwrap();
    assert_eq!(totals.len(), 1);
    let stat = &totals[0];
    assert_eq!(
        (
            stat.screen,
            stat.active,
            stat.idle,
            stat.segments,
            stat.last_seen
        ),
        (11, 8, 3, 1, 86408)
    );
    assert_eq!(stat.title, "示例课程 2");
    assert_eq!(history(&store)[0].screen, 15);
    store
        .write(&sample(
            &store,
            86420,
            86426,
            "chrome",
            Presence::Active,
            "demo.test",
        ))
        .unwrap();
    assert_eq!(history(&store)[0].segments, 2);
    let today = store
        .web_report(
            Span {
                start: 86400,
                end: 86410,
            },
            &store.settings().unwrap(),
            &Batch::default(),
        )
        .unwrap();
    assert_eq!(today[0].screen, 10);
}

#[test]
fn web_changes_do_not_rewrite_or_leak_previous_titles() {
    let (dir, mut store) = setup();
    store
        .write(&sample(
            &store,
            0,
            10,
            "chrome",
            Presence::Active,
            "demo.test",
        ))
        .unwrap();
    let mut prefs = store.settings().unwrap();
    prefs.web.mode = WebMode::Sites;
    store.save_settings(&prefs).unwrap();
    store
        .write(&sample(
            &store,
            10,
            20,
            "chrome",
            Presence::Active,
            "demo.test",
        ))
        .unwrap();
    prefs.web.mode = WebMode::Off;
    store.save_settings(&prefs).unwrap();
    let rows = history(&store);
    assert_eq!(rows.len(), 2);
    assert!(rows[0].page_id.is_empty() && rows[0].title.is_empty());
    assert_eq!(rows[1].title, "示例课程");
    let file = dir.path().join("backup.db");
    store.backup(&file).unwrap();
    let raw = std::fs::read(&file).unwrap();
    for forbidden in ["private-path", "secret=abc", "https://demo.test"] {
        assert!(
            !raw.windows(forbidden.len())
                .any(|w| w == forbidden.as_bytes())
        );
    }
    let backup = Store::open(&file).unwrap();
    assert_eq!(backup.web_salt().unwrap(), store.web_salt().unwrap());
    assert_ne!(setup().1.web_salt().unwrap(), store.web_salt().unwrap());
    assert_eq!(history(&backup)[1].title, rows[1].title);
}

#[test]
fn invalid_or_unparented_web_record_rolls_back_entire_batch() {
    let (_dir, mut store) = setup();
    for scenario in 0..7 {
        let mut batch = sample(&store, 120, 130, "chrome", Presence::Active, "demo.test");
        match scenario {
            0 => batch.activities.clear(),
            1 => batch.visits[0].end += 1,
            2 => batch.visits[0].state = Presence::Idle,
            3 => batch.visits[0].page.host = "https://demo.test".into(),
            4 => batch.visits[0].page.page_id = "invalid".into(),
            5 => batch.visits[0].page.title = "https://demo.test/token".into(),
            _ => batch.visits[0].browser = "msedge".into(),
        }
        assert!(store.write(&batch).is_err());
        assert_eq!(store.last_end().unwrap(), 0);
        assert!(history(&store).is_empty());
    }
}

#[test]
fn hiding_a_browser_erases_only_its_web_data() {
    let (_dir, mut store) = setup();
    for (app, start) in [("chrome", 10), ("msedge", 20)] {
        store
            .write(&sample(
                &store,
                start,
                start + 10,
                app,
                Presence::Active,
                "demo.test",
            ))
            .unwrap();
    }
    let mut prefs = store.settings().unwrap();
    prefs.rules.insert(
        "chrome".into(),
        Rule {
            hidden: true,
            ..Default::default()
        },
    );
    store.save_settings(&prefs).unwrap();
    prefs.rules.clear();
    store.save_settings(&prefs).unwrap();
    assert_eq!(history(&store).len(), 1);
    assert_eq!(history(&store)[0].browser, "msedge");
    assert_eq!(store.summary(Span { start: 0, end: 60 }).unwrap().0, 20);
    store.clear().unwrap();
    assert!(history(&store).is_empty());
}

#[test]
fn deleting_one_host_is_exact_and_preserves_application_time() {
    let (_dir, mut store) = setup();
    for (domain, start) in [("demo.test", 0), ("www.demo.test", 10), ("demo.test", 20)] {
        store
            .write(&sample(
                &store,
                start,
                start + 10,
                "msedge",
                Presence::Active,
                domain,
            ))
            .unwrap();
    }
    assert!(store.clear_web(Some("")).is_err());
    assert_eq!(history(&store).len(), 2);
    store.clear_web(Some("demo.test")).unwrap();
    assert_eq!(history(&store).len(), 1);
    assert_eq!(history(&store)[0].host, "www.demo.test");
    store.clear_web(None).unwrap();
    assert!(history(&store).is_empty());
    assert_eq!(store.summary(Span { start: 0, end: 60 }).unwrap().0, 30);
}
