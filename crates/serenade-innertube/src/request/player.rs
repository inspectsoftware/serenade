use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;
use serenade_core::{VideoId, account::Tier, provider::Purpose, rules::Client};
use serenade_net::{Call, Caller};

use super::{REASONS_IN, Tube, YOUTUBE, endpoint, user_agent};
use crate::{Session, TubeError, parse::PlayerAnswer};

const SECONDS_A_DAY: u64 = 24 * 60 * 60;

impl Tube {
    pub async fn guest_player(
        &self,
        client: &Client,
        song: &VideoId,
        purpose: Purpose,
    ) -> Result<PlayerAnswer, TubeError> {
        self.net.count_song(Caller::Guest, purpose)?;
        let listener = self.listener().await?;
        let visitor = listener.expose();
        let mut context = self.introduce(client, REASONS_IN);
        context["visitorData"] = visitor.into();
        let body = json!({
            "context": { "client": context },
            "videoId": song.as_str(),
            "contentCheckOk": true,
            "racyCheckOk": true,
        });
        let call = Call::post_json(endpoint(YOUTUBE, "player"), &body)
            .header("user-agent", user_agent(client))?
            .header("x-youtube-client-name", &client.id.to_string())?
            .header("x-youtube-client-version", &client.version)?
            .secret_header("x-goog-visitor-id", visitor)?;
        PlayerAnswer::read(&self.net.send(call).await?.json()?)
    }

    pub async fn account_player(
        &self,
        session: &Session,
        song: &VideoId,
        signature_timestamp: Option<u32>,
        purpose: Purpose,
    ) -> Result<PlayerAnswer, TubeError> {
        self.net.count_song(Caller::Account, purpose)?;
        let signature_timestamp = signature_timestamp.unwrap_or_else(|| yesterday(self.net.now()));
        let body = json!({
            "videoId": song.as_str(),
            "contentCheckOk": true,
            "racyCheckOk": true,
            "playbackContext": {
                "contentPlaybackContext": {
                    "html5Preference": "HTML5_PREF_WANTS",
                    "signatureTimestamp": signature_timestamp,
                }
            },
        });
        PlayerAnswer::read(&self.ask_in(REASONS_IN, session, "player", body).await?)
    }

    /// Asks for a song that has a better sound for Premium accounts.
    pub async fn tier_of(&self, session: &Session) -> Result<Tier, TubeError> {
        let rules = self.rules();
        let answer = self.account_player(session, &rules.tier_song, None, Purpose::Play);
        let answer = answer.await?;
        if answer.audio.is_empty() {
            return Err(TubeError::Changed("the tier song has no sound"));
        }
        let mut itags = answer.audio.iter().map(|format| format.itag);
        Ok(if itags.any(|itag| rules.is_premium_only(itag)) {
            Tier::Premium
        } else {
            Tier::Free
        })
    }

    pub fn doubt_tier(&self) {
        self.tier_doubt.notify_one();
    }

    pub async fn tier_doubted(&self) {
        self.tier_doubt.notified().await;
    }
}

/// The player answers any recent timestamp; its versions count days since 1970.
fn yesterday(now: SystemTime) -> u32 {
    let days = now.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() / SECONDS_A_DAY;
    u32::try_from(days.saturating_sub(1)).unwrap_or(u32::MAX)
}
