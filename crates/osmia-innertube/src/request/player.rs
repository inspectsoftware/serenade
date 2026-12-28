use osmia_core::VideoId;
use osmia_net::{Call, Caller, Purpose};
use serde_json::json;

use super::{Tube, VISIONOS, YOUTUBE, endpoint};
use crate::{TubeError, parse::PlayerAnswer};

const REASONS_IN: &str = "en";

impl Tube {
    pub async fn guest_player(
        &self,
        song: &VideoId,
        purpose: Purpose,
    ) -> Result<PlayerAnswer, TubeError> {
        self.net.count_song(Caller::Guest, purpose)?;
        let listener = self.listener().await?;
        let visitor = listener.expose();
        let mut client = self.vision_client();
        client["visitorData"] = visitor.into();
        let body = json!({
            "context": { "client": client },
            "videoId": song.as_str(),
            "contentCheckOk": true,
            "racyCheckOk": true,
        });
        let call = Call::post_json(endpoint(YOUTUBE, "player"), &body)
            .header("user-agent", VISIONOS.user_agent)?
            .header("x-youtube-client-name", VISIONOS.id)?
            .header("x-youtube-client-version", VISIONOS.version)?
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
