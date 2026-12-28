use serde_json::Value;
use serenade_core::{
    PlaylistId, VideoId,
    account::{LibraryMark, Marks, Opinion, Tie, Visibility},
};

use super::{
    find_all,
    page::list,
    text::{browse_id, plain},
};

const TOGGLES: [&str; 2] = ["toggleButtonRenderer", "toggleMenuServiceItemRenderer"];
const ADDS: [&str; 3] = ["BOOKMARK_BORDER", "LIBRARY_ADD", "PLAYLIST_ADD"];
const REMOVES: [&str; 3] = ["BOOKMARK", "LIBRARY_SAVED", "LIBRARY_REMOVE"];
const FORGETS: &str = "REMOVE_FROM_HISTORY";

pub(super) fn marks(row: &Value) -> Marks {
    let menu = &row["menu"]["menuRenderer"];
    let items = || list(&menu["items"]).filter_map(|item| item.as_object()?.values().next());
    let like = list(&menu["topLevelButtons"])
        .find_map(|button| opinion(&button["likeButtonRenderer"]["likeStatus"]));
    let entry = row["playlistItemData"]["playlistSetVideoId"].as_str();
    Marks {
        opinion: like,
        library: items().find_map(library),
        playlist_entry: entry.map(str::to_owned),
        history_entry: items()
            .filter(|item| item["icon"]["iconType"] == FORGETS)
            .find_map(|item| feedback(&item["serviceEndpoint"])),
    }
}

pub(super) fn opinion(status: &Value) -> Option<Opinion> {
    match status.as_str()? {
        "LIKE" => Some(Opinion::Liked),
        "DISLIKE" => Some(Opinion::Disliked),
        "INDIFFERENT" => Some(Opinion::Neutral),
        _ => None,
    }
}

pub fn opinion_of(answer: &Value, song: &VideoId) -> Option<Opinion> {
    find_all(answer, "likeButtonRenderer")
        .into_iter()
        .find(|button| button["target"]["videoId"] == song.as_str())
        .and_then(|button| opinion(&button["likeStatus"]))
}

fn feedback(endpoint: &Value) -> Option<String> {
    let token = endpoint["feedbackEndpoint"]["feedbackToken"].as_str()?;
    Some(token.to_owned())
}

fn library(item: &Value) -> Option<LibraryMark> {
    let icon = item["defaultIcon"]["iconType"].as_str()?;
    let first = feedback(&item["defaultServiceEndpoint"])?;
    let second = feedback(&item["toggledServiceEndpoint"])?;
    let is_toggled = item["isToggled"] == true;
    if ADDS.contains(&icon) {
        Some(LibraryMark {
            is_kept: is_toggled,
            adds: first,
            removes: second,
        })
    } else if REMOVES.contains(&icon) {
        Some(LibraryMark {
            is_kept: !is_toggled,
            adds: second,
            removes: first,
        })
    } else {
        None
    }
}

pub(super) fn tie(header: &Value) -> Option<Tie> {
    following(header).or_else(|| saving(header))
}

pub(super) fn owning(editable: &Value) -> Option<Tie> {
    let shown = find_all(&editable["editHeader"], "privacy");
    let visibility = match shown.first().and_then(|it| it.as_str()) {
        Some("PUBLIC") => Visibility::Public,
        Some("UNLISTED") => Visibility::Unlisted,
        _ => Visibility::Private,
    };
    Some(Tie::Owning {
        list: PlaylistId::parse(editable["playlistId"].as_str()?)?,
        visibility: Some(visibility),
    })
}

pub(super) fn card_tie(card: &Value) -> Option<Tie> {
    let menu = card.get("menu")?;
    owned(menu)
        .or_else(|| followed(menu))
        .or_else(|| saving(menu))
}

fn owned(menu: &Value) -> Option<Tie> {
    let editor = find_all(menu, "playlistEditorEndpoint");
    let list = editor.first()?["playlistId"].as_str()?;
    Some(Tie::Owning {
        list: PlaylistId::parse(list)?,
        visibility: None,
    })
}

fn followed(menu: &Value) -> Option<Tie> {
    find_all(menu, TOGGLES[1]).into_iter().find_map(|toggle| {
        let channel = |name| {
            let ends = ["defaultServiceEndpoint", "toggledServiceEndpoint"];
            let mut ends = ends.into_iter().enumerate();
            ends.find_map(|(place, end)| {
                Some((place, browse_id(&toggle[end][name]["channelIds"][0])?))
            })
        };
        let (starts_followed, channel) = match channel("unsubscribeEndpoint") {
            Some((place, channel)) => (place == 0, channel),
            None => (false, channel("subscribeEndpoint")?.1),
        };
        Some(Tie::Following {
            channel,
            is_followed: starts_followed != (toggle["isToggled"] == true),
        })
    })
}

fn following(header: &Value) -> Option<Tie> {
    let button = find_all(header, "subscribeButtonRenderer")
        .into_iter()
        .next()?;
    Some(Tie::Following {
        channel: browse_id(&button["channelId"])?,
        is_followed: button["subscribed"] == true,
    })
}

fn saving(header: &Value) -> Option<Tie> {
    TOGGLES
        .into_iter()
        .flat_map(|name| find_all(header, name))
        .find_map(|toggle| {
            let first = &toggle["defaultServiceEndpoint"]["likeEndpoint"];
            let second = &toggle["toggledServiceEndpoint"]["likeEndpoint"];
            let starts_saved = match (first["status"].as_str(), second["status"].as_str()) {
                (Some("LIKE"), _) | (None, Some("INDIFFERENT")) => false,
                (Some("INDIFFERENT"), Some("LIKE") | None) => true,
                _ => return None,
            };
            let list = [first, second]
                .into_iter()
                .find_map(|like| like["target"]["playlistId"].as_str())?;
            Some(Tie::Saving {
                list: PlaylistId::parse(list)?,
                is_saved: starts_saved != (toggle["isToggled"] == true),
            })
        })
}

pub(super) fn description(editable: &Value) -> Option<String> {
    let edit = &editable["editHeader"]["musicPlaylistEditHeaderRenderer"];
    plain(&edit["description"])
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn toggle(icon: &str, is_toggled: Option<bool>) -> Value {
        let mut item = json!({
            "defaultIcon": {"iconType": icon},
            "defaultServiceEndpoint": {"feedbackEndpoint": {"feedbackToken": "first"}},
            "toggledServiceEndpoint": {"feedbackEndpoint": {"feedbackToken": "second"}},
        });
        if let Some(is_toggled) = is_toggled {
            item["isToggled"] = is_toggled.into();
        }
        item
    }

    #[test]
    fn a_row_tells_what_the_account_did_with_the_song() {
        let row = json!({
            "playlistItemData": {"videoId": "gAjR4_CbPpQ", "playlistSetVideoId": "56B44F6D10557CC6"},
            "menu": {"menuRenderer": {
                "items": [
                    {"menuNavigationItemRenderer": {"icon": {"iconType": "MIX"}}},
                    {"toggleMenuServiceItemRenderer": toggle("BOOKMARK", None)},
                    {"menuServiceItemRenderer": {
                        "icon": {"iconType": "REMOVE_FROM_HISTORY"},
                        "serviceEndpoint": {"feedbackEndpoint": {"feedbackToken": "forget"}},
                    }},
                ],
                "topLevelButtons": [{"likeButtonRenderer": {"likeStatus": "DISLIKE"}}],
            }},
        });
        assert_eq!(
            marks(&row),
            Marks {
                opinion: Some(Opinion::Disliked),
                library: Some(LibraryMark {
                    is_kept: true,
                    adds: "second".into(),
                    removes: "first".into(),
                }),
                playlist_entry: Some("56B44F6D10557CC6".into()),
                history_entry: Some("forget".into()),
            }
        );
        assert!(marks(&json!({"playlistItemData": {"videoId": "gAjR4_CbPpQ"}})).is_empty());
    }

    #[test]
    fn a_toggle_says_whether_a_song_is_in_the_library() {
        for (icon, is_toggled, is_kept) in [
            ("BOOKMARK_BORDER", None, false),
            ("BOOKMARK_BORDER", Some(true), true),
            ("LIBRARY_ADD", Some(false), false),
            ("LIBRARY_SAVED", None, true),
            ("BOOKMARK", Some(true), false),
        ] {
            let mark = library(&toggle(icon, is_toggled)).unwrap();
            assert_eq!(mark.is_kept, is_kept, "{icon} {is_toggled:?}");
            let adds = if icon.contains("BORDER") || icon.contains("ADD") {
                "first"
            } else {
                "second"
            };
            assert_eq!(mark.token(true), adds);
            assert_ne!(mark.token(false), adds);
        }
        assert_eq!(library(&toggle("KEEP", None)), None);
    }

    #[test]
    fn a_header_tells_whether_its_page_is_saved() {
        let header = |first: Value, second: Value, is_toggled: bool| {
            json!({"buttons": [{"toggleButtonRenderer": {
                "isToggled": is_toggled,
                "defaultServiceEndpoint": first,
                "toggledServiceEndpoint": second,
            }}]})
        };
        let like = |status: &str| json!({"likeEndpoint": {"status": status, "target": {"playlistId": "OLAK5uy_1"}}});
        for (first, second, is_toggled, expected) in [
            (like("LIKE"), like("INDIFFERENT"), false, Some(false)),
            (like("LIKE"), like("INDIFFERENT"), true, Some(true)),
            (json!({}), like("INDIFFERENT"), false, Some(false)),
            (like("INDIFFERENT"), like("LIKE"), false, Some(true)),
            (like("INDIFFERENT"), like("LIKE"), true, Some(false)),
            (like("DISLIKE"), like("INDIFFERENT"), true, None),
        ] {
            let expected = expected.map(|is_saved| Tie::Saving {
                list: PlaylistId::parse("OLAK5uy_1").unwrap(),
                is_saved,
            });
            assert_eq!(tie(&header(first, second, is_toggled)), expected);
        }
    }

    #[test]
    fn an_artist_can_be_followed_and_an_own_playlist_changed() {
        let artist = json!({"subscriptionButton": {"subscribeButtonRenderer": {
            "channelId": "UC123", "subscribed": true,
        }}});
        let expected = Tie::Following {
            channel: browse_id(&json!("UC123")).unwrap(),
            is_followed: true,
        };
        assert_eq!(tie(&artist), Some(expected));
        let own = json!({"playlistId": "PL1", "editHeader": {
            "musicPlaylistEditHeaderRenderer": {"privacy": "UNLISTED"},
        }});
        let expected = Tie::Owning {
            list: PlaylistId::parse("PL1").unwrap(),
            visibility: Some(Visibility::Unlisted),
        };
        assert_eq!(owning(&own), Some(expected));
    }

    #[test]
    fn a_card_tells_what_can_be_done_with_its_page() {
        let card = |item: Value| json!({"menu": {"menuRenderer": {"items": [item]}}});
        let own = card(
            json!({"menuNavigationItemRenderer": {"navigationEndpoint": {
                "playlistEditorEndpoint": {"playlistId": "PL1"},
            }}}),
        );
        let expected = Tie::Owning {
            list: PlaylistId::parse("PL1").unwrap(),
            visibility: None,
        };
        assert_eq!(card_tie(&own), Some(expected));
        let subscribe = json!({"subscribeEndpoint": {"channelIds": ["UC1"]}});
        let unsubscribe = json!({"unsubscribeEndpoint": {"channelIds": ["UC1"]}});
        for (first, second, is_toggled, is_followed) in [
            (&subscribe, &unsubscribe, false, false),
            (&subscribe, &unsubscribe, true, true),
            (&unsubscribe, &subscribe, false, true),
            (&unsubscribe, &json!({}), true, false),
        ] {
            let artist = card(json!({"toggleMenuServiceItemRenderer": {
                "isToggled": is_toggled,
                "defaultServiceEndpoint": first,
                "toggledServiceEndpoint": second,
            }}));
            let expected = Tie::Following {
                channel: browse_id(&json!("UC1")).unwrap(),
                is_followed,
            };
            assert_eq!(card_tie(&artist), Some(expected));
        }
        assert_eq!(card_tie(&json!({})), None);
    }

    #[test]
    fn the_playing_song_brings_its_opinion() {
        let song = VideoId::parse("gAjR4_CbPpQ").unwrap();
        let button = |id: &str, status: &str| json!({"likeButtonRenderer": {"target": {"videoId": id}, "likeStatus": status}});
        let answer = json!({"playerOverlays": {"actions": [
            button("dQw4w9WgXcQ", "DISLIKE"), button("gAjR4_CbPpQ", "LIKE"),
        ]}});
        assert_eq!(opinion_of(&answer, &song), Some(Opinion::Liked));
        assert_eq!(opinion_of(&json!({}), &song), None);
    }
}
