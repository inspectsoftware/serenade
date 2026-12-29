use std::{
    collections::HashMap,
    fmt::Write as _,
    ops::Range,
    sync::Arc,
    time::{Duration, Instant},
};

use serde::Deserialize;
use serenade_core::{VideoId, cuts::Part};
use serenade_net::{Call, Net, NetError};
use sha2::{Digest, Sha256};
use tokio::sync::Mutex;
use url::Url;

use crate::user_agent;

const SERVICE: &str = "https://sponsor.ajay.app/api/skipSegments";
const WITHOUT_MUSIC: &str = "music_offtopic";
const SKIP: &str = "skip";
const SHOWN_OF_THE_HASH: usize = 5;
const LONGEST_WAIT: Duration = Duration::from_secs(5);
const REST_AFTER_TROUBLE: Duration = Duration::from_mins(1);
const LARGEST_ANSWER: usize = 4 << 20;
const MOST_REMEMBERED: usize = 2_000;
const NOT_FOUND: u16 = 404;

/// Asks SponsorBlock which parts of a video are not music, without telling it which video is
/// meant: it gets the start of a hash that many videos share.
pub struct SponsorBlock {
    net: Net,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    known: HashMap<VideoId, Arc<[Part]>>,
    rests_until: Option<Instant>,
}

#[derive(Deserialize)]
struct Video {
    #[serde(rename = "videoID")]
    id: String,
    segments: Vec<Segment>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Segment {
    category: String,
    action_type: String,
    segment: [f64; 2],
    #[serde(default)]
    video_duration: f64,
}

impl SponsorBlock {
    pub fn new(net: Net) -> Self {
        Self {
            net,
            state: Mutex::default(),
        }
    }

    pub async fn parts_without_music(&self, video: &VideoId) -> Result<Arc<[Part]>, NetError> {
        let mut state = self.state.lock().await;
        if let Some(parts) = state.known.get(video) {
            return Ok(parts.clone());
        }
        let now = Instant::now();
        if let Some(until) = state.rests_until.filter(|until| *until > now) {
            return Err(NetError::RateLimited {
                retry_after: Some(until - now),
            });
        }
        let answer = self.ask(video).await;
        state.rests_until = match &answer {
            Ok(_) => None,
            Err(NetError::RateLimited { retry_after }) => {
                Some(now + retry_after.unwrap_or(REST_AFTER_TROUBLE))
            }
            Err(_) => Some(now + REST_AFTER_TROUBLE),
        };
        let parts = answer?;
        if state.known.len() >= MOST_REMEMBERED {
            state.known.clear();
        }
        state.known.insert(video.clone(), parts.clone());
        Ok(parts)
    }

    async fn ask(&self, video: &VideoId) -> Result<Arc<[Part]>, NetError> {
        let url = format!("{SERVICE}/{}", start_of_hash(video));
        let asked = [
            ("service", "YouTube"),
            ("categories", &format!("[\"{WITHOUT_MUSIC}\"]")),
            ("actionTypes", &format!("[\"{SKIP}\"]")),
        ];
        let url = Url::parse_with_params(&url, asked).map_err(|_| NetError::Unreadable)?;
        let call = Call::get(url)
            .header("user-agent", &user_agent())?
            .timeout(LONGEST_WAIT)
            .at_most(LARGEST_ANSWER)
            .only_once();
        let answer = match self.net.send(call).await {
            Err(NetError::Status(NOT_FOUND)) => return Ok(Arc::default()),
            answer => answer?,
        };
        let videos: Vec<Video> =
            serde_json::from_slice(&answer.body).map_err(|_| NetError::Unreadable)?;
        let wanted = videos.into_iter().filter(|it| it.id == video.as_str());
        let segments = wanted.flat_map(|it| it.segments);
        Ok(segments.filter_map(Segment::into_part).collect())
    }
}

impl Segment {
    fn into_part(self) -> Option<Part> {
        let is_wanted = self.category == WITHOUT_MUSIC && self.action_type == SKIP;
        let [start, end] = self.segment.map(|at| Duration::try_from_secs_f64(at).ok());
        let length = Duration::try_from_secs_f64(self.video_duration).ok();
        let at: Range<Duration> = start?..end?;
        is_wanted.then_some(Part {
            at,
            video_length: length.filter(|length| !length.is_zero()),
        })
    }
}

fn start_of_hash(video: &VideoId) -> String {
    let hash = Sha256::digest(video.as_str());
    let mut text = hash.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    });
    text.truncate(SHOWN_OF_THE_HASH);
    text
}
