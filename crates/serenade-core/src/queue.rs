use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use serde::{Deserialize, Serialize};

use crate::{
    VideoId,
    catalogue::{Named, Song},
    provider::Reason,
};

const REMEMBERED: usize = 1_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EntryId(pub u64);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AddedBy {
    Listener,
    Radio,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: EntryId,
    pub song: Arc<Song>,
    pub origin: Option<Arc<Named>>,
    pub added_by: AddedBy,
    pub blocked: Option<Reason>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    SongEnded,
    SongEndedWithoutRepeat,
    Asked,
}

#[derive(Clone, Debug)]
pub struct Batch {
    pub songs: Vec<Song>,
    pub origin: Option<Named>,
    pub added_by: AddedBy,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Queue {
    entries: HashMap<EntryId, Entry>,
    order: Vec<EntryId>,
    shuffled: Option<Vec<EntryId>>,
    current: Option<EntryId>,
    heard: Vec<EntryId>,
    repeat: Repeat,
    last_id: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cleared(Queue);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SavedQueue {
    pub entries: Vec<Entry>,
    pub shuffled: Option<Vec<EntryId>>,
    pub current: Option<EntryId>,
    pub repeat: Repeat,
}

impl Queue {
    pub fn from_saved(saved: SavedQueue) -> Self {
        let order: Vec<_> = saved.entries.iter().map(|entry| entry.id).collect();
        let entries: HashMap<_, _> = saved
            .entries
            .into_iter()
            .map(|entry| (entry.id, entry))
            .collect();
        let mut queue = Self {
            last_id: order.iter().map(|id| id.0).max().unwrap_or(0),
            shuffled: saved
                .shuffled
                .filter(|shuffled| has_same_ids(shuffled, &order)),
            current: saved.current.filter(|id| entries.contains_key(id)),
            repeat: saved.repeat,
            entries,
            order,
            heard: Vec::new(),
        };
        queue.current = queue.current.or_else(|| queue.run().first().copied());
        queue
    }

    pub fn saved(&self) -> SavedQueue {
        SavedQueue {
            entries: self.in_order(&self.order).cloned().collect(),
            shuffled: self.shuffled.clone(),
            current: self.current,
            repeat: self.repeat,
        }
    }

    pub fn len(&self) -> usize {
        self.order.len()
    }

    pub fn is_empty(&self) -> bool {
        self.order.is_empty()
    }

    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.in_order(self.run())
    }

    pub fn entry(&self, id: EntryId) -> Option<&Entry> {
        self.entries.get(&id)
    }

    pub fn current(&self) -> Option<&Entry> {
        self.entry(self.current?)
    }

    pub fn repeat(&self) -> Repeat {
        self.repeat
    }

    pub fn set_repeat(&mut self, repeat: Repeat) {
        self.repeat = repeat;
    }

    pub fn is_shuffled(&self) -> bool {
        self.shuffled.is_some()
    }

    pub fn shuffle(&mut self, seed: u64) {
        let mut rest = self.order.clone();
        rest.retain(|id| Some(*id) != self.current);
        mix(&mut rest, seed);
        self.shuffled = Some(self.current.into_iter().chain(rest).collect());
    }

    pub fn unshuffle(&mut self) {
        self.shuffled = None;
    }

    pub fn replace(&mut self, batch: Batch, start: usize, seed: u64) {
        let was_shuffled = self.is_shuffled();
        self.entries.clear();
        self.heard.clear();
        self.shuffled = None;
        self.order = self.take_in(batch);
        self.current = self.order.get(start).or(self.order.first()).copied();
        if was_shuffled {
            self.shuffle(seed);
        }
    }

    pub fn add_next(&mut self, batch: Batch) {
        let ids = self.take_in(batch);
        let current = self.current;
        for run in self.runs() {
            let at = place_of(run, current).map_or(0, |at| at + 1);
            run.splice(at..at, ids.iter().copied());
        }
        self.start_at_first();
    }

    pub fn add_last(&mut self, batch: Batch) {
        let is_radio = batch.added_by == AddedBy::Radio;
        let ids = self.take_in(batch);
        let entries = &self.entries;
        for run in [&mut self.order].into_iter().chain(&mut self.shuffled) {
            let after_current = place_of(run, self.current).map_or(0, |at| at + 1);
            let is_similar = |id: &&EntryId| entries[*id].added_by == AddedBy::Radio;
            let similar = run.iter().rev().take_while(is_similar).count();
            let at = match is_radio {
                true => run.len(),
                false => after_current.max(run.len() - similar),
            };
            run.splice(at..at, ids.iter().copied());
        }
        self.start_at_first();
    }

    pub fn move_to(&mut self, id: EntryId, place: usize) {
        let run = self.shuffled.as_mut().unwrap_or(&mut self.order);
        if let Some(at) = place_of(run, Some(id)) {
            run.remove(at);
            run.insert(place.min(run.len()), id);
        }
    }

    pub fn remove(&mut self, ids: &[EntryId]) {
        let ids: HashSet<_> = ids.iter().collect();
        let goes = |id: &EntryId| ids.contains(id);
        if self.current.as_ref().is_some_and(goes) {
            let run = self.run();
            let at = place_of(run, self.current).unwrap_or(0);
            let after = run[at..].iter().find(|id| !goes(id));
            let before = run[..at].iter().rev().find(|id| !goes(id));
            self.current = after.or(before).copied();
        }
        for run in self.runs() {
            run.retain(|id| !goes(id));
        }
        self.heard.retain(|id| !goes(id));
        self.entries.retain(|id, _| !goes(id));
    }

    pub fn clear(&mut self) -> Cleared {
        let before = Cleared(self.clone());
        let current = self.current;
        for run in self.runs() {
            run.retain(|id| Some(*id) == current);
        }
        self.heard.clear();
        self.entries.retain(|id, _| Some(*id) == current);
        before
    }

    pub fn undo_clear(&mut self, Cleared(before): Cleared) {
        let added: Vec<_> = self
            .entries()
            .filter(|entry| !before.entries.contains_key(&entry.id))
            .cloned()
            .collect();
        let (current, repeat, last_id) = (self.current, self.repeat, self.last_id);
        *self = before;
        self.current = current;
        self.repeat = repeat;
        self.last_id = last_id;
        for run in self.runs() {
            run.extend(added.iter().map(|entry| entry.id));
        }
        self.entries
            .extend(added.into_iter().map(|entry| (entry.id, entry)));
        self.start_at_first();
    }

    /// The entry that comes up by itself, past the ones that cannot play or are unwanted.
    pub fn next(&self, step: Step, is_unwanted: impl Fn(&Song) -> bool) -> Option<EntryId> {
        if step == Step::SongEnded
            && self.repeat == Repeat::One
            && self.current().is_some_and(Entry::is_playable)
        {
            return self.current;
        }
        let run = self.run();
        let after = place_of(run, self.current).map_or(0, |at| at + 1);
        let from_the_start = if self.repeat == Repeat::All && step != Step::SongEndedWithoutRepeat {
            &run[..after]
        } else {
            &[]
        };
        run[after..]
            .iter()
            .chain(from_the_start)
            .copied()
            .find(|id| self.is_wanted(*id, &is_unwanted))
    }

    pub fn previous(&self) -> Option<EntryId> {
        let heard = self.heard.iter().rev().copied();
        let run = self.run();
        let before = place_of(run, self.current).unwrap_or(0);
        let above = run[..before].iter().rev().copied();
        heard.chain(above).find(|id| self.is_playable(*id))
    }

    pub fn go_to(&mut self, id: EntryId) {
        if !self.entries.contains_key(&id) || self.current == Some(id) {
            return;
        }
        if let Some(left) = self.current.replace(id) {
            if self.heard.len() == REMEMBERED {
                self.heard.remove(0);
            }
            self.heard.push(left);
        }
    }

    pub fn go_back(&mut self) -> Option<EntryId> {
        let id = self.previous()?;
        if let Some(at) = self.heard.iter().rposition(|heard| *heard == id) {
            self.heard.truncate(at);
        }
        self.current = Some(id);
        Some(id)
    }

    pub fn block(&mut self, song: &VideoId, reason: Option<Reason>) {
        for entry in self.entries.values_mut() {
            if entry.song.id == *song {
                entry.blocked = reason;
            }
        }
    }

    pub fn unblock_all(&mut self) {
        self.entries
            .values_mut()
            .for_each(|entry| entry.blocked = None);
    }

    pub fn songs_ahead(&self, is_unwanted: impl Fn(&Song) -> bool) -> usize {
        let run = self.run();
        let after = place_of(run, self.current).map_or(0, |at| at + 1);
        let ahead = run[after..].iter();
        ahead
            .filter(|id| self.is_wanted(**id, &is_unwanted))
            .count()
    }

    pub fn has_song(&self, song: &Song) -> bool {
        let mut entries = self.entries.values();
        entries.any(|entry| entry.song.is_same_as(song))
    }

    /// Puts another version of a song in its place.
    pub fn exchange(&mut self, id: EntryId, song: Arc<Song>) {
        if let Some(entry) = self.entries.get_mut(&id) {
            entry.song = song;
        }
    }

    fn take_in(&mut self, batch: Batch) -> Vec<EntryId> {
        let origin = batch.origin.map(Arc::new);
        let mut ids = Vec::with_capacity(batch.songs.len());
        for song in batch.songs {
            self.last_id += 1;
            let id = EntryId(self.last_id);
            let entry = Entry {
                id,
                blocked: (!song.playable).then_some(Reason::NotOffered),
                song: Arc::new(song),
                origin: origin.clone(),
                added_by: batch.added_by,
            };
            self.entries.insert(id, entry);
            ids.push(id);
        }
        ids
    }

    fn start_at_first(&mut self) {
        self.current = self.current.or_else(|| self.run().first().copied());
    }

    fn is_wanted(&self, id: EntryId, is_unwanted: impl Fn(&Song) -> bool) -> bool {
        let entry = self.entry(id);
        entry.is_some_and(|entry| entry.is_playable() && !is_unwanted(&entry.song))
    }

    fn is_playable(&self, id: EntryId) -> bool {
        self.entry(id).is_some_and(Entry::is_playable)
    }

    fn run(&self) -> &[EntryId] {
        self.shuffled.as_deref().unwrap_or(&self.order)
    }

    fn runs(&mut self) -> impl Iterator<Item = &mut Vec<EntryId>> {
        [&mut self.order].into_iter().chain(&mut self.shuffled)
    }

    fn in_order<'a>(&'a self, ids: &'a [EntryId]) -> impl Iterator<Item = &'a Entry> {
        ids.iter().filter_map(|id| self.entries.get(id))
    }
}

impl Entry {
    pub fn is_playable(&self) -> bool {
        self.blocked.is_none()
    }
}

fn place_of(run: &[EntryId], id: Option<EntryId>) -> Option<usize> {
    run.iter().position(|other| Some(*other) == id)
}

fn has_same_ids(one: &[EntryId], other: &[EntryId]) -> bool {
    let sorted = |ids: &[EntryId]| {
        let mut ids = ids.to_vec();
        ids.sort_unstable();
        ids
    };
    sorted(one) == sorted(other)
}

fn mix(ids: &mut [EntryId], seed: u64) {
    let mut state = seed;
    for last in (1..ids.len()).rev() {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut number = state;
        number = (number ^ (number >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        number = (number ^ (number >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        number ^= number >> 31;
        ids.swap(last, (number % (last as u64 + 1)) as usize);
    }
}
