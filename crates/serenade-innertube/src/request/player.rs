use serde_json::json;
use serenade_core::{VideoId, provider::Purpose, rules::Client};
use serenade_net::{Call, Caller};

use super::{REASONS_IN, Tube, YOUTUBE, endpoint, user_agent};
use crate::{TubeError, parse::PlayerAnswer};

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
        song: &VideoId,
        signature_timestamp: u32,
    ) -> Result<PlayerAnswer, TubeError> {
        self.session()?;
        self.net.count_song(Caller::Account, Purpose::Play)?;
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
        PlayerAnswer::read(&self.ask_in(REASONS_IN, "player", body).await?)
    }
}
