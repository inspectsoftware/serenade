use std::{sync::Arc, time::Duration};

use serenade_core::{
    VideoId,
    catalogue::Song,
    lyrics::{Lyrics, Shift},
};
use serenade_innertube::TubeError;
use serenade_services::{LyricsFinder, LyricsMatch, SongLyrics};
use tokio::runtime::Handle;

use crate::catalogue::{Answer, answer_on};

pub trait Songbook {
    fn find(
        &self,
        song: &Song,
        length: Option<Duration>,
        may_ask_lrclib: bool,
    ) -> Answer<SongLyrics>;
    fn search(&self, text: &str) -> Answer<Vec<LyricsMatch>>;
    fn choose(&self, song: &VideoId, lyrics: &Lyrics);
    fn shift(&self, song: &VideoId, shift: Shift);
    fn start_over(&self, song: &VideoId);
}

pub struct OnlineSongbook {
    runtime: Handle,
    finder: Arc<LyricsFinder>,
}

impl OnlineSongbook {
    pub fn new(runtime: Handle, finder: LyricsFinder) -> Self {
        Self {
            runtime,
            finder: Arc::new(finder),
        }
    }
}

impl Songbook for OnlineSongbook {
    fn find(
        &self,
        song: &Song,
        length: Option<Duration>,
        may_ask_lrclib: bool,
    ) -> Answer<SongLyrics> {
        let (finder, song) = (self.finder.clone(), song.clone());
        answer_on(&self.runtime, async move {
            finder.find(&song, length, may_ask_lrclib).await
        })
    }

    fn search(&self, text: &str) -> Answer<Vec<LyricsMatch>> {
        let (finder, text) = (self.finder.clone(), text.to_owned());
        answer_on(&self.runtime, async move {
            finder.search(&text).await.map_err(TubeError::Net)
        })
    }

    fn choose(&self, song: &VideoId, lyrics: &Lyrics) {
        self.finder.choose(song, lyrics);
    }

    fn shift(&self, song: &VideoId, shift: Shift) {
        self.finder.shift(song, shift);
    }

    fn start_over(&self, song: &VideoId) {
        self.finder.start_over(song);
    }
}
