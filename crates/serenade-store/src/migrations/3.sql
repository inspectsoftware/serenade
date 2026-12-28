CREATE TABLE lyrics (
    video_id TEXT PRIMARY KEY,
    lyrics TEXT,
    is_chosen INTEGER NOT NULL,
    asked_lrclib INTEGER NOT NULL,
    shift_ms INTEGER NOT NULL DEFAULT 0,
    kept_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
