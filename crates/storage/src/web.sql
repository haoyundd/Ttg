-- 由 Rust 事务管理升级。只新增网页表和本库随机盐，旧版的活动与流量记录保持原样。
CREATE TABLE web_visit(
    start INTEGER PRIMARY KEY CHECK(start>=0),
    end INTEGER NOT NULL CHECK(end>start),
    browser TEXT NOT NULL CHECK(browser IN ('chrome','msedge')),
    state INTEGER NOT NULL CHECK(state IN (1,2,3)),
    host TEXT NOT NULL CHECK(length(host) BETWEEN 3 AND 253),
    page_id TEXT NOT NULL CHECK(page_id='' OR (length(page_id)=32 AND page_id NOT GLOB '*[^0-9a-f]*')),
    title TEXT NOT NULL CHECK(length(title)<=150 AND (page_id<>'' OR title=''))
) STRICT;
CREATE INDEX web_by_host ON web_visit(host);
INSERT INTO metadata VALUES('web_salt',hex(randomblob(32)));
PRAGMA user_version=4;
