use std::sync::{Mutex, PoisonError};

use serde::Deserialize;
use serde_json::{Value, json};
use serenade_core::{
    brand, link,
    listen::{ListenService, Track},
};
use serenade_net::{Call, Net, NetError};
use url::Url;

use super::website::{Listen, Refusal, Website};
use crate::user_agent;

const SERVICE: &str = "https://api.listenbrainz.org/1";
const MUSIC_SERVICE: &str = "music.youtube.com";

pub struct ListenBrainz {
    net: Net,
    name_of_playing: Mutex<Option<(Track, String)>>,
}

#[derive(Deserialize)]
struct Checked {
    valid: bool,
    user_name: Option<String>,
}

#[derive(Default, Deserialize)]
struct Named {
    recording_msid: Option<String>,
    recording_mbid: Option<String>,
}

impl ListenBrainz {
    pub fn new(net: Net) -> Self {
        Self {
            net,
            name_of_playing: Mutex::default(),
        }
    }

    /// The name of the one a token belongs to, or nothing if it belongs to nobody.
    pub async fn owner(&self, token: &str) -> Result<Option<String>, NetError> {
        let call = Call::get(address("/validate-token", &[])?);
        let checked: Checked = read(self.send(call, token).await?)?;
        Ok(checked.user_name.filter(|_| checked.valid))
    }

    async fn submit(&self, token: &str, kind: &str, listens: Value) -> Result<Named, NetError> {
        let url = address("/submit-listens", &[("return_msid", "true")])?;
        let body = json!({ "listen_type": kind, "payload": listens });
        let answer = self.send(Call::post_json(url, &body), token).await?;
        Ok(read(answer).unwrap_or_default())
    }

    async fn find(&self, token: &str, track: &Track) -> Result<Option<String>, NetError> {
        let artists = track.artists.join(", ");
        let asked = [
            ("artist_name", artists.as_str()),
            ("recording_name", &track.title),
        ];
        let call = Call::get(address("/metadata/lookup/", &asked)?);
        let found: Named = read(self.send(call, token).await?).unwrap_or_default();
        Ok(found.recording_mbid)
    }

    async fn send(&self, call: Call, token: &str) -> Result<Vec<u8>, NetError> {
        let call = call
            .header("user-agent", &user_agent())?
            .secret_header("authorization", &format!("Token {token}"))?
            .only_once();
        Ok(self.net.send(call).await?.body.into())
    }

    fn known_name(&self, track: &Track) -> Option<String> {
        let named = self
            .name_of_playing
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let (known, name) = named.as_ref()?;
        (known.id == track.id).then(|| name.clone())
    }
}

impl Website for ListenBrainz {
    const SERVICE: ListenService = ListenService::ListenBrainz;
    const MOST_AT_ONCE: usize = 100;

    async fn tell_playing(&self, key: &str, track: &Track) -> Result<(), Refusal> {
        let listens = json!([{ "track_metadata": describe(track) }]);
        let named = self.submit(key, "playing_now", listens).await?;
        let mut name_of_playing = self
            .name_of_playing
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *name_of_playing = named.recording_msid.map(|name| (track.clone(), name));
        Ok(())
    }

    async fn add(&self, key: &str, listens: &[Listen<'_>]) -> Result<(), Refusal> {
        let kind = if listens.len() == 1 {
            "single"
        } else {
            "import"
        };
        let listens = listens.iter().map(|listen| {
            json!({
                "listened_at": listen.started_at,
                "track_metadata": describe(listen.track),
            })
        });
        self.submit(key, kind, listens.collect()).await?;
        Ok(())
    }

    async fn love(&self, key: &str, track: &Track, is_loved: bool) -> Result<(), Refusal> {
        let mut feedback = json!({ "score": u8::from(is_loved) });
        if let Some(name) = self.known_name(track) {
            feedback["recording_msid"] = name.into();
        } else if let Some(name) = self.find(key, track).await? {
            feedback["recording_mbid"] = name.into();
        } else {
            return Err(Refusal::NotWanted);
        }
        let url = address("/feedback/recording-feedback", &[])?;
        self.send(Call::post_json(url, &feedback), key).await?;
        Ok(())
    }
}

fn address(path: &str, asked: &[(&str, &str)]) -> Result<Url, NetError> {
    let url = format!("{SERVICE}{path}");
    let url = if asked.is_empty() {
        Url::parse(&url)
    } else {
        Url::parse_with_params(&url, asked)
    };
    url.map_err(|_| NetError::Unreadable)
}

fn read<T: for<'de> Deserialize<'de>>(answer: Vec<u8>) -> Result<T, NetError> {
    serde_json::from_slice(&answer).map_err(|_| NetError::Unreadable)
}

fn describe(track: &Track) -> Value {
    let mut about = json!({
        "artist_name": track.artists.join(", "),
        "track_name": track.title,
        "additional_info": {
            "media_player": brand::NAME,
            "submission_client": brand::NAME,
            "submission_client_version": env!("CARGO_PKG_VERSION"),
            "music_service": MUSIC_SERVICE,
            "origin_url": link::to_song(&track.id),
        },
    });
    if let Some(album) = &track.album {
        about["release_name"] = album.as_str().into();
    }
    if let Some(length) = track.length {
        about["additional_info"]["duration_ms"] = (length.as_millis() as u64).into();
    }
    about
}
