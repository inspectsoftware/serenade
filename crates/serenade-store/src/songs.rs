use std::{
    collections::HashMap,
    fs, io,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use rusqlite::Connection;
use serenade_core::{
    VideoId,
    catalogue::Song,
    stream::{FileId, Stream, StreamSource},
};

use crate::{
    Pin, SongFile, Store, StoreError,
    player::{
        SONG_COLUMNS, forget_unused_songs, json, millis, save_song, song, to_json, unreadable,
    },
    seal::{Seal, random},
    song_file::{About, pack, read_header, unpack},
};

const ENDING: &str = "oc";
const LARGEST_CACHED: u64 = 300 << 20;
const MEGABYTE: u64 = 1 << 20;
const FILES_TO_TRY: usize = 5;

#[derive(Clone)]
pub struct SongStore(Arc<Shelf>);

struct Shelf {
    folder: PathBuf,
    seal: Seal,
    store: Store,
    files: Mutex<HashMap<FileId, SongFile>>,
    limit: AtomicU64,
}

struct Row {
    id: FileId,
    about: About,
    slots: Vec<bool>,
    saved_for: Vec<Pin>,
    last_used: u64,
}

impl SongStore {
    pub fn open(
        folder: PathBuf,
        key: &[u8; 32],
        store: Store,
        limit_mb: u32,
    ) -> Result<Self, StoreError> {
        fs::create_dir_all(&folder)?;
        let songs = Self(Arc::new(Shelf {
            folder,
            seal: Seal::new(key),
            store,
            files: Mutex::default(),
            limit: AtomicU64::new(u64::from(limit_mb) * MEGABYTE),
        }));
        let rows = songs.0.store.ask_and_wait(|database| load_rows(database))?;
        songs.match_with_folder(rows)?;
        songs.make_room();
        Ok(songs)
    }

    pub fn find(&self, song: &VideoId) -> Vec<SongFile> {
        let files = self.files();
        let of_song = files.values().filter(|file| file.about().song.id == *song);
        of_song.cloned().collect()
    }

    pub fn file(&self, id: FileId) -> Option<SongFile> {
        self.files().get(&id).cloned()
    }

    /// Keeps a song that is played, if it is small enough and nobody listens in private.
    pub fn keep(&self, song: &Song, stream: &Stream) -> io::Result<Option<FileId>> {
        let StreamSource::File { length, .. } = stream.source else {
            return Ok(None);
        };
        if self.0.store.is_private() {
            return Ok(None);
        }
        if let Some(file) = self.known(song, stream.itag, length) {
            file.use_now();
            return Ok(Some(file.id()));
        }
        let limit = self.0.limit.load(Ordering::Relaxed);
        if length > LARGEST_CACHED.min(limit) {
            return Ok(None);
        }
        let file = self.create(song, stream, length)?;
        self.make_room();
        Ok(Some(file.id()))
    }

    /// Keeps a song until nothing needs it any more, whatever its size.
    pub fn save(
        &self,
        song: &Song,
        stream: &Stream,
        pins: Vec<Pin>,
    ) -> io::Result<Option<SongFile>> {
        let file = match stream.source {
            StreamSource::Hls(_) => None,
            StreamSource::Stored(id) => self.file(id),
            StreamSource::File { length, .. } => {
                let known = self.known(song, stream.itag, length);
                Some(known.map_or_else(|| self.create(song, stream, length), Ok)?)
            }
        };
        if let Some(file) = &file {
            file.save_for(pins)?;
        }
        Ok(file)
    }

    pub fn saved(&self) -> Vec<SongFile> {
        let files = self.files();
        let saved = files.values().filter(|file| file.is_saved());
        saved.cloned().collect()
    }

    /// Lets a song go that was saved. It stays as one that was played, while there is room and
    /// nobody listens in private.
    pub fn release(&self, file: SongFile) -> io::Result<()> {
        if self.0.store.is_private() {
            self.forget(file.id());
            return Ok(());
        }
        file.save_for(Vec::new())?;
        drop(file);
        self.make_room();
        Ok(())
    }

    fn known(&self, song: &Song, itag: u16, length: u64) -> Option<SongFile> {
        let mut files = self.find(&song.id).into_iter();
        files.find(|file| file.about().itag == itag && file.length() == length)
    }

    fn create(&self, song: &Song, stream: &Stream, length: u64) -> io::Result<SongFile> {
        let about = About {
            song: song.clone(),
            itag: stream.itag,
            codec: stream.codec,
            length,
            duration: stream.duration,
            loudness_db: stream.loudness_db,
        };
        let id = FileId(random());
        let (seal, store) = (self.0.seal.clone(), self.0.store.clone());
        let file = SongFile::create(id, self.path(id), seal, store, about)?;
        self.remember(&file, Vec::new());
        self.files().insert(id, file.clone());
        Ok(file)
    }

    pub fn forget(&self, id: FileId) {
        let Some(file) = self.files().remove(&id) else {
            return;
        };
        if let Err(error) = fs::remove_file(file.path()) {
            tracing::warn!(%error, "a kept song was not deleted");
        }
        self.0.store.tell("deleted song", move |database| {
            let change = "DELETE FROM files WHERE id = ?";
            database.execute(change, [id.to_string()])?;
            forget_unused_songs(database)
        });
    }

    pub fn set_limit(&self, limit_mb: u32) {
        let limit = u64::from(limit_mb) * MEGABYTE;
        self.0.limit.store(limit, Ordering::Relaxed);
        self.make_room();
    }

    pub fn cached_bytes(&self) -> u64 {
        let files = self.files();
        let cached = files.values().filter(|file| !file.is_saved());
        cached.map(SongFile::size).sum()
    }

    fn make_room(&self) {
        let limit = self.0.limit.load(Ordering::Relaxed);
        let mut used = self.cached_bytes();
        while used > limit {
            let files = self.files();
            let oldest = files
                .values()
                .filter(|file| !file.is_saved() && !file.is_in_use())
                .min_by_key(|file| file.last_used())
                .map(|file| (file.id(), file.size()));
            drop(files);
            let Some((id, size)) = oldest else {
                return;
            };
            self.forget(id);
            used -= size.min(used);
        }
    }

    fn match_with_folder(&self, rows: Vec<Row>) -> io::Result<()> {
        let mut on_disk: HashMap<FileId, PathBuf> = HashMap::new();
        for file in fs::read_dir(&self.0.folder)? {
            let path = file?.path();
            let name = path.file_stem().and_then(|name| name.to_str());
            let is_song = path.extension().is_some_and(|ending| ending == ENDING);
            if let (true, Some(id)) = (is_song, name.and_then(FileId::parse)) {
                on_disk.insert(id, path);
            }
        }
        let (seal, store) = (&self.0.seal, &self.0.store);
        if has_another_key(&on_disk, seal) {
            tracing::warn!("the kept songs belong to a key that is gone, they are deleted");
            for (_, path) in on_disk.drain() {
                fs::remove_file(path)?;
            }
        }
        let mut gone = Vec::new();
        for row in rows {
            let Some(path) = on_disk.remove(&row.id) else {
                gone.push(row.id.to_string());
                continue;
            };
            let file = SongFile::known(
                row.id,
                path,
                seal.clone(),
                store.clone(),
                row.about,
                row.slots,
                row.saved_for,
                row.last_used,
            );
            self.files().insert(row.id, file);
        }
        for (id, path) in on_disk {
            self.take_in(id, path)?;
        }
        store.tell("missing songs", move |database| {
            let mut delete = database.prepare("DELETE FROM files WHERE id = ?")?;
            gone.iter()
                .try_for_each(|id| delete.execute([id]).map(drop))
        });
        Ok(())
    }

    fn take_in(&self, id: FileId, path: PathBuf) -> io::Result<()> {
        let Some(header) = read_header(&path, id, &self.0.seal) else {
            tracing::warn!("a song file without a readable header is deleted");
            return fs::remove_file(path);
        };
        let slots = vec![true; header.about.slots()];
        let (seal, store) = (self.0.seal.clone(), self.0.store.clone());
        let pins = header.saved_for.clone();
        let file = SongFile::known(
            id,
            path,
            seal,
            store,
            header.about,
            slots,
            header.saved_for,
            0,
        );
        self.remember(&file, pins);
        for slot in 0..file.about().slots() {
            let _ = file.read(slot);
        }
        self.files().insert(id, file);
        Ok(())
    }

    fn remember(&self, file: &SongFile, pins: Vec<Pin>) {
        let (id, about) = (file.id().to_string(), file.about().clone());
        let used = file.last_used();
        let slots: Vec<_> = (0..about.slots()).map(|slot| file.has(slot)).collect();
        self.0.store.tell("kept song", move |database| {
            save_song(database, &about.song)?;
            let insert = "INSERT OR REPLACE INTO files
                (id, video_id, itag, codec, content_length, duration_ms, loudness_db, slots, last_used_at)
                VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)";
            database.execute(
                insert,
                (
                    &id,
                    about.song.id.as_str(),
                    about.itag,
                    to_json(&about.codec),
                    about.length,
                    millis(about.duration),
                    about.loudness_db.map(f64::from),
                    pack(&slots),
                    used,
                ),
            )?;
            save_pins(database, &id, &pins)
        });
    }

    fn path(&self, id: FileId) -> PathBuf {
        self.0.folder.join(format!("{id}.{ENDING}"))
    }

    fn files(&self) -> MutexGuard<'_, HashMap<FileId, SongFile>> {
        self.0.files.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn has_another_key(files: &HashMap<FileId, PathBuf>, seal: &Seal) -> bool {
    let mut some = files.iter().take(FILES_TO_TRY).peekable();
    some.peek().is_some() && some.all(|(id, path)| read_header(path, *id, seal).is_none())
}

pub(crate) fn save_pins(
    database: &mut Connection,
    file: &str,
    pins: &[Pin],
) -> rusqlite::Result<()> {
    let change = database.transaction()?;
    change.execute("DELETE FROM pin_files WHERE file_id = ?", [file])?;
    for pin in pins {
        let insert = "INSERT INTO pin_files (file_id, pin) VALUES (?, ?)";
        change.execute(insert, (file, to_json(pin)))?;
    }
    change.commit()
}

fn load_rows(database: &Connection) -> rusqlite::Result<Vec<Row>> {
    let mut pins: HashMap<String, Vec<Pin>> = HashMap::new();
    let mut statement = database.prepare("SELECT file_id, pin FROM pin_files")?;
    for pin in statement.query_map([], |row| Ok((row.get(0)?, json(row, 1)?)))? {
        let (file, pin) = pin?;
        pins.entry(file).or_default().push(pin);
    }
    let question = format!(
        "SELECT {SONG_COLUMNS}, id, itag, codec, content_length, files.duration_ms, loudness_db,
                slots, last_used_at
         FROM files JOIN songs USING (video_id)"
    );
    let mut statement = database.prepare(&question)?;
    let rows = statement.query_map([], |row| {
        let id: String = row.get("id")?;
        let codec = row.as_ref().column_index("codec")?;
        let slots: Vec<u8> = row.get("slots")?;
        Ok(Row {
            saved_for: pins.remove(&id).unwrap_or_default(),
            id: FileId::parse(&id).ok_or_else(|| unreadable(0, "a wrong file id"))?,
            about: About {
                song: song(row)?,
                itag: row.get("itag")?,
                codec: json(row, codec)?,
                length: row.get("content_length")?,
                duration: Duration::from_millis(row.get(codec + 2)?),
                loudness_db: row
                    .get::<_, Option<f64>>("loudness_db")?
                    .map(|loudness| loudness as f32),
            },
            slots: unpack(&slots),
            last_used: row.get("last_used_at")?,
        })
    })?;
    rows.collect()
}
