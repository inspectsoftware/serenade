use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use rusqlite::{Connection, Transaction};
use serenade_core::{
    VideoId,
    catalogue::{Collection, Song},
    provider::Reason,
};

use crate::{
    Pin, Store, StoreError,
    player::{
        SONG_COLUMN_COUNT, SONG_COLUMNS, forget_unused_songs, json, optional_json, save_song, song,
        to_json,
    },
    store::unix_now,
};

/// A song, album, playlist or episode that is kept for listening without internet.
#[derive(Clone, Debug, PartialEq)]
pub struct SavedList {
    pub pin: Pin,
    pub about: Option<Collection>,
    pub songs: Vec<Arc<Song>>,
    /// How many more songs YouTube counted than it showed.
    pub hidden: usize,
    /// When all its songs were last asked for, long ago if never.
    pub checked_at: SystemTime,
}

impl SavedList {
    pub fn unread(pin: Pin, about: Option<Collection>) -> Self {
        Self {
            pin,
            about,
            songs: Vec::new(),
            hidden: 0,
            checked_at: UNIX_EPOCH,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SavedRecord {
    pub lists: Vec<SavedList>,
    pub unsavable: Vec<(VideoId, Reason)>,
}

const LOOK_AGAIN_AFTER: Duration = Duration::from_hours(7 * 24);

impl Store {
    pub async fn saved(&self) -> Result<SavedRecord, StoreError> {
        self.ask(|database| {
            let too_old = unix_now().saturating_sub(LOOK_AGAIN_AFTER.as_secs());
            database.execute("DELETE FROM unsavable WHERE found_at < ?", [too_old])?;
            Ok(SavedRecord {
                lists: lists(database)?,
                unsavable: unsavable(database)?,
            })
        })
        .await
    }

    pub fn keep_saved(&self, list: SavedList) {
        self.tell("saved list", move |database| {
            let change = database.transaction()?;
            keep(&change, &list)?;
            change.commit()
        });
    }

    pub fn forget_saved(&self, pins: Vec<Pin>) {
        self.tell("saved lists", move |database| {
            let delete = "DELETE FROM saved WHERE pin = ?";
            for pin in pins {
                database.execute(delete, [to_json(&pin)])?;
            }
            forget_unused_songs(database)
        });
    }

    pub fn cannot_save(&self, song: Arc<Song>, why: Reason) {
        self.tell("unsavable song", move |database| {
            save_song(database, &song)?;
            let insert = "INSERT OR REPLACE INTO unsavable VALUES (?, ?, ?)";
            let row = (song.id.as_str(), to_json(&why), unix_now());
            database.execute(insert, row).map(drop)
        });
    }

    pub fn may_save_again(&self, songs: Vec<VideoId>) {
        self.tell("songs to try again", move |database| {
            let mut delete = database.prepare("DELETE FROM unsavable WHERE video_id = ?")?;
            songs
                .iter()
                .try_for_each(|song| delete.execute([song.as_str()]).map(drop))
        });
    }
}

fn keep(change: &Transaction, list: &SavedList) -> rusqlite::Result<()> {
    let pin = to_json(&list.pin);
    let checked_at = list.checked_at.duration_since(UNIX_EPOCH);
    let id: u64 = change.query_row(
        "INSERT INTO saved (pin, about, hidden, checked_at) VALUES (?, ?, ?, ?)
         ON CONFLICT (pin) DO UPDATE SET
             about = excluded.about, hidden = excluded.hidden, checked_at = excluded.checked_at
         RETURNING id",
        (
            &pin,
            list.about.as_ref().map(to_json),
            list.hidden,
            checked_at.unwrap_or_default().as_secs(),
        ),
        |row| row.get(0),
    )?;
    change.execute("DELETE FROM saved_songs WHERE saved_id = ?", [id])?;
    let mut insert =
        change.prepare("INSERT INTO saved_songs (saved_id, place, video_id) VALUES (?, ?, ?)")?;
    for (place, song) in (0_u64..).zip(&list.songs) {
        save_song(change, song)?;
        insert.execute((id, place, song.id.as_str()))?;
    }
    Ok(())
}

fn lists(database: &Connection) -> rusqlite::Result<Vec<SavedList>> {
    let question = "SELECT id, pin, about, hidden, checked_at FROM saved ORDER BY id";
    let mut saved = database.prepare(question)?;
    let mut lists = saved
        .query_map([], |row| {
            let id: u64 = row.get(0)?;
            let list = SavedList {
                hidden: row.get(3)?,
                checked_at: UNIX_EPOCH + Duration::from_secs(row.get(4)?),
                ..SavedList::unread(json(row, 1)?, optional_json(row, 2)?)
            };
            Ok((id, list))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let question = format!(
        "SELECT {SONG_COLUMNS}, saved_id FROM saved_songs JOIN songs USING (video_id)
         ORDER BY saved_id, place"
    );
    let mut songs = database.prepare(&question)?;
    let songs = songs.query_map([], |row| {
        Ok((row.get::<_, u64>(SONG_COLUMN_COUNT)?, song(row)?))
    })?;
    let mut at = 0;
    for row in songs {
        let (id, song) = row?;
        while lists[at].0 != id {
            at += 1;
        }
        lists[at].1.songs.push(Arc::new(song));
    }
    Ok(lists.into_iter().map(|(_, list)| list).collect())
}

fn unsavable(database: &Connection) -> rusqlite::Result<Vec<(VideoId, Reason)>> {
    let mut rows = database.prepare("SELECT video_id, why FROM unsavable")?;
    let rows = rows.query_map([], |row| {
        let id: String = row.get(0)?;
        Ok((VideoId::parse(&id), json(row, 1)?))
    })?;
    let known = rows.map(|row| row.map(|(id, why)| Some((id?, why))));
    known.filter_map(Result::transpose).collect()
}
