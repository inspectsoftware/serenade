use std::{collections::HashMap, sync::Arc, time::Duration};

use rusqlite::{Connection, Row, types::Type};
use serde::{Serialize, de::DeserializeOwned};
use serenade_core::{
    VideoId, Volume,
    account::Marks,
    catalogue::{Cover, Named, Song},
    effects::{Pitch, Speed, Tune},
    queue::{Entry, EntryId, SavedQueue},
};

use crate::{Store, StoreError};

pub(crate) const SONG_COLUMNS: &str = "songs.video_id, title, artists, album_id, album, songs.duration_ms, cover_url, kind, explicit, counterpart_id";
pub(crate) const SONG_COLUMN_COUNT: usize = 10;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PlayerRecord {
    pub queue: SavedQueue,
    pub position: Duration,
    pub volume: Volume,
    pub is_muted: bool,
    pub tune: Tune,
}

impl Store {
    pub async fn load_player(&self) -> Result<PlayerRecord, StoreError> {
        self.ask(|database| {
            let mut queue = load_queue(database)?;
            let state = "SELECT current_id, position_ms, repeat, volume, is_muted,
                                speed_percent, semitones FROM player_state";
            database.query_row(state, [], |row| {
                queue.current = row.get::<_, Option<u64>>(0)?.map(EntryId);
                queue.repeat = json(row, 2)?;
                Ok(PlayerRecord {
                    queue,
                    position: Duration::from_millis(row.get(1)?),
                    volume: Volume::from(row.get::<_, u8>(3)?),
                    is_muted: row.get(4)?,
                    tune: Tune {
                        speed: Speed::from_percent(row.get(5)?),
                        pitch: Pitch::from_semitones(row.get(6)?),
                    },
                })
            })
        })
        .await
    }

    pub fn save_queue(&self, queue: SavedQueue) {
        self.tell_new("queue", move |database| save_queue(database, &queue));
    }

    pub fn save_position(&self, current: Option<EntryId>, position: Duration) {
        self.tell_new("position", move |database| {
            let change = "UPDATE player_state SET current_id = ?, position_ms = ?";
            let place = (current.map(|id| id.0), millis(position));
            database.execute(change, place).map(drop)
        });
    }

    pub fn save_volume(&self, volume: Volume, is_muted: bool) {
        self.tell("volume", move |database| {
            let change = "UPDATE player_state SET volume = ?, is_muted = ?";
            database
                .execute(change, (volume.percent(), is_muted))
                .map(drop)
        });
    }

    pub fn save_tune(&self, tune: Tune) {
        self.tell("speed and pitch", move |database| {
            let change = "UPDATE player_state SET speed_percent = ?, semitones = ?";
            let tune = (tune.speed.percent(), tune.pitch.semitones());
            database.execute(change, tune).map(drop)
        });
    }
}

fn load_queue(database: &Connection) -> rusqlite::Result<SavedQueue> {
    let question = format!(
        "SELECT {SONG_COLUMNS}, queue.id, shuffled_ord, origin, added_by
         FROM queue JOIN songs USING (video_id) ORDER BY ord"
    );
    let mut statement = database.prepare(&question)?;
    let rows = statement.query_map([], |row| {
        let id: u64 = row.get(SONG_COLUMN_COUNT)?;
        let shuffled: Option<u64> = row.get(SONG_COLUMN_COUNT + 1)?;
        let origin: Option<Named> = optional_json(row, SONG_COLUMN_COUNT + 2)?;
        let entry = Entry {
            id: EntryId(id),
            song: Arc::new(song(row)?),
            origin: origin.map(Arc::new),
            added_by: json(row, SONG_COLUMN_COUNT + 3)?,
            blocked: None,
        };
        Ok((entry, shuffled))
    })?;
    let rows: Vec<_> = rows.collect::<Result<_, _>>()?;
    let mut shuffled: Vec<_> = rows
        .iter()
        .filter_map(|(entry, place)| Some(((*place)?, entry.id)))
        .collect();
    shuffled.sort_unstable();
    Ok(SavedQueue {
        shuffled: (!shuffled.is_empty()).then(|| shuffled.into_iter().map(|(_, id)| id).collect()),
        entries: rows.into_iter().map(|(entry, _)| entry).collect(),
        ..SavedQueue::default()
    })
}

fn save_queue(database: &mut Connection, queue: &SavedQueue) -> rusqlite::Result<()> {
    let shuffled: HashMap<_, _> = queue.shuffled.iter().flatten().zip(0_u64..).collect();
    let change = database.transaction()?;
    change.execute("DELETE FROM queue", [])?;
    {
        let mut insert = change.prepare(
            "INSERT INTO queue (id, ord, shuffled_ord, video_id, origin, added_by)
             VALUES (?, ?, ?, ?, ?, ?)",
        )?;
        for (place, entry) in (0_u64..).zip(&queue.entries) {
            save_song(&change, &entry.song)?;
            insert.execute((
                entry.id.0,
                place,
                shuffled.get(&entry.id),
                entry.song.id.as_str(),
                entry.origin.as_deref().map(to_json),
                to_json(&entry.added_by),
            ))?;
        }
    }
    change.execute(
        "UPDATE player_state SET current_id = ?, repeat = ?",
        (queue.current.map(|id| id.0), to_json(&queue.repeat)),
    )?;
    forget_unused_songs(&change)?;
    change.commit()
}

pub(crate) fn forget_unused_songs(database: &Connection) -> rusqlite::Result<()> {
    let change = "DELETE FROM songs WHERE video_id NOT IN
        (SELECT video_id FROM queue UNION SELECT video_id FROM files
         UNION SELECT video_id FROM local_likes UNION SELECT video_id FROM local_history
         UNION SELECT video_id FROM saved_songs UNION SELECT video_id FROM unsavable
         UNION SELECT video_id FROM youtube_songs)";
    database.execute(change, []).map(drop)
}

pub(crate) fn save_song(database: &Connection, song: &Song) -> rusqlite::Result<()> {
    let mut insert = database.prepare_cached(
        "INSERT INTO songs (video_id, title, artists, album_id, album, duration_ms,
                            cover_url, kind, explicit, counterpart_id)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT (video_id) DO UPDATE SET
             title = excluded.title, artists = excluded.artists,
             album_id = excluded.album_id, album = excluded.album,
             duration_ms = excluded.duration_ms, cover_url = excluded.cover_url,
             kind = excluded.kind, explicit = excluded.explicit,
             counterpart_id = excluded.counterpart_id",
    )?;
    let album = song.album.as_ref();
    insert
        .execute((
            song.id.as_str(),
            &song.title,
            to_json(&song.artists),
            album.and_then(|album| Some(album.page.as_ref()?.as_str())),
            album.map(|album| &album.name),
            song.duration.map(millis),
            song.cover.as_ref().map(to_json),
            to_json(&song.kind),
            song.explicit,
            song.counterpart.as_ref().map(VideoId::as_str),
        ))
        .map(drop)
}

pub(crate) fn song(row: &Row) -> rusqlite::Result<Song> {
    let album_page: Option<String> = row.get(3)?;
    let album: Option<String> = row.get(4)?;
    let duration: Option<u64> = row.get(5)?;
    let cover: Option<Cover> = optional_json(row, 6)?;
    let counterpart: Option<String> = row.get(9)?;
    Ok(Song {
        id: video_id(row, 0)?,
        title: row.get(1)?,
        artists: json(row, 2)?,
        album: album.map(|name| Named {
            name,
            page: album_page.as_deref().and_then(serenade_core::PageId::parse),
        }),
        duration: duration.map(Duration::from_millis),
        cover,
        kind: json(row, 7)?,
        explicit: row.get(8)?,
        playable: true,
        note: None,
        counterpart: counterpart.as_deref().and_then(VideoId::parse),
        marks: Marks::default(),
    })
}

fn video_id(row: &Row, column: usize) -> rusqlite::Result<VideoId> {
    let text: String = row.get(column)?;
    VideoId::parse(&text).ok_or_else(|| unreadable(column, "a wrong video id"))
}

pub(crate) fn to_json(value: &impl Serialize) -> String {
    serde_json::to_string(value).expect("these types always become JSON")
}

pub(crate) fn json<T: DeserializeOwned>(row: &Row, column: usize) -> rusqlite::Result<T> {
    let text: String = row.get(column)?;
    serde_json::from_str(&text).map_err(|error| unreadable(column, error))
}

pub(crate) fn optional_json<T: DeserializeOwned>(
    row: &Row,
    column: usize,
) -> rusqlite::Result<Option<T>> {
    let text: Option<String> = row.get(column)?;
    text.map(|text| serde_json::from_str(&text).map_err(|error| unreadable(column, error)))
        .transpose()
}

pub(crate) fn unreadable(
    column: usize,
    why: impl Into<Box<dyn std::error::Error + Send + Sync>>,
) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(column, Type::Text, why.into())
}

pub(crate) fn millis(duration: Duration) -> u64 {
    duration.as_millis().try_into().unwrap_or(u64::MAX >> 1)
}
