use std::fmt;

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use url::Url;

use crate::{Cookie, VideoId, stream::LoadId};

pub const PROTOCOL: u32 = 2;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToHelper {
    Hello(u32),
    /// Nothing that this helper shows is kept by the browser. Comes before any window.
    BePrivate,
    /// The player page of this helper runs signed in. Comes before any window.
    UseAccount {
        cookies: Vec<Cookie>,
        auth_user: u32,
        page_id: Option<String>,
    },
    SignIn {
        title: String,
    },
    Load {
        load: LoadId,
        song: VideoId,
        start_ms: u64,
        plays: bool,
        volume: u8,
        consent_title: String,
    },
    Play,
    Pause,
    Seek {
        to_ms: u64,
    },
    Volume(u8),
    Stop,
    OpenVideo {
        load: LoadId,
        video: VideoId,
        start_ms: u64,
        title: String,
    },
    PauseVideo,
    Quit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FromHelper {
    Hello(u32),
    MissingWebview,
    Player(PlayerNews),
    Consent(Consent),
    Video {
        load: LoadId,
        news: VideoNews,
    },
    OpenLink(Url),
    SignedIn {
        cookies: Vec<Cookie>,
    },
    /// The cookies of the account have changed in the player page.
    Cookies(Vec<Cookie>),
    SignInRefused,
    SignInClosed,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerNews {
    pub load: LoadId,
    pub report: PlayerReport,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayerReport {
    Sound {
        doing: Doing,
        at_ms: u64,
        length_ms: u64,
    },
    Ad {
        left_ms: u64,
    },
    PausedItself,
    Ended,
    Refused {
        status: String,
        reason: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Doing {
    Loading,
    Playing,
    Paused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Consent {
    Asked,
    Answered,
    Closed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoNews {
    Playing,
    Paused,
    Closed,
}

#[derive(Debug, PartialEq, Eq)]
pub struct UnknownMessage;

impl fmt::Display for UnknownMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the helper process sent or received an unknown message")
    }
}

impl std::error::Error for UnknownMessage {}

pub fn to_line(message: &impl Serialize) -> String {
    let mut line = serde_json::to_string(message).expect("helper messages are plain data");
    line.push('\n');
    line
}

pub fn from_line<T: DeserializeOwned>(line: &str) -> Result<T, UnknownMessage> {
    serde_json::from_str(line).map_err(|_| UnknownMessage)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Token;

    #[test]
    fn the_first_line_is_the_protocol_number() {
        assert_eq!(to_line(&ToHelper::Hello(PROTOCOL)), "{\"hello\":2}\n");
        assert_eq!(from_line("{\"hello\":2}"), Ok(FromHelper::Hello(2)));
    }

    #[test]
    fn messages_survive_the_way_through_the_pipe() {
        let message = FromHelper::SignedIn {
            cookies: vec![Cookie {
                name: "SAPISID".into(),
                value: Token::new("a/b\"c\n"),
                domain: ".youtube.com".into(),
                path: "/".into(),
            }],
        };
        let line = to_line(&message);
        assert_eq!(line.matches('\n').count(), 1);
        assert_eq!(from_line(&line), Ok(message));
        assert_eq!(from_line(&to_line(&ToHelper::Quit)), Ok(ToHelper::Quit));
    }

    #[test]
    fn a_broken_line_is_not_repeated_in_the_error() {
        let error = from_line::<FromHelper>("{\"signed_in\":{\"cookies\":\"planted-secret\"}}")
            .unwrap_err();
        assert!(!format!("{error} {error:?}").contains("planted-secret"));
    }
}
