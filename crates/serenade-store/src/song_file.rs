use std::{
    fmt,
    fs::{File, OpenOptions},
    io,
    os::windows::fs::FileExt,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use bytes::Bytes;
use serde::{Deserialize, Serialize};
use serenade_core::{
    catalogue::Song,
    stream::{Codec, FileId, Stream, StreamSource, WayId},
};

use crate::{
    Pin, Store,
    seal::{Broken, OVERHEAD, Seal},
    store::unix_now,
};

pub const SLOT: u64 = 1 << 20;
const HEADER: usize = 16 << 10;
const HEADERS: u64 = 2;
const MOST_PINS: usize = 50;
const FORMAT: &[u8] = b"serenade song 1";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct About {
    pub song: Song,
    pub itag: u16,
    pub codec: Codec,
    pub length: u64,
    pub duration: Duration,
    pub loudness_db: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Header {
    turn: u64,
    pub about: About,
    pub saved_for: Vec<Pin>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("this part of the song is missing or damaged")]
pub struct Lost;

#[derive(Clone)]
pub struct SongFile(Arc<Kept>);

struct Kept {
    id: FileId,
    path: PathBuf,
    seal: Seal,
    store: Store,
    about: About,
    state: Mutex<State>,
    last_used: AtomicU64,
}

struct State {
    slots: Vec<bool>,
    saved_for: Vec<Pin>,
    turn: u64,
}

impl PartialEq for SongFile {
    fn eq(&self, other: &Self) -> bool {
        self.id() == other.id()
    }
}

impl Eq for SongFile {}

impl fmt::Debug for SongFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("SongFile").field(&self.id()).finish()
    }
}

impl About {
    pub fn slots(&self) -> usize {
        self.length.div_ceil(SLOT) as usize
    }
}

impl SongFile {
    pub fn create(
        id: FileId,
        path: PathBuf,
        seal: Seal,
        store: Store,
        about: About,
    ) -> io::Result<Self> {
        let slots = vec![false; about.slots()];
        let file = Self::known(id, path, seal, store, about, slots, Vec::new(), unix_now());
        File::create_new(&file.0.path)?;
        file.write_header(&mut file.state())?;
        Ok(file)
    }

    #[expect(clippy::too_many_arguments, reason = "one row of the database")]
    pub fn known(
        id: FileId,
        path: PathBuf,
        seal: Seal,
        store: Store,
        about: About,
        mut slots: Vec<bool>,
        saved_for: Vec<Pin>,
        last_used: u64,
    ) -> Self {
        slots.resize(about.slots(), false);
        Self(Arc::new(Kept {
            id,
            path,
            seal,
            store,
            about,
            state: Mutex::new(State {
                slots,
                saved_for,
                turn: 0,
            }),
            last_used: AtomicU64::new(last_used),
        }))
    }

    pub fn id(&self) -> FileId {
        self.0.id
    }

    pub fn about(&self) -> &About {
        &self.0.about
    }

    pub fn length(&self) -> u64 {
        self.0.about.length
    }

    pub fn has(&self, slot: usize) -> bool {
        self.state().slots.get(slot) == Some(&true)
    }

    pub fn is_complete(&self) -> bool {
        self.state().slots.iter().all(|is_here| *is_here)
    }

    pub fn is_saved(&self) -> bool {
        !self.state().saved_for.is_empty()
    }

    pub fn saved_for(&self) -> Vec<Pin> {
        self.state().saved_for.clone()
    }

    pub fn missing_slot(&self) -> Option<usize> {
        self.state().slots.iter().position(|is_here| !is_here)
    }

    pub fn part_here(&self) -> f32 {
        let state = self.state();
        let here = state.slots.iter().filter(|is_here| **is_here).count();
        here as f32 / state.slots.len().max(1) as f32
    }

    pub fn stream(&self) -> Stream {
        let about = self.about();
        Stream {
            way: WayId::Store,
            itag: about.itag,
            codec: about.codec,
            source: StreamSource::Stored(self.id()),
            duration: about.duration,
            loudness_db: about.loudness_db,
            expires_at: None,
            keep_in: None,
        }
    }

    pub fn read(&self, slot: usize) -> Result<Bytes, Lost> {
        if !self.has(slot) {
            return Err(Lost);
        }
        let length = self.slot_length(slot);
        let closed = read_at(&self.0.path, offset(slot), length + OVERHEAD);
        let plain = closed
            .map_err(|_| Broken)
            .and_then(|closed| self.0.seal.open(&closed, &self.place(slot)));
        plain.map(Bytes::from).map_err(|Broken| {
            tracing::warn!(slot, "a part of a kept song is damaged");
            self.mark(slot, false);
            Lost
        })
    }

    pub fn write(&self, slot: usize, parts: &[Bytes]) -> io::Result<()> {
        let plain = parts.concat();
        if plain.len() != self.slot_length(slot) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let closed = self.0.seal.close(&plain, &self.place(slot));
        write_at(&self.0.path, offset(slot), &closed)?;
        self.mark(slot, true);
        Ok(())
    }

    pub fn lose_everything(&self) {
        for slot in 0..self.about().slots() {
            self.mark(slot, false);
        }
    }

    pub fn save_for(&self, mut pins: Vec<Pin>) -> io::Result<()> {
        pins.truncate(MOST_PINS);
        let mut state = self.state();
        if state.saved_for == pins {
            return Ok(());
        }
        let before = std::mem::replace(&mut state.saved_for, pins);
        if let Err(error) = self.write_header(&mut state) {
            state.saved_for = before;
            return Err(error);
        }
        let (id, pins) = (self.id().to_string(), state.saved_for.clone());
        drop(state);
        self.0.store.tell("saved song", move |database| {
            crate::songs::save_pins(database, &id, &pins)
        });
        Ok(())
    }

    pub fn use_now(&self) {
        if self.0.store.is_private() {
            return;
        }
        let now = unix_now();
        self.0.last_used.store(now, Ordering::Relaxed);
        let id = self.id().to_string();
        self.0.store.tell("last use", move |database| {
            let change = "UPDATE files SET last_used_at = ? WHERE id = ?";
            database.execute(change, (now, id)).map(drop)
        });
    }

    pub fn last_used(&self) -> u64 {
        self.0.last_used.load(Ordering::Relaxed)
    }

    pub fn is_in_use(&self) -> bool {
        Arc::strong_count(&self.0) > 1
    }

    pub fn size(&self) -> u64 {
        let state = self.state();
        let here = (0..).zip(&state.slots).filter(|(_, is_here)| **is_here);
        here.map(|(slot, _)| self.slot_length(slot) as u64).sum()
    }

    pub fn path(&self) -> &Path {
        &self.0.path
    }

    fn mark(&self, slot: usize, is_here: bool) {
        let mut state = self.state();
        if let Some(mark) = state.slots.get_mut(slot) {
            *mark = is_here;
        }
        let (id, slots) = (self.id().to_string(), pack(&state.slots));
        drop(state);
        self.0.store.tell("song parts", move |database| {
            let change = "UPDATE files SET slots = ? WHERE id = ?";
            database.execute(change, (slots, id)).map(drop)
        });
    }

    fn write_header(&self, state: &mut State) -> io::Result<()> {
        let id = self.id();
        let known = read_header(&self.0.path, id, &self.0.seal);
        state.turn = known.map_or(0, |header| header.turn) + 1;
        let header = Header {
            turn: state.turn,
            about: self.0.about.clone(),
            saved_for: state.saved_for.clone(),
        };
        let mut plain = serde_json::to_vec(&header)?;
        if plain.len() > HEADER - OVERHEAD {
            return Err(io::Error::other("the song is saved for too many lists"));
        }
        plain.resize(HEADER - OVERHEAD, b' ');
        let copy = state.turn % HEADERS;
        let closed = self.0.seal.close(&plain, &header_place(id, copy));
        write_at(&self.0.path, copy * HEADER as u64, &closed)
    }

    fn slot_length(&self, slot: usize) -> usize {
        let start = slot as u64 * SLOT;
        self.length().saturating_sub(start).min(SLOT) as usize
    }

    fn place(&self, slot: usize) -> Vec<u8> {
        let number = (slot as u64).to_le_bytes();
        [FORMAT, b" slot ", &self.id().0, &number].concat()
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub fn read_header(path: &Path, id: FileId, seal: &Seal) -> Option<Header> {
    let copy = |copy: u64| -> Option<Header> {
        let closed = read_at(path, copy * HEADER as u64, HEADER).ok()?;
        let plain = seal.open(&closed, &header_place(id, copy)).ok()?;
        serde_json::from_slice(&plain).ok()
    };
    (0..HEADERS).filter_map(copy).max_by_key(|it| it.turn)
}

pub fn pack(slots: &[bool]) -> Vec<u8> {
    let bits = |part: &[bool]| (0..).zip(part).map(|(bit, on)| u8::from(*on) << bit).sum();
    slots.chunks(8).map(bits).collect()
}

pub fn unpack(packed: &[u8]) -> Vec<bool> {
    let bits = |byte: &u8| (0..8).map(|bit| byte >> bit & 1 == 1).collect::<Vec<_>>();
    packed.iter().flat_map(bits).collect()
}

fn header_place(id: FileId, copy: u64) -> Vec<u8> {
    [FORMAT, b" header ", &id.0, &copy.to_le_bytes()].concat()
}

fn offset(slot: usize) -> u64 {
    HEADERS * HEADER as u64 + slot as u64 * (SLOT + OVERHEAD as u64)
}

fn read_at(path: &Path, mut offset: u64, length: usize) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    let mut bytes = vec![0; length];
    let mut rest = &mut bytes[..];
    while !rest.is_empty() {
        let count = file.seek_read(rest, offset)?;
        if count == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        offset += count as u64;
        rest = &mut rest[count..];
    }
    Ok(bytes)
}

fn write_at(path: &Path, mut offset: u64, bytes: &[u8]) -> io::Result<()> {
    let file = OpenOptions::new().write(true).open(path)?;
    let mut rest = bytes;
    while !rest.is_empty() {
        let count = file.seek_write(rest, offset)?;
        offset += count as u64;
        rest = &rest[count..];
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_survive_packing() {
        for count in [0, 1, 7, 8, 9, 300] {
            let slots: Vec<_> = (0..count).map(|slot| slot % 3 == 0).collect();
            let mut unpacked = unpack(&pack(&slots));
            unpacked.truncate(count);
            assert_eq!(unpacked, slots);
        }
    }
}
