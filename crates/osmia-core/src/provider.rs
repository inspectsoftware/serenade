use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::{
    PlaylistId, VideoId,
    catalogue::{Continuation, Song, UpNext},
    rules::Rules,
    stream::{Stream, WayId, Why},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Play,
    Save,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Quality {
    Low,
    Normal,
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Reason {
    Gone,
    NotOffered,
    Age,
    Live,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ResolveError {
    #[error("no connection")]
    Offline,
    #[error("this song cannot be played: {0:?}")]
    Unavailable(Reason),
    #[error("this song needs an account: {0:?}")]
    NeedsAccount(Reason),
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
}

pub type Tried = Vec<(WayId, ResolveError)>;

#[derive(Clone, Debug, PartialEq)]
pub struct Resolved {
    pub stream: Stream,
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

    fn similar(&self, to: &SimilarTo) -> impl Future<Output = Result<UpNext, ResolveError>> + Send;

    fn report(&self, song: &VideoId, way: &WayId, why: Why) -> Advice;

    fn pause_before_next(&self) -> Duration;

    fn use_rules(&self, rules: Rules);
}

#[cfg(test)]
mod tests {
    use super::*;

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
