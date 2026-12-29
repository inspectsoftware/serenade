use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use crate::{
    Volume,
    catalogue::{Cover, Song},
};

/// What plays, for Discord and for programs on this computer that ask.
#[derive(Clone, Debug, PartialEq)]
pub struct Broadcast {
    /// Nothing in private mode, like the next songs, the cover and the portrait.
    pub song: Option<Arc<Song>>,
    pub length: Option<Duration>,
    pub place: Place,
    pub is_playing: bool,
    pub is_private: bool,
    pub is_liked: bool,
    pub is_muted: bool,
    pub volume: Volume,
    pub next: Vec<Arc<Song>>,
    /// A PNG file.
    pub cover: Option<Arc<Vec<u8>>>,
    pub portrait: Option<Portrait>,
    pub colours: Colours,
}

/// Where a song was at a moment, from which every other moment follows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub at: Duration,
    pub when: Instant,
    /// Zero while the song rests.
    pub rate: f64,
}

/// An artist of the song and the picture of their page.
#[derive(Clone, Debug, PartialEq)]
pub struct Portrait {
    pub name: String,
    pub picture: Cover,
}

/// The colours of the window, as `#rrggbb`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Colours {
    pub background: String,
    pub text: String,
    pub accent: String,
}

impl Place {
    pub fn on(self, moment: Instant) -> Duration {
        let passed = moment.saturating_duration_since(self.when);
        self.at + passed.mul_f64(self.rate.max(0.0))
    }
}

impl Default for Broadcast {
    fn default() -> Self {
        Self {
            song: None,
            length: None,
            place: Place {
                at: Duration::ZERO,
                when: Instant::now(),
                rate: 0.0,
            },
            is_playing: false,
            is_private: false,
            is_liked: false,
            is_muted: false,
            volume: Volume::default(),
            next: Vec::new(),
            cover: None,
            portrait: None,
            colours: Colours::default(),
        }
    }
}
