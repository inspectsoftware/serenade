use osmia_core::VideoId;
use osmia_net::{Caller, Net, Purpose};
use serde_json::json;

use crate::{Session, TubeError, parse::PlayerAnswer};

pub async fn player(
    net: &Net,
    session: &Session,
    song: &VideoId,
    signature_timestamp: u32,
) -> Result<PlayerAnswer, TubeError> {
    net.count_song(Caller::Account, Purpose::Play)?;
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
    let answer = super::signed_post(net, session, "player", body).await?;
    PlayerAnswer::read(&answer)
}
