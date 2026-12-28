use serde_json::Value;
use serenade_core::{
    PageId, PlaylistId, VideoId,
    account::Marks,
    catalogue::{Category, Collection, CollectionKind, Item, PageLink, Song, SongKind},
};

use super::{
    text::{Details, browse, clock, cover, is_explicit, plain},
    ties::{card_tie, marks},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum FirstNote {
    #[default]
    IsContent,
    NamesTheKind,
}

const GREYED_OUT: &str = "MUSIC_ITEM_RENDERER_DISPLAY_POLICY_GREY_OUT";

pub(super) fn item(block: &Value, first_note: FirstNote) -> Option<Item> {
    let (name, inner) = block.as_object()?.iter().next()?;
    match name.as_str() {
        "musicResponsiveListItemRenderer" => row(inner, first_note),
        "musicTwoRowItemRenderer" => card(inner),
        "musicMultiRowListItemRenderer" => episode(inner).map(Item::Song),
        "musicNavigationButtonRenderer" => Some(Item::Category(Category {
            title: plain(&inner["buttonText"])?,
            link: browse(&inner["clickCommand"])?,
        })),
        "playlistPanelVideoRenderer" | "playlistPanelVideoWrapperRenderer" => {
            queued(block).map(Item::Song)
        }
        _ => None,
    }
}

fn columns<'a>(row: &'a Value, kind: &str, renderer: &'a str) -> impl Iterator<Item = &'a Value> {
    let columns = row[kind].as_array().into_iter().flatten();
    columns.map(move |column| &column[renderer]["text"])
}

fn row(row: &Value, first_note: FirstNote) -> Option<Item> {
    let mut texts = columns(
        row,
        "flexColumns",
        "musicResponsiveListItemFlexColumnRenderer",
    );
    let title = texts.next()?;
    let fixed = columns(
        row,
        "fixedColumns",
        "musicResponsiveListItemFixedColumnRenderer",
    );
    let details = Details::read(texts.chain(fixed));
    let look = Look {
        title: plain(title),
        details,
        cover: &row["thumbnail"],
        badges: &row["badges"],
        first_note,
    };
    if let Some(link) = browse(&row["navigationEndpoint"]) {
        return with_tie(linked(link, look, play_button(&row["overlay"])), row);
    }
    let title_link = &title["runs"][0]["navigationEndpoint"];
    let watch = [play_button(&row["overlay"]), title_link]
        .into_iter()
        .map(|endpoint| &endpoint["watchEndpoint"])
        .find(|watch| !watch.is_null())
        .unwrap_or(&Value::Null);
    let id = [&row["playlistItemData"]["videoId"], &watch["videoId"]]
        .into_iter()
        .find_map(video)?;
    let mut song = song(id, video_kind(watch), look);
    song.playable = row["musicItemRendererDisplayPolicy"] != GREYED_OUT;
    song.marks = marks(row);
    Some(Item::Song(song))
}

fn card(card: &Value) -> Option<Item> {
    let look = Look {
        title: plain(&card["title"]),
        details: Details::read([&card["subtitle"]]),
        cover: &card["thumbnailRenderer"],
        badges: &card["subtitleBadges"],
        first_note: FirstNote::IsContent,
    };
    let endpoint = &card["navigationEndpoint"];
    if let Some(link) = browse(endpoint) {
        return with_tie(
            linked(link, look, play_button(&card["thumbnailOverlay"])),
            card,
        );
    }
    if let Some(list) = playlist(endpoint)
        && endpoint.get("watchPlaylistEndpoint").is_some()
    {
        let link = PageLink {
            id: list.page(),
            params: None,
        };
        return with_tie(linked(link, look, endpoint), card);
    }
    let watch = &endpoint["watchEndpoint"];
    Some(Item::Song(song(
        video(&watch["videoId"])?,
        video_kind(watch),
        look,
    )))
}

fn episode(row: &Value) -> Option<Song> {
    let watch = &row["onTap"]["watchEndpoint"];
    let progress = &row["playbackProgress"]["musicPlaybackProgressRenderer"];
    let look = Look {
        title: plain(&row["title"]),
        details: Details::read([&row["subtitle"], &progress["durationText"]]),
        cover: &row["thumbnail"],
        badges: &Value::Null,
        first_note: FirstNote::IsContent,
    };
    Some(song(video(&watch["videoId"])?, SongKind::Episode, look))
}

pub(super) fn queued(block: &Value) -> Option<Song> {
    const PLAIN: &str = "playlistPanelVideoRenderer";
    let wrapper = &block["playlistPanelVideoWrapperRenderer"];
    let row = block
        .get(PLAIN)
        .unwrap_or(&wrapper["primaryRenderer"][PLAIN]);
    let look = Look {
        title: plain(&row["title"]),
        details: Details::read([&row["longBylineText"]]),
        cover: &row["thumbnail"],
        badges: &row["badges"],
        first_note: FirstNote::IsContent,
    };
    let watch = &row["navigationEndpoint"]["watchEndpoint"];
    let mut song = song(video(&row["videoId"])?, video_kind(watch), look);
    song.duration = plain(&row["lengthText"]).and_then(|text| clock(&text));
    song.playable = row.get("unplayableText").is_none();
    song.marks = marks(row);
    song.counterpart = video(&wrapper["counterpart"][0]["counterpartRenderer"][PLAIN]["videoId"]);
    Some(song)
}

pub(super) fn best_result(card: &Value) -> Option<Item> {
    let title = &card["title"];
    let endpoint = [&card["onTap"], &title["runs"][0]["navigationEndpoint"]]
        .into_iter()
        .find(|endpoint| !endpoint.is_null())?;
    let look = Look {
        title: plain(title),
        details: Details::read([&card["subtitle"]]),
        cover: &card["thumbnail"],
        badges: &card["subtitleBadges"],
        first_note: FirstNote::NamesTheKind,
    };
    if let Some(link) = browse(endpoint) {
        let play = card["buttons"][0]["buttonRenderer"]
            .get("command")
            .unwrap_or(&Value::Null);
        return linked(link, look, play);
    }
    let watch = &endpoint["watchEndpoint"];
    Some(Item::Song(song(
        video(&watch["videoId"])?,
        video_kind(watch),
        look,
    )))
}

pub(super) struct Look<'a> {
    pub title: Option<String>,
    pub details: Details,
    pub cover: &'a Value,
    pub badges: &'a Value,
    pub first_note: FirstNote,
}

pub(super) fn song(id: VideoId, kind: SongKind, look: Look<'_>) -> Song {
    let mut details = look.details;
    if look.first_note == FirstNote::NamesTheKind && !details.notes.is_empty() {
        details.notes.remove(0);
    }
    if kind != SongKind::Episode {
        details.take_unlinked_artist();
    }
    Song {
        title: look.title.unwrap_or_else(|| id.to_string()),
        note: details.note(),
        artists: details.artists,
        album: details.album,
        duration: details.duration,
        cover: cover(look.cover),
        kind,
        explicit: is_explicit(look.badges),
        playable: true,
        counterpart: None,
        marks: Marks::default(),
        id,
    }
}

fn linked(link: PageLink, look: Look<'_>, play: &Value) -> Option<Item> {
    match link.id.episode() {
        Some(id) => Some(Item::Song(song(id, SongKind::Episode, look))),
        None => collection(link, look, play).map(Item::Collection),
    }
}

fn with_tie(mut item: Option<Item>, block: &Value) -> Option<Item> {
    if let Some(Item::Collection(collection)) = &mut item {
        collection.tie = card_tie(block);
    }
    item
}

fn collection(link: PageLink, look: Look<'_>, play: &Value) -> Option<Collection> {
    let mut parts = look.details.notes;
    let people = look.details.artists.into_iter().chain(look.details.album);
    let names: Vec<String> = people.map(|named| named.name).collect();
    if !names.is_empty() {
        parts.insert(parts.len().min(1), names.join(", "));
    }
    Some(Collection {
        kind: collection_kind(&link.id)?,
        title: look.title?,
        note: (!parts.is_empty()).then(|| parts.join(" • ")),
        cover: cover(look.cover),
        explicit: is_explicit(look.badges),
        plays: playlist(play).or_else(|| podcast_playlist(&link.id)),
        tie: None,
        link,
    })
}

pub(super) fn podcast_playlist(page: &PageId) -> Option<PlaylistId> {
    PlaylistId::parse(page.as_str().strip_prefix("MPSP")?)
}

fn collection_kind(page: &PageId) -> Option<CollectionKind> {
    const KINDS: [(&str, CollectionKind); 7] = [
        ("MPREb_", CollectionKind::Album),
        (
            "FEmusic_library_privately_owned_release",
            CollectionKind::Album,
        ),
        ("UC", CollectionKind::Artist),
        ("MPLA", CollectionKind::Artist),
        (
            "FEmusic_library_privately_owned_artist",
            CollectionKind::Artist,
        ),
        ("VL", CollectionKind::Playlist),
        ("MPSP", CollectionKind::Podcast),
    ];
    KINDS
        .into_iter()
        .find(|(prefix, _)| page.as_str().starts_with(prefix))
        .map(|(_, kind)| kind)
}

pub(super) fn play_button(overlay: &Value) -> &Value {
    &overlay["musicItemThumbnailOverlayRenderer"]["content"]["musicPlayButtonRenderer"]["playNavigationEndpoint"]
}

pub(super) fn playlist(endpoint: &Value) -> Option<PlaylistId> {
    ["watchPlaylistEndpoint", "watchEndpoint"]
        .into_iter()
        .find_map(|name| endpoint[name]["playlistId"].as_str())
        .and_then(PlaylistId::parse)
}

pub(super) fn video(id: &Value) -> Option<VideoId> {
    VideoId::parse(id.as_str()?)
}

fn video_kind(watch: &Value) -> SongKind {
    let kind =
        &watch["watchEndpointMusicSupportedConfigs"]["watchEndpointMusicConfig"]["musicVideoType"];
    match kind.as_str() {
        Some("MUSIC_VIDEO_TYPE_ATV") | None => SongKind::Song,
        Some("MUSIC_VIDEO_TYPE_PODCAST_EPISODE") => SongKind::Episode,
        Some("MUSIC_VIDEO_TYPE_PRIVATELY_OWNED_TRACK") => SongKind::Upload,
        Some(_) => SongKind::Video,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const ID: &str = "gAjR4_CbPpQ";

    fn read_song(block: &Value) -> Song {
        match item(block, FirstNote::IsContent) {
            Some(Item::Song(song)) => song,
            other => panic!("{block} became {other:?}"),
        }
    }

    fn uploaded(title: &str) -> Value {
        json!({"musicResponsiveListItemRenderer": {
            "flexColumns": [
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {"runs": [{
                    "text": title,
                    "navigationEndpoint": {"watchEndpoint": {
                        "videoId": ID,
                        "watchEndpointMusicSupportedConfigs": {"watchEndpointMusicConfig": {
                            "musicVideoType": "MUSIC_VIDEO_TYPE_PRIVATELY_OWNED_TRACK"
                        }},
                    }},
                }]}}},
                {"musicResponsiveListItemFlexColumnRenderer": {"text": {}}},
                {"musicResponsiveListItemFlexColumnRenderer": {}},
            ],
        }})
    }

    #[test]
    fn an_upload_without_tags_keeps_its_file_name() {
        let song = read_song(&uploaded("track_01 (final).mp3"));
        assert_eq!(song.title, "track_01 (final).mp3");
        assert_eq!(song.kind, SongKind::Upload);
        assert!(song.artists.is_empty() && song.album.is_none() && song.cover.is_none());
        assert_eq!(read_song(&uploaded("  ")).title, ID);
    }

    #[test]
    fn markup_in_a_name_stays_plain_text() {
        let title = "<b>Loud</b> &amp; \"quiet\" [x](https://a.b)";
        assert_eq!(read_song(&uploaded(title)).title, title);
    }

    #[test]
    fn a_greyed_out_song_is_not_playable() {
        let mut row = uploaded("Gone");
        assert!(read_song(&row).playable);
        row["musicResponsiveListItemRenderer"]["musicItemRendererDisplayPolicy"] =
            GREYED_OUT.into();
        assert!(!read_song(&row).playable);
    }

    #[test]
    fn a_queued_song_knows_its_video() {
        let queued = |id| {
            json!({"playlistPanelVideoRenderer": {
                "videoId": id,
                "title": {"runs": [{"text": "Song"}]},
                "lengthText": {"runs": [{"text": "3:43"}]},
            }})
        };
        let block = json!({"playlistPanelVideoWrapperRenderer": {
            "primaryRenderer": queued(ID),
            "counterpart": [{"counterpartRenderer": queued("FGBhQbmPwH8")}],
        }});
        let song = read_song(&block);
        assert_eq!(song.id.as_str(), ID);
        assert_eq!(song.counterpart, VideoId::parse("FGBhQbmPwH8"));
        assert!(read_song(&queued(ID)).counterpart.is_none());
    }

    #[test]
    fn a_card_of_an_episode_plays_it() {
        let card = json!({"musicTwoRowItemRenderer": {
            "title": {"runs": [{"text": "Talk"}]},
            "subtitle": {"runs": [{"text": "7 min 8 sec"}]},
            "navigationEndpoint": {"browseEndpoint": {"browseId": "MPEDgAjR4_CbPpQ"}},
        }});
        let episode = read_song(&card);
        assert_eq!((episode.id.as_str(), episode.kind), (ID, SongKind::Episode));
        assert_eq!(episode.note.as_deref(), Some("7 min 8 sec"));
        assert!(episode.artists.is_empty());
    }

    #[test]
    fn a_mix_without_a_page_opens_its_list() {
        let card = json!({"musicTwoRowItemRenderer": {
            "title": {"runs": [{"text": "My Mix"}]},
            "navigationEndpoint": {"watchPlaylistEndpoint": {"playlistId": "RDMM"}},
        }});
        let Some(Item::Collection(mix)) = item(&card, FirstNote::IsContent) else {
            panic!("the mix was not read");
        };
        assert_eq!(mix.link.id.as_str(), "VLRDMM");
        assert_eq!(mix.plays, PlaylistId::parse("RDMM"));
    }
}
