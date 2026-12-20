//! 用独立元数据保存更新节流时间和提醒。读取失败时仅停用后台检查，不阻断本地统计。
use super::*;
use ttg_core::updates::UpdateLog;

/// 区分初次安装和受损元数据。损坏的记录不能解释为允许立即重新联网。
fn read(db: &Connection) -> Result<UpdateLog> {
    let value: Option<String> = db
        .query_row(
            "SELECT value FROM metadata WHERE key='release_check'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    match value {
        None => Ok(UpdateLog::default()),
        Some(text) => Ok(serde_json::from_str(&text)?),
    }
}

/// 每次只写一条记录，提交成功后才允许使用新的内存状态。
fn write(db: &Connection, log: &UpdateLog) -> Result<()> {
    db.execute(
        "INSERT OR REPLACE INTO metadata(key,value) VALUES('release_check',?1)",
        [serde_json::to_string(log)?],
    )?;
    Ok(())
}

/// 撤回许可与清空待显示内容在同一事务中完成。旧缓存已损坏也不能妨碍用户关闭。
pub(super) fn discard_pending(db: &Connection) -> Result<()> {
    if let Ok(mut log) = read(db) {
        log.dismiss();
        write(db, &log)?;
    }
    Ok(())
}

impl Store {
    /// 读取只包含时间和公开版本信息的本地检查记录。
    pub fn update_log(&self) -> Result<UpdateLog> {
        read(&self.db)
    }

    /// 用已经落库的明确选择兜底，避免未完成的设置或预览误触发联网。
    pub fn save_update_log(&self, log: &UpdateLog) -> Result<()> {
        let prefs = self.settings()?;
        ensure!(
            prefs.started && prefs.auto_updates == Some(true),
            "未开启自动检查"
        );
        write(&self.db, log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ttg_core::updates::Release;

    #[test]
    fn upgrade_opt_in_restart_and_revoke_preserve_all_other_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("usage.db");
        let mut store = Store::open(&path).unwrap();
        store
            .db
            .execute(
                "INSERT INTO preferences VALUES(1,?1)",
                [r#"{"started":true,"paused":true,"dayStart":4}"#],
            )
            .unwrap();
        let mut prefs = store.settings().unwrap();
        assert_eq!(prefs.auto_updates, None);
        let mut log = store.update_log().unwrap().reserve(100).unwrap();
        assert!(store.save_update_log(&log).is_err());
        prefs.auto_updates = Some(true);
        store.save_settings(&prefs).unwrap();
        log.complete(Release {
            version: "999.0.0".into(),
            notes: "测试".into(),
        });
        store.save_update_log(&log).unwrap();
        drop(store);
        let mut store = Store::open(&path).unwrap();
        assert_eq!(store.update_log().unwrap(), log);
        assert!(store.update_log().unwrap().pending().is_some());
        prefs.auto_updates = Some(false);
        store.save_settings(&prefs).unwrap();
        assert!(store.save_update_log(&log).is_err());
        drop(store);
        let store = Store::open(&path).unwrap();
        assert_eq!(store.settings().unwrap(), prefs);
        assert_eq!(store.settings().unwrap().day_start, 4);
        assert!(store.settings().unwrap().paused);
        assert!(store.update_log().unwrap().pending().is_none());
        assert!(!store.update_log().unwrap().due(101));
    }

    #[test]
    fn bad_cache_blocks_checks_but_not_revocation() {
        let mut store = Store::open(Path::new(":memory:")).unwrap();
        let mut prefs = Settings {
            started: true,
            auto_updates: Some(true),
            ..Settings::default()
        };
        store.save_settings(&prefs).unwrap();
        store
            .db
            .execute("INSERT INTO metadata VALUES('release_check','broken')", [])
            .unwrap();
        assert!(store.update_log().is_err());
        prefs.auto_updates = Some(false);
        store.save_settings(&prefs).unwrap();
        assert_eq!(store.settings().unwrap().auto_updates, Some(false));
    }
}
