use std::{
    cmp::Reverse,
    time::{Duration, Instant},
};

use serde::{Deserialize, de::DeserializeOwned};
use serenade_core::{
    brand,
    catalogue::Song,
    lyrics::{Lyrics, LyricsSource, LyricsText},
    names,
};
use serenade_net::{Call, Net, NetError};
use tokio::sync::Mutex;
use url::Url;

use super::{lrc, word_file};

const SERVICE: &str = "https://lrclib.net/api";
const BETWEEN_REQUESTS: Duration = Duration::from_millis(300);
const USUAL_REST: Duration = Duration::from_secs(60);
const LONGEST_WAIT: Duration = Duration::from_secs(2);
const LENGTHS_DIFFER_BY: Duration = Duration::from_secs(2);
const LARGEST_ANSWER: usize = 8 << 20;
const NOT_FOUND: u16 = 404;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LyricsMatch {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub length: Option<Duration>,
    pub lyrics: Lyrics,
}

pub struct Lrclib {
    net: Net,
    free_at: Mutex<Option<Instant>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    #[serde(default)]
    track_name: String,
    #[serde(default)]
    artist_name: String,
    album_name: Option<String>,
    duration: Option<f64>,
    #[serde(default)]
    instrumental: bool,
    #[serde(default)]
    has_word_sync: bool,
    plain_lyrics: Option<String>,
    synced_lyrics: Option<String>,
    lyricsfile: Option<String>,
}

impl Lrclib {
    pub fn new(net: Net) -> Self {
        Self {
            net,
            free_at: Mutex::default(),
        }
    }

    pub async fn find(&self, song: &Song, length: Duration) -> Result<Option<Lyrics>, NetError> {
        let Some(artist) = song.artists.first().map(|artist| artist.name.as_str()) else {
            return Ok(None);
        };
        let title = names::title(&song.title, artist);
        let seconds = length.as_secs_f64().round().to_string();
        let mut asked = vec![
            ("track_name", title.as_str()),
            ("artist_name", artist),
            ("duration", &seconds),
        ];
        if let Some(album) = &song.album {
            asked.push(("album_name", &album.name));
        }
        let exact = match self.ask::<Record>("get", &asked).await {
            Err(NetError::Status(NOT_FOUND)) => None,
            answer => answer?.into_match(),
        };
        let mut found: Vec<_> = exact.into_iter().collect();
        if !found.iter().any(|exact| exact.lyrics.text.is_timed()) {
            let asked = [("track_name", title.as_str()), ("artist_name", artist)];
            found.extend(self.matches(&asked).await?);
        }
        let fitting = found.into_iter().filter(|found| {
            let is_same_length = found
                .length
                .is_some_and(|other| other.abs_diff(length) <= LENGTHS_DIFFER_BY);
            is_same_length && names::are_alike(&found.title, &title)
        });
        let best = fitting.min_by_key(|found| {
            let text = &found.lyrics.text;
            let apart = found.length.map(|other| other.abs_diff(length));
            (Reverse((text.is_timed(), text.has_word_times())), apart)
        });
        Ok(best.map(|found| found.lyrics))
    }

    pub async fn search(&self, text: &str) -> Result<Vec<LyricsMatch>, NetError> {
        self.matches(&[("q", text)]).await
    }

    async fn matches(&self, asked: &[(&str, &str)]) -> Result<Vec<LyricsMatch>, NetError> {
        let records: Vec<Record> = self.ask("search", asked).await?;
        Ok(records.into_iter().filter_map(Record::into_match).collect())
    }

    async fn ask<T: DeserializeOwned>(
        &self,
        name: &str,
        asked: &[(&str, &str)],
    ) -> Result<T, NetError> {
        let url = Url::parse_with_params(&format!("{SERVICE}/{name}"), asked)
            .map_err(|_| NetError::Unreadable)?;
        let app = format!(
            "{}/{} ({})",
            brand::NAME,
            env!("CARGO_PKG_VERSION"),
            brand::REPOSITORY
        );
        let call = Call::get(url)
            .header("user-agent", &app)?
            .at_most(LARGEST_ANSWER)
            .only_once();
        let mut free_at = self.free_at.lock().await;
        let wait = free_at.map(|at| at.saturating_duration_since(Instant::now()));
        if let Some(wait) = wait.filter(|wait| *wait > LONGEST_WAIT) {
            return Err(NetError::RateLimited {
                retry_after: Some(wait),
            });
        }
        tokio::time::sleep(wait.unwrap_or_default()).await;
        let answer = self.net.send(call).await;
        let rest = match &answer {
            Err(NetError::RateLimited { retry_after }) => {
                retry_after.unwrap_or(USUAL_REST).mul_f32(1.3)
            }
            Err(NetError::Status(503)) => USUAL_REST,
            _ => BETWEEN_REQUESTS,
        };
        *free_at = Some(Instant::now() + rest);
        serde_json::from_slice(&answer?.body).map_err(|_| NetError::Unreadable)
    }
}

impl Record {
    fn into_match(self) -> Option<LyricsMatch> {
        let words = self.lyricsfile.filter(|_| self.has_word_sync);
        let text = if self.instrumental {
            Some(LyricsText::Instrumental)
        } else {
            words
                .and_then(|text| word_file::read(&text))
                .or_else(|| lrc::read(self.synced_lyrics.as_deref()?))
                .or_else(|| LyricsText::plain(self.plain_lyrics.as_deref()?))
        };
        let seconds = self.duration.filter(|seconds| *seconds > 0.0);
        Some(LyricsMatch {
            title: self.track_name,
            artist: self.artist_name,
            album: self.album_name.filter(|album| !album.is_empty()),
            length: seconds.and_then(|seconds| Duration::try_from_secs_f64(seconds).ok()),
            lyrics: Lyrics {
                source: LyricsSource::Lrclib,
                credit: None,
                text: text?,
            },
        })
    }
}
