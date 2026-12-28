use serde_json::Value;
use serenade_core::{PageId, SecretUrl, VideoId, provider::Purpose};
use serenade_net::Call;

use crate::{Session, Tube, TubeError, parse::find_all, request::catalogue::HISTORY};

const NONCE_LETTERS: &[u8; 64] =
    b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_";

/// Adds a play to the history of the account the song was started with.
pub async fn record(tube: &Tube, session: &Session, song: &VideoId) -> Result<(), TubeError> {
    let player = tube
        .account_player(session, song, None, Purpose::Play)
        .await?;
    let url = player
        .history_url
        .ok_or(TubeError::Changed("the history address is missing"))?;
    record_at(tube, session, &url).await
}

pub async fn record_at(
    tube: &Tube,
    session: &Session,
    history_url: &SecretUrl,
) -> Result<(), TubeError> {
    let mut url = history_url.expose().clone();
    url.query_pairs_mut()
        .append_pair("ver", "2")
        .append_pair("c", "WEB_REMIX")
        .append_pair("cpn", &nonce());
    tube.send_as(session, Call::get(url).only_once()).await?;
    Ok(())
}

pub async fn recent(tube: &Tube) -> Result<Vec<VideoId>, TubeError> {
    let page = tube.own_page(&PageId::fixed(HISTORY)).await?;
    if find_all(&page, "sectionListRenderer").is_empty() {
        return Err(TubeError::Changed("the history page has no list"));
    }
    Ok(songs(&page))
}

fn songs(page: &Value) -> Vec<VideoId> {
    find_all(page, "playlistItemData")
        .into_iter()
        .filter_map(|row| VideoId::parse(row["videoId"].as_str()?))
        .collect()
}

fn nonce() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("Windows always has random numbers");
    bytes
        .iter()
        .map(|byte| char::from(NONCE_LETTERS[usize::from(byte & 63)]))
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn songs_come_in_the_order_of_the_page() {
        let row = |id: &str| json!({"musicResponsiveListItemRenderer": {"playlistItemData": {"videoId": id}}});
        let page = json!({"sectionListRenderer": {"contents": [
            {"musicShelfRenderer": {"contents": [row("gAjR4_CbPpQ"), row("broken")]}},
            {"musicShelfRenderer": {"contents": [row("dQw4w9WgXcQ")]}},
        ]}});
        let ids: Vec<_> = songs(&page).iter().map(ToString::to_string).collect();
        assert_eq!(ids, ["gAjR4_CbPpQ", "dQw4w9WgXcQ"]);
    }

    #[test]
    fn each_play_has_its_own_nonce() {
        let (one, two) = (nonce(), nonce());
        assert_eq!(one.len(), 16);
        assert_ne!(one, two);
    }
}
