CREATE TABLE about (
    needs_app TEXT NOT NULL
) STRICT;

CREATE TABLE songs (
    video_id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    artists TEXT NOT NULL,
    album_id TEXT,
    album TEXT,
    duration_ms INTEGER,
    cover_url TEXT,
    kind TEXT NOT NULL,
    explicit INTEGER NOT NULL,
    counterpart_id TEXT
) STRICT, WITHOUT ROWID;

CREATE TABLE queue (
    id INTEGER PRIMARY KEY,
    ord INTEGER NOT NULL,
    shuffled_ord INTEGER,
    video_id TEXT NOT NULL REFERENCES songs,
    origin TEXT,
    added_by TEXT NOT NULL
) STRICT;

CREATE TABLE player_state (
    one INTEGER PRIMARY KEY CHECK (one = 1),
    current_id INTEGER,
    position_ms INTEGER NOT NULL DEFAULT 0,
    repeat TEXT NOT NULL DEFAULT '"Off"',
    volume INTEGER NOT NULL DEFAULT 100,
    is_muted INTEGER NOT NULL DEFAULT 0
) STRICT;

INSERT INTO player_state (one) VALUES (1);

CREATE TABLE files (
    id TEXT PRIMARY KEY,
    video_id TEXT NOT NULL REFERENCES songs,
    itag INTEGER NOT NULL,
    codec TEXT NOT NULL,
    content_length INTEGER NOT NULL,
    duration_ms INTEGER NOT NULL,
    loudness_db REAL,
    slots BLOB NOT NULL,
    last_used_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

CREATE TABLE pin_files (
    file_id TEXT NOT NULL REFERENCES files ON DELETE CASCADE,
    pin TEXT NOT NULL,
    PRIMARY KEY (file_id, pin)
) STRICT, WITHOUT ROWID;

CREATE TABLE networks (
    id TEXT PRIMARY KEY,
    prefer_hls_until INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
