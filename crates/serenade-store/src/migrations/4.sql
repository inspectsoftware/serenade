CREATE TABLE logins (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    added_at INTEGER NOT NULL,
    renewed_at INTEGER NOT NULL
) STRICT;

CREATE TABLE accounts (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    login_id INTEGER NOT NULL REFERENCES logins ON DELETE CASCADE,
    channel_key TEXT NOT NULL,
    name TEXT NOT NULL,
    handle TEXT,
    picture TEXT,
    auth_user INTEGER NOT NULL,
    page_id TEXT,
    tier TEXT NOT NULL,
    tier_seen_at INTEGER NOT NULL DEFAULT 0,
    UNIQUE (login_id, channel_key)
) STRICT;

ALTER TABLE player_state ADD COLUMN account_id INTEGER REFERENCES accounts ON DELETE SET NULL;

CREATE TABLE outbox (
    account_id INTEGER NOT NULL REFERENCES accounts ON DELETE CASCADE,
    kind TEXT NOT NULL,
    target TEXT NOT NULL,
    wish TEXT NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0,
    next_try_at INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (account_id, kind, target)
) STRICT, WITHOUT ROWID;

CREATE TABLE opinions (
    account_id INTEGER NOT NULL REFERENCES accounts ON DELETE CASCADE,
    video_id TEXT NOT NULL,
    opinion TEXT NOT NULL,
    PRIMARY KEY (account_id, video_id)
) STRICT, WITHOUT ROWID;

CREATE TABLE local_likes (
    video_id TEXT PRIMARY KEY REFERENCES songs,
    liked_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

CREATE TABLE local_history (
    id INTEGER PRIMARY KEY,
    video_id TEXT NOT NULL REFERENCES songs,
    played_at INTEGER NOT NULL
) STRICT;

DROP TABLE pages;

CREATE TABLE pages (
    account_id INTEGER NOT NULL,
    name TEXT NOT NULL,
    page TEXT NOT NULL,
    kept_at INTEGER NOT NULL,
    PRIMARY KEY (account_id, name)
) STRICT, WITHOUT ROWID;
