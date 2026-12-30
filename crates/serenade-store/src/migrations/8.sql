CREATE TABLE youtube_songs (
    video_id TEXT PRIMARY KEY REFERENCES songs (video_id),
    added_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
