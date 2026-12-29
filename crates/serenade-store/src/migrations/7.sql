CREATE TABLE reports (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    service TEXT NOT NULL,
    report TEXT NOT NULL,
    made_at INTEGER NOT NULL
) STRICT;

CREATE INDEX reports_of_service ON reports (service, id);
