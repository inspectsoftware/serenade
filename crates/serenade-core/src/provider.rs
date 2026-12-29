use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::{
    PlaylistId, VideoId,
    catalogue::{Continuation, Song, UpNext},
    rules::Rules,
    stream::{Playable, WayId, Why},
};

const SLOW_DOWN: Duration = Duration::from_mins(15);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Play,
    Save,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    Low,
    Normal,
    #[default]
    High,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum QualityChoice {
    #[default]
    Auto,
    High,
    Normal,
    Low,
}

impl QualityChoice {
    pub fn on(self, network: &Network) -> Quality {
        match self {
            Self::Auto if network.is_metered => Quality::Low,
            Self::Auto | Self::High => Quality::High,
            Self::Normal => Quality::Normal,
            Self::Low => Quality::Low,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct NetworkId(pub String);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Network {
    pub id: NetworkId,
    pub is_metered: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Want {
    pub quality: Quality,
    pub purpose: Purpose,
    pub network: NetworkId,
    pub may_be_recorded: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Reason {
    Gone,
    NotOffered,
    Age,
    Live,
    Private,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ResolveError {
    #[error("no connection")]
    Offline,
    #[error("the certificate of the server is not valid today")]
    Untrusted,
    #[error("this song cannot be played: {0:?}")]
    Unavailable(Reason),
    #[error("this song needs an account: {0:?}")]
    NeedsAccount(Reason),
    #[error("this song needs the account, which is not used while nothing is recorded")]
    AccountUnused,
    #[error("YouTube refused")]
    Refused,
    #[error("YouTube's answer has changed: {0}")]
    Changed(String),
    #[error("no answer in time")]
    TimedOut,
    #[error("YouTube asked to slow down")]
    RateLimited { retry_after: Duration },
    #[error("too many songs in a short time")]
    TooManySongs { retry_in: Duration },
    #[error("the best way to save this song is not ready yet")]
    NotYet,
}

impl ResolveError {
    /// What YouTube means when it refuses a song, from an English `playabilityStatus`.
    pub fn refusal(status: &str, reason: &str) -> Self {
        let text = reason.to_lowercase();
        let says = |words: &[&str]| words.iter().any(|word| text.contains(word));
        if says(&["not a bot"]) {
            Self::Refused
        } else if says(&["try again later"]) {
            Self::RateLimited {
                retry_after: SLOW_DOWN,
            }
        } else if says(&["your age", "age-restricted", "age restricted"]) {
            Self::NeedsAccount(Reason::Age)
        } else if status == "LOGIN_REQUIRED" {
            Self::NeedsAccount(Reason::Private)
        } else if status == "LIVE_STREAM_OFFLINE" || says(&["live stream", "live event"]) {
            Self::Unavailable(Reason::Live)
        } else if says(&["not available", "in your country", "private"]) {
            Self::Unavailable(Reason::NotOffered)
        } else if says(&[
            "unavailable",
            "no longer available",
            "removed",
            "terminated",
        ]) {
            Self::Unavailable(Reason::Gone)
        } else {
            Self::Changed(format!("{status}: {reason}"))
        }
    }
}

pub type Tried = Vec<(WayId, ResolveError)>;

#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    pub playable: Playable,
    pub tried: Tried,
    pub ask_feed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failed {
    pub error: ResolveError,
    pub tried: Tried,
    pub ask_feed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    SameWay,
    NextWay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Advice {
    pub next: Next,
    pub ask_feed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SimilarTo {
    Song(VideoId),
    List(PlaylistId),
    More(Continuation),
}

pub trait StreamProvider: Send + Sync + 'static {
    fn resolve(
        &self,
        song: &Song,
        want: &Want,
        skip: &[WayId],
    ) -> impl Future<Output = Result<Resolved, Failed>> + Send;

    /// The song of this music video as it is on an album.
    fn album_version(
        &self,
        video: &Song,
    ) -> impl Future<Output = Result<Option<Song>, ResolveError>> + Send;

    fn similar(&self, to: &SimilarTo) -> impl Future<Output = Result<UpNext, ResolveError>> + Send;

    fn report(&self, song: &VideoId, way: &WayId, why: Why) -> Advice;

    fn pause_before_next(&self) -> Duration;

    fn use_rules(&self, rules: Rules);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_known_refusal_gets_its_meaning() {
        use ResolveError::{Changed, NeedsAccount, RateLimited, Refused, Unavailable};
        for (status, reason, meaning) in [
            (
                "LOGIN_REQUIRED",
                "Sign in to confirm you’re not a bot",
                Refused,
            ),
            (
                "LOGIN_REQUIRED",
                "Sign in to confirm your age",
                NeedsAccount(Reason::Age),
            ),
            (
                "LOGIN_REQUIRED",
                "Please sign in",
                NeedsAccount(Reason::Private),
            ),
            (
                "ERROR",
                "This video is unavailable",
                Unavailable(Reason::Gone),
            ),
            ("ERROR", "Video unavailable", Unavailable(Reason::Gone)),
            (
                "UNPLAYABLE",
                "This video is not available",
                Unavailable(Reason::NotOffered),
            ),
            (
                "UNPLAYABLE",
                "This live stream recording is not available.",
                Unavailable(Reason::Live),
            ),
            ("LIVE_STREAM_OFFLINE", "", Unavailable(Reason::Live)),
            (
                "UNPLAYABLE",
                "This content isn't available, try again later.",
                RateLimited {
                    retry_after: SLOW_DOWN,
                },
            ),
            (
                "UNPLAYABLE",
                "Dance first",
                Changed("UNPLAYABLE: Dance first".into()),
            ),
        ] {
            assert_eq!(ResolveError::refusal(status, reason), meaning, "{reason}");
        }
    }

    #[test]
    fn auto_saves_data_only_on_a_metered_network() {
        let metered = Network {
            is_metered: true,
            ..Network::default()
        };
        let free = Network::default();
        assert_eq!(QualityChoice::Auto.on(&metered), Quality::Low);
        assert_eq!(QualityChoice::Auto.on(&free), Quality::High);
        assert_eq!(QualityChoice::High.on(&metered), Quality::High);
    }
}
