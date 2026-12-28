mod lrc;
mod lrclib;
mod word_file;

use std::{sync::Arc, time::Duration};

use serenade_core::{
    VideoId,
    catalogue::{Song, SongKind},
    lyrics::{Lyrics, LyricsText, Shift},
};
use serenade_innertube::{Tube, TubeError};
use serenade_net::NetError;
use serenade_store::{LyricsRecord, Store};

use self::lrclib::Lrclib;
pub use self::lrclib::LyricsMatch;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const TIMED_LASTS: Duration = Duration::from_secs(90 * 24 * 60 * 60);
const PLAIN_LASTS: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SongLyrics {
    pub lyrics: Option<Lyrics>,
    pub shift: Shift,
    pub is_chosen: bool,
}

pub struct LyricsFinder {
    tube: Arc<Tube>,
    lrclib: Lrclib,
    store: Store,
}

impl LyricsFinder {
    pub fn new(tube: Arc<Tube>, store: Store) -> Self {
        Self {
            lrclib: Lrclib::new(tube.net().clone()),
            tube,
            store,
        }
    }

    pub async fn find(
        &self,
        song: &Song,
        length: Option<Duration>,
        may_ask_lrclib: bool,
    ) -> Result<SongLyrics, TubeError> {
        if song.kind == SongKind::Episode {
            return Ok(SongLyrics::default());
        }
        let kept = self.store.lyrics(&song.id).await.ok().flatten();
        if let Some(kept) = &kept
            && is_still_good(kept, may_ask_lrclib)
        {
            return Ok(kept.clone().into());
        }
        let shift = kept.as_ref().map(|kept| kept.shift).unwrap_or_default();
        match self.look(song, length, may_ask_lrclib).await {
            Ok((lyrics, asked_lrclib)) => {
                self.store
                    .keep_lyrics(&song.id, lyrics.as_ref(), asked_lrclib);
                Ok(SongLyrics {
                    lyrics,
                    shift,
                    is_chosen: false,
                })
            }
            Err(error) => kept.map(SongLyrics::from).ok_or(error),
        }
    }

    async fn look(
        &self,
        song: &Song,
        length: Option<Duration>,
        may_ask_lrclib: bool,
    ) -> Result<(Option<Lyrics>, bool), TubeError> {
        let official = self.tube.lyrics(&song.id).await;
        let is_timed = |lyrics: &Lyrics| lyrics.text.is_timed();
        let has_times = matches!(&official, Ok(Some(lyrics)) if is_timed(lyrics));
        let length = song.duration.or(length).filter(|_| may_ask_lrclib);
        let Some(length) = length.filter(|_| !has_times) else {
            return Ok((official?, false));
        };
        match (official, self.lrclib.find(song, length).await) {
            (_, Ok(Some(other))) if is_timed(&other) => Ok((Some(other), true)),
            (Ok(official), Ok(other)) => Ok((official.or(other), true)),
            (Ok(Some(official)), Err(_)) => Ok((Some(official), false)),
            (Ok(None), Err(error)) => Err(error.into()),
            (Err(error), _) => Err(error),
        }
    }

    pub async fn search(&self, text: &str) -> Result<Vec<LyricsMatch>, NetError> {
        self.lrclib.search(text).await
    }

    pub fn choose(&self, song: &VideoId, lyrics: &Lyrics) {
        self.store.choose_lyrics(song, lyrics);
    }

    pub fn shift(&self, song: &VideoId, shift: Shift) {
        self.store.shift_lyrics(song, shift);
    }

    pub fn start_over(&self, song: &VideoId) {
        self.store.forget_lyrics(song);
    }
}

fn is_still_good(kept: &LyricsRecord, may_ask_lrclib: bool) -> bool {
    let lasts = match kept.lyrics.as_ref().map(|lyrics| &lyrics.text) {
        _ if kept.is_chosen => return true,
        Some(LyricsText::Timed(_)) => TIMED_LASTS,
        _ if may_ask_lrclib && !kept.asked_lrclib => return false,
        Some(_) => PLAIN_LASTS,
        None => DAY,
    };
    kept.age < lasts
}

impl From<LyricsRecord> for SongLyrics {
    fn from(kept: LyricsRecord) -> Self {
        Self {
            lyrics: kept.lyrics,
            shift: kept.shift,
            is_chosen: kept.is_chosen,
        }
    }
}
