use std::time::Duration;

use rusqlite::{Connection, OptionalExtension};
use serenade_core::{
    VideoId,
    lyrics::{Lyrics, Shift},
};

use crate::{Store, StoreError, store::unix_now};

const MOST_SONGS: usize = 5_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LyricsRecord {
    pub lyrics: Option<Lyrics>,
    pub is_chosen: bool,
    pub asked_lrclib: bool,
    pub shift: Shift,
    pub age: Duration,
}

impl Store {
    pub async fn lyrics(&self, song: &VideoId) -> Result<Option<LyricsRecord>, StoreError> {
        let song = song.as_str().to_owned();
        let question = "SELECT lyrics, is_chosen, asked_lrclib, shift_ms, kept_at
            FROM lyrics WHERE video_id = ?";
        let known = self.ask_everywhere(move |database| {
            database
                .query_row(question, [&song], |row| {
                    let text: Option<String> = row.get(0)?;
                    let lyrics = text.as_deref().map(serde_json::from_str).transpose();
                    let kept_at: u64 = row.get(4)?;
                    let was_readable = lyrics.is_ok();
                    let age = unix_now().saturating_sub(if was_readable { kept_at } else { 0 });
                    Ok(LyricsRecord {
                        lyrics: lyrics.unwrap_or_default(),
                        is_chosen: was_readable && row.get(1)?,
                        asked_lrclib: row.get(2)?,
                        shift: Shift::from_ms(row.get(3)?),
                        age: Duration::from_secs(age),
                    })
                })
                .optional()
        });
        Ok(known.await?.into_iter().flatten().next())
    }

    pub fn keep_lyrics(&self, song: &VideoId, lyrics: Option<&Lyrics>, asked_lrclib: bool) {
        let change = "INSERT INTO lyrics (video_id, lyrics, is_chosen, asked_lrclib, kept_at)
            VALUES (?, ?, 0, ?, ?)
            ON CONFLICT DO UPDATE SET lyrics = excluded.lyrics, is_chosen = 0,
                asked_lrclib = excluded.asked_lrclib, kept_at = excluded.kept_at";
        let song = song.as_str().to_owned();
        let text = lyrics.and_then(|lyrics| serde_json::to_string(lyrics).ok());
        self.tell_new("lyrics", move |database| {
            database.execute(change, (song, text, asked_lrclib, unix_now()))?;
            let oldest = "DELETE FROM lyrics WHERE video_id IN (
                SELECT video_id FROM lyrics WHERE is_chosen = 0 AND shift_ms = 0
                ORDER BY kept_at DESC LIMIT -1 OFFSET ?)";
            database.execute(oldest, [MOST_SONGS]).map(drop)
        });
    }

    pub fn choose_lyrics(&self, song: &VideoId, lyrics: &Lyrics) {
        let change = "INSERT OR REPLACE INTO lyrics
            (video_id, lyrics, is_chosen, asked_lrclib, kept_at) VALUES (?, ?, 1, 1, ?)";
        let song = song.as_str().to_owned();
        let Ok(text) = serde_json::to_string(lyrics) else {
            return;
        };
        self.tell_new("lyrics", move |database| {
            database.execute(change, (song, text, unix_now())).map(drop)
        });
    }

    pub fn shift_lyrics(&self, song: &VideoId, shift: Shift) {
        let song = song.as_str().to_owned();
        self.change("lyrics", move |records| {
            if let Some(passing) = &records.passing {
                copy_lyrics(&records.kept, passing, &song)?;
            }
            let change = "UPDATE lyrics SET shift_ms = ? WHERE video_id = ?";
            let lyrics = records.for_new_entries();
            lyrics.execute(change, (shift.ms(), song)).map(drop)
        });
    }

    pub fn forget_lyrics(&self, song: &VideoId) {
        let song = song.as_str().to_owned();
        self.tell_everywhere("lyrics", move |database| {
            database
                .execute("DELETE FROM lyrics WHERE video_id = ?", [&song])
                .map(drop)
        });
    }
}

fn copy_lyrics(from: &Connection, to: &Connection, song: &str) -> rusqlite::Result<()> {
    type Lyrics = (String, Option<String>, bool, bool, i64, u64);
    let question = "SELECT video_id, lyrics, is_chosen, asked_lrclib, shift_ms, kept_at
        FROM lyrics WHERE video_id = ?";
    let known: Option<Lyrics> = from
        .query_row(question, [song], |row| row.try_into())
        .optional()?;
    let Some(known) = known else {
        return Ok(());
    };
    let insert = "INSERT OR IGNORE INTO lyrics
        (video_id, lyrics, is_chosen, asked_lrclib, shift_ms, kept_at) VALUES (?, ?, ?, ?, ?, ?)";
    to.execute(insert, known).map(drop)
}

#[cfg(test)]
mod tests {
    use serenade_core::lyrics::{LyricsSource, LyricsText};

    use super::*;

    fn lyrics(text: &str) -> Lyrics {
        Lyrics {
            source: LyricsSource::YouTube,
            credit: None,
            text: LyricsText::plain(text).unwrap(),
        }
    }

    fn song(number: usize) -> VideoId {
        VideoId::parse(&format!("song{number:07}")).unwrap()
    }

    #[tokio::test]
    async fn a_shift_outlives_new_lyrics_but_not_another_choice() {
        let folder = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(&folder.path().join("serenade.db")).unwrap();
        let song = song(1);
        assert_eq!(store.lyrics(&song).await.unwrap(), None);
        store.keep_lyrics(&song, None, false);
        store.shift_lyrics(&song, Shift::from_ms(150));
        store.keep_lyrics(&song, Some(&lyrics("new")), true);
        let kept = store.lyrics(&song).await.unwrap().unwrap();
        assert_eq!(kept.lyrics, Some(lyrics("new")));
        assert_eq!(kept.shift.ms(), 150);
        assert!(kept.asked_lrclib && !kept.is_chosen);
        store.choose_lyrics(&song, &lyrics("other"));
        let kept = store.lyrics(&song).await.unwrap().unwrap();
        assert_eq!((kept.shift.ms(), kept.is_chosen), (0, true));
        store.forget_lyrics(&song);
        assert_eq!(store.lyrics(&song).await.unwrap(), None);
    }

    #[tokio::test]
    async fn lyrics_of_an_older_version_are_asked_for_again() {
        let folder = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(&folder.path().join("serenade.db")).unwrap();
        let song = song(1);
        store.choose_lyrics(&song, &lyrics("one"));
        store.tell("lyrics", |database| {
            let change = "UPDATE lyrics SET lyrics = '{\"old\": 1}', shift_ms = 50";
            database.execute(change, ()).map(drop)
        });
        let kept = store.lyrics(&song).await.unwrap().unwrap();
        assert_eq!(kept.lyrics, None);
        assert!(!kept.is_chosen && kept.age > Duration::from_secs(1_000_000));
        assert_eq!(kept.shift.ms(), 50);
    }

    #[tokio::test]
    async fn the_oldest_songs_go_first_and_chosen_ones_stay() {
        let folder = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(&folder.path().join("serenade.db")).unwrap();
        store.choose_lyrics(&song(0), &lyrics("chosen"));
        store.tell("lyrics", |database| {
            let change = "WITH RECURSIVE songs (number) AS
                    (VALUES (1) UNION ALL SELECT number + 1 FROM songs WHERE number < 5000)
                INSERT INTO lyrics
                SELECT printf('song%07d', number), NULL, 0, 0, 0, number FROM songs";
            database.execute(change, ()).map(drop)
        });
        store.keep_lyrics(&song(9_999), Some(&lyrics("new")), false);
        assert_eq!(store.lyrics(&song(1)).await.unwrap(), None);
        for kept in [0, 2, 5_000, 9_999] {
            assert!(store.lyrics(&song(kept)).await.unwrap().is_some());
        }
    }
}
