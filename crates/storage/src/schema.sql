BEGIN IMMEDIATE;
CREATE TABLE activity(
    start INTEGER PRIMARY KEY CHECK(start>=0), end INTEGER NOT NULL CHECK(end>start),
    state INTEGER NOT NULL CHECK(state BETWEEN 0 AND 4), app TEXT NOT NULL
) STRICT;
CREATE INDEX activity_end ON activity(end);
CREATE TABLE network(
    at INTEGER PRIMARY KEY CHECK(at>=0 AND at%60=0),
    rx INTEGER NOT NULL CHECK(rx>=0), tx INTEGER NOT NULL CHECK(tx>=0),
    observed INTEGER NOT NULL CHECK(observed BETWEEN 0 AND 60),
    device INTEGER NOT NULL CHECK(device BETWEEN 0 AND observed),
    perapp INTEGER NOT NULL CHECK(perapp BETWEEN 0 AND observed),
    lost INTEGER NOT NULL CHECK(lost>=0)
) STRICT;
CREATE TABLE flow(
    at INTEGER NOT NULL CHECK(at>=0 AND at%60=0), app TEXT NOT NULL,
    context INTEGER NOT NULL CHECK(context BETWEEN 0 AND 3),
    rx INTEGER NOT NULL CHECK(rx>=0), tx INTEGER NOT NULL CHECK(tx>=0),
    proxy_rx INTEGER NOT NULL CHECK(proxy_rx>=0), proxy_tx INTEGER NOT NULL CHECK(proxy_tx>=0),
    PRIMARY KEY(at,app,context)
) STRICT, WITHOUT ROWID;
CREATE INDEX flow_by_app ON flow(app,at);
CREATE TABLE preferences(id INTEGER PRIMARY KEY CHECK(id=1), json TEXT NOT NULL) STRICT;
CREATE TABLE notices(
    period TEXT NOT NULL, app TEXT NOT NULL, channel TEXT NOT NULL,
    threshold INTEGER NOT NULL, PRIMARY KEY(period,app,channel,threshold)
) STRICT, WITHOUT ROWID;
CREATE TABLE metadata(key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;
PRAGMA user_version=3;
COMMIT;
