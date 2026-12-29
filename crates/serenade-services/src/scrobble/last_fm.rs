use std::{collections::BTreeMap, fmt::Write as _};

use md5::{Digest, Md5};
use serde::Deserialize;
use serenade_core::{
    Token,
    listen::{ListenService, Track},
};
use serenade_net::{Call, Net, NetError};
use url::Url;

use super::website::{Listen, Refusal, Website};
use crate::user_agent;

const SERVICE: &str = "https://ws.audioscrobbler.com/2.0/";
const PERMISSION: &str = "https://www.last.fm/api/auth/";

const SOMETHING_WENT_WRONG: u32 = 8;
const SESSION_IS_OVER: u32 = 9;
const WRONG_KEY: u32 = 10;
const OFFLINE: u32 = 11;
const WRONG_SIGNATURE: u32 = 13;
const NOT_ALLOWED_YET: u32 = 14;
const BUSY: u32 = 16;
const KEY_IS_SUSPENDED: u32 = 26;
const TOO_MANY: u32 = 29;

/// What names this app to Last.fm. A build without it does not offer Last.fm.
#[derive(Clone, Debug)]
pub struct LastFmKeys {
    pub key: String,
    pub secret: Token,
}

pub struct LastFm {
    net: Net,
    keys: LastFmKeys,
}

/// Something that becomes a sign-in as soon as the listener allows it in the browser.
pub struct Request {
    token: Token,
    pub page: Url,
}

#[derive(Debug, Deserialize)]
pub struct Session {
    pub name: String,
    pub key: String,
}

#[derive(Debug, thiserror::Error)]
pub enum AskError {
    #[error("{0}")]
    Net(#[from] NetError),
    #[error("Last.fm answered with error {0}")]
    Refused(u32),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Answer<T> {
    Error { error: u32 },
    Good(T),
}

#[derive(Deserialize)]
struct WithToken {
    token: String,
}

#[derive(Deserialize)]
struct WithSession {
    session: Session,
}

type Fields = BTreeMap<String, String>;

impl LastFmKeys {
    pub fn built_in() -> Option<Self> {
        let key = option_env!("SERENADE_LASTFM_KEY").filter(|key| !key.is_empty())?;
        let secret = option_env!("SERENADE_LASTFM_SECRET").filter(|key| !key.is_empty())?;
        Some(Self {
            key: key.to_owned(),
            secret: Token::new(secret),
        })
    }
}

impl LastFm {
    pub fn new(net: Net, keys: LastFmKeys) -> Self {
        Self { net, keys }
    }

    pub async fn ask_permission(&self) -> Result<Request, AskError> {
        let WithToken { token } = self.read("auth.getToken", Fields::new()).await?;
        let asked = [("api_key", self.keys.key.as_str()), ("token", &token)];
        let page = Url::parse_with_params(PERMISSION, asked).map_err(|_| NetError::Unreadable)?;
        Ok(Request {
            token: Token::new(&token),
            page,
        })
    }

    /// Nothing as long as the listener has not answered in the browser.
    pub async fn session(&self, request: &Request) -> Result<Option<Session>, AskError> {
        let token = request.token.expose().to_owned();
        let fields = Fields::from([("token".to_owned(), token)]);
        match self.read("auth.getSession", fields).await {
            Ok(WithSession { session }) => Ok(Some(session)),
            Err(AskError::Refused(NOT_ALLOWED_YET)) => Ok(None),
            Err(error) => Err(error),
        }
    }

    async fn read<T: for<'de> Deserialize<'de>>(
        &self,
        method: &str,
        fields: Fields,
    ) -> Result<T, AskError> {
        let fields = self.signed(method, fields);
        let url = Url::parse_with_params(SERVICE, &fields).map_err(|_| NetError::Unreadable)?;
        self.send(Call::get(url)).await
    }

    async fn write(&self, method: &str, key: &str, mut fields: Fields) -> Result<(), Refusal> {
        fields.insert("sk".to_owned(), key.to_owned());
        let fields = self.signed(method, fields);
        let fields = fields
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str()));
        let url = Url::parse(SERVICE).map_err(|_| Refusal::NotWanted)?;
        let answer: Result<serde_json::Value, _> = self.send(Call::post_form(url, fields)).await;
        answer.map(drop).map_err(Refusal::from)
    }

    async fn send<T: for<'de> Deserialize<'de>>(&self, call: Call) -> Result<T, AskError> {
        let call = call
            .header("user-agent", &user_agent())?
            .with_refusals()
            .only_once();
        let answer = self.net.send(call).await?;
        match serde_json::from_slice(&answer.body) {
            Ok(Answer::Good(good)) => Ok(good),
            Ok(Answer::Error { error }) => Err(AskError::Refused(error)),
            Err(_) => Err(NetError::Unreadable.into()),
        }
    }

    fn signed(&self, method: &str, mut fields: Fields) -> Fields {
        fields.insert("method".to_owned(), method.to_owned());
        fields.insert("api_key".to_owned(), self.keys.key.clone());
        let mut text = fields
            .iter()
            .fold(String::new(), |mut text, (name, value)| {
                text.push_str(name);
                text.push_str(value);
                text
            });
        text.push_str(self.keys.secret.expose());
        let signature = Md5::digest(text);
        let signature = signature.iter().fold(String::new(), |mut text, byte| {
            let _ = write!(text, "{byte:02x}");
            text
        });
        fields.insert("api_sig".to_owned(), signature);
        fields.insert("format".to_owned(), "json".to_owned());
        fields
    }
}

impl From<AskError> for Refusal {
    fn from(error: AskError) -> Self {
        match error {
            AskError::Net(error) => error.into(),
            AskError::Refused(SESSION_IS_OVER) => Self::Ended,
            AskError::Refused(
                SOMETHING_WENT_WRONG | OFFLINE | BUSY | TOO_MANY | WRONG_KEY | WRONG_SIGNATURE
                | KEY_IS_SUSPENDED,
            ) => Self::Later(None),
            AskError::Refused(_) => Self::NotWanted,
        }
    }
}

impl Website for LastFm {
    const SERVICE: ListenService = ListenService::LastFm;
    const MOST_AT_ONCE: usize = 50;

    async fn tell_playing(&self, key: &str, track: &Track) -> Result<(), Refusal> {
        self.write("track.updateNowPlaying", key, describe(track, ""))
            .await
    }

    async fn add(&self, key: &str, listens: &[Listen<'_>]) -> Result<(), Refusal> {
        let mut fields = Fields::new();
        for (place, listen) in listens.iter().enumerate() {
            fields.extend(describe(listen.track, &format!("[{place}]")));
            fields.insert(format!("timestamp[{place}]"), listen.started_at.to_string());
        }
        self.write("track.scrobble", key, fields).await
    }

    async fn love(&self, key: &str, track: &Track, is_loved: bool) -> Result<(), Refusal> {
        let method = if is_loved {
            "track.love"
        } else {
            "track.unlove"
        };
        let mut fields = describe(track, "");
        fields.retain(|name, _| matches!(name.as_str(), "artist" | "track"));
        self.write(method, key, fields).await
    }
}

fn describe(track: &Track, place: &str) -> Fields {
    let length = track.length.map(|length| length.as_secs().to_string());
    let known = [
        ("artist", track.artists.first().cloned()),
        ("track", Some(track.title.clone())),
        ("album", track.album.clone()),
        ("duration", length),
    ];
    known
        .into_iter()
        .filter_map(|(name, value)| Some((format!("{name}{place}"), value?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_are_signed_in_the_order_of_their_names() {
        let keys = LastFmKeys {
            key: "key".into(),
            secret: Token::new("mysecret"),
        };
        let last_fm = LastFm::new(Net::new().unwrap(), keys);
        let fields = Fields::from([
            ("artist[1]".to_owned(), "b".to_owned()),
            ("artist[10]".to_owned(), "a".to_owned()),
        ]);
        let signed = last_fm.signed("track.scrobble", fields);
        let expected = "api_keykeyartist[10]aartist[1]bmethodtrack.scrobblemysecret";
        let expected = Md5::digest(expected);
        let expected: String = expected.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(signed["api_sig"], expected);
        assert_eq!(signed["format"], "json");
    }
}
