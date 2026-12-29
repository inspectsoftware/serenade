use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use serenade_core::{
    account::AccountId,
    catalogue::Song,
    cuts::{Cuts, Part},
    provider::Tried,
    queue::EntryId,
    stream::{LoadId, Playable, WayId, Why},
};
use tokio::task::{AbortHandle, JoinHandle};

const LONGEST_STEP: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Waiting,
    Searching,
    Found,
    Loaded,
    Replacing(Why),
    Failed,
}

/// Whether hearing a song counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Play {
    #[default]
    NotStarted,
    Counting(Hearing),
    Over,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hearing {
    pub account: Option<AccountId>,
    pub since: Instant,
    pub heard: Duration,
    pub at: Duration,
    pub is_in_history: bool,
    pub is_reported: bool,
}

impl Hearing {
    pub fn starts(account: Option<AccountId>, at: Duration) -> Self {
        Self {
            account,
            since: Instant::now(),
            heard: Duration::ZERO,
            at,
            is_in_history: false,
            is_reported: false,
        }
    }

    pub fn goes_to(&mut self, at: Duration) {
        let step = at.saturating_sub(self.at);
        if step <= LONGEST_STEP {
            self.heard += step;
        }
        self.at = at;
    }
}

pub struct Slot {
    pub load: LoadId,
    pub entry: EntryId,
    pub song: Arc<Song>,
    pub start: Duration,
    pub stage: Stage,
    pub task: Option<Task>,
    pub playable: Option<Playable>,
    pub tried: Tried,
    pub skip: Vec<WayId>,
    pub offline_since: Option<Instant>,
    pub is_near_end: bool,
    pub is_over: bool,
    pub failed_successors: usize,
    pub play: Play,
    pub parts: Option<Arc<[Part]>>,
    pub asking_parts: Option<Task>,
    replaced_at: Vec<Instant>,
}

impl Slot {
    pub fn new(load: LoadId, entry: EntryId, song: Arc<Song>, start: Duration) -> Self {
        Self {
            load,
            entry,
            song,
            start,
            stage: Stage::Waiting,
            task: None,
            playable: None,
            tried: Tried::new(),
            skip: Vec::new(),
            offline_since: None,
            is_near_end: false,
            is_over: false,
            failed_successors: 0,
            play: Play::default(),
            parts: None,
            asking_parts: None,
            replaced_at: Vec::new(),
        }
    }

    pub fn is_in_engine(&self) -> bool {
        matches!(self.stage, Stage::Loaded | Stage::Replacing(_))
    }

    /// What is left out of this song, once it is known how long it is.
    pub fn cuts(&self, length: Option<Duration>) -> Cuts {
        let stream = self.playable.as_ref().and_then(Playable::stream);
        let length = stream.map(|stream| stream.duration).or(length);
        let parts = self.parts.as_deref().unwrap_or_default();
        length.map_or_else(Cuts::default, |length| Cuts::fitting(parts, length))
    }

    pub fn wait_at(&mut self, start: Duration) {
        self.stage = Stage::Waiting;
        self.task = None;
        self.start = start;
        self.offline_since = None;
    }

    pub fn replacements_within(&mut self, window: Duration, now: Instant) -> usize {
        self.replaced_at.retain(|at| now - *at < window);
        self.replaced_at.push(now);
        self.replaced_at.len()
    }
}

pub struct Task(AbortHandle);

impl From<JoinHandle<()>> for Task {
    fn from(task: JoinHandle<()>) -> Self {
        Self(task.abort_handle())
    }
}

impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}
