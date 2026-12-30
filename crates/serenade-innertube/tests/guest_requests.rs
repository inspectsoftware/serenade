use std::{sync::Arc, time::Duration};

use serde_json::{Value, json};
use serenade_core::{
    PageId, VideoId,
    catalogue::{Continuation, Cover, Item, PageLink, SongKind},
    provider::Purpose,
    rules::Rules,
};
use serenade_innertube::{Place, Tube, TubeError, covers, request::catalogue::SearchFilter};
use serenade_net::{Net, NetError};
use serenade_store::CoverStore;
use serenade_testkit::fixture;
use wiremock::{
    Mock, MockServer, Request, ResponseTemplate,
    matchers::{body_partial_json, header, method, path},
};

const VISITOR: &str = "planted-visitor";

fn answer(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

async fn guest(place: Place) -> (MockServer, Tube) {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/www.youtube.com/youtubei/v1/visitor_id"))
        .respond_with(answer(json!({"responseContext": {"visitorData": VISITOR}})))
        .expect(1)
        .mount(&server)
        .await;
    let net = Net::with_stand_in(*server.address()).unwrap();
    (server, Tube::new(net, place, None))
}

fn link(id: &str) -> PageLink {
    PageLink {
        id: PageId::parse(id).unwrap(),
        params: None,
    }
}

async fn serve_page(server: &MockServer, id: &str, body: Value) {
    Mock::given(path("/music.youtube.com/youtubei/v1/browse"))
        .and(header("x-goog-visitor-id", VISITOR))
        .and(body_partial_json(json!({"browseId": id})))
        .respond_with(answer(body))
        .expect(1)
        .mount(server)
        .await;
}

fn has_no_cookies(request: &Request) -> bool {
    !request.headers.contains_key("cookie") && !request.headers.contains_key("authorization")
}

#[tokio::test]
async fn an_album_is_paired_with_its_playlist() {
    let (server, tube) = guest(Place::default()).await;
    let album = "MPREb_7ltM34kr0mH";
    let playlist = "VLOLAK5uy_mz6eafmqdRHSaR4IwG0ll6J6rgv0_ZpGw";
    serve_page(&server, album, fixture("album")).await;
    serve_page(&server, playlist, fixture("album_playlist")).await;
    let page = tube.page(&link(album)).await.unwrap();
    for item in &page.shelves[0].items {
        let Item::Song(song) = item else {
            panic!("{item:?} is no song");
        };
        assert_eq!(song.kind, SongKind::Song);
        assert!(song.counterpart.is_some());
    }
    let requests = server.received_requests().await.unwrap();
    assert!(requests.iter().all(has_no_cookies));
}

#[tokio::test]
async fn an_album_opens_even_without_its_playlist() {
    let (server, tube) = guest(Place::default()).await;
    let album = "MPREb_7ltM34kr0mH";
    serve_page(&server, album, fixture("album")).await;
    let page = tube.page(&link(album)).await.unwrap();
    assert_eq!(page.header.unwrap().title, "Discovery");
}

#[tokio::test]
async fn language_and_country_are_asked_for() {
    let place = Place {
        language: "de".to_owned(),
        country: "AT".to_owned(),
    };
    let (server, tube) = guest(place).await;
    let client = json!({"context": {"client": {"hl": "de", "gl": "AT"}}, "continuation": "more"});
    Mock::given(path("/music.youtube.com/youtubei/v1/browse"))
        .and(body_partial_json(client))
        .respond_with(answer(fixture("home_more")))
        .expect(1)
        .mount(&server)
        .await;
    let page = tube
        .more_of_page(Continuation("more".to_owned()))
        .await
        .unwrap();
    assert!(!page.shelves.is_empty());
}

#[tokio::test]
async fn the_guest_player_never_sends_an_account() {
    let (server, tube) = guest(Place::default()).await;
    let client = json!({"clientName": "VISIONOS", "visitorData": VISITOR});
    Mock::given(path("/www.youtube.com/youtubei/v1/player"))
        .and(body_partial_json(
            json!({"videoId": "gAjR4_CbPpQ", "context": {"client": client}}),
        ))
        .respond_with(answer(json!({"playabilityStatus": {"status": "OK"}})))
        .expect(1)
        .mount(&server)
        .await;
    let song = VideoId::parse("gAjR4_CbPpQ").unwrap();
    let player = tube
        .guest_player(Rules::built_in().guest_client(), &song, Purpose::Play)
        .await
        .unwrap();
    assert_eq!(player.status, "OK");
    let requests = server.received_requests().await.unwrap();
    assert!(requests.iter().all(has_no_cookies));
}

#[tokio::test]
async fn a_refused_listener_is_replaced_only_for_streams() {
    let server = MockServer::start().await;
    for id in ["first", "second"] {
        Mock::given(path("/www.youtube.com/youtubei/v1/visitor_id"))
            .respond_with(answer(json!({"responseContext": {"visitorData": id}})))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(path("/www.youtube.com/youtubei/v1/player"))
            .and(header("x-goog-visitor-id", id))
            .respond_with(answer(json!({"playabilityStatus": {"status": id}})))
            .mount(&server)
            .await;
    }
    Mock::given(path("/music.youtube.com/youtubei/v1/browse"))
        .and(header("x-goog-visitor-id", "first"))
        .respond_with(answer(fixture("charts")))
        .expect(1)
        .mount(&server)
        .await;
    let net = Net::with_stand_in(*server.address()).unwrap();
    let tube = Tube::new(net, Place::default(), None);
    let song = VideoId::parse("gAjR4_CbPpQ").unwrap();
    let before = tube
        .guest_player(Rules::built_in().guest_client(), &song, Purpose::Play)
        .await
        .unwrap();
    tube.change_listener().await.unwrap();
    let after = tube
        .guest_player(Rules::built_in().guest_client(), &song, Purpose::Play)
        .await
        .unwrap();
    assert_eq!((&*before.status, &*after.status), ("first", "second"));
    tube.charts("US").await.unwrap();
}

#[tokio::test]
async fn an_unknown_channel_name_is_not_found() {
    let (server, tube) = guest(Place::default()).await;
    let nowhere = json!({"endpoint": {"urlEndpoint": {"url": "https://www.youtube.com/@x"}}});
    Mock::given(path(
        "/music.youtube.com/youtubei/v1/navigation/resolve_url",
    ))
    .respond_with(answer(nowhere))
    .mount(&server)
    .await;
    let address = "https://music.youtube.com/@x".parse().unwrap();
    assert!(matches!(
        tube.channel(&address).await,
        Err(TubeError::NotFound)
    ));
}

fn found_video(id: &str, channel: &str, length: Option<&str>) -> Value {
    let mut row = json!({
        "videoId": id,
        "title": {"runs": [{"text": "A song"}]},
        "ownerText": {"runs": [{"text": channel}]},
    });
    if let Some(length) = length {
        row["lengthText"] = json!({"simpleText": length});
    }
    json!({"videoRenderer": row})
}

async fn serve_videos(server: &MockServer, asked: Value, body: Value) {
    Mock::given(path("/www.youtube.com/youtubei/v1/search"))
        .and(header("x-youtube-client-name", "1"))
        .and(header("origin", "https://www.youtube.com"))
        .and(body_partial_json(asked))
        .respond_with(answer(body))
        .expect(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn youtube_is_searched_page_after_page() {
    let server = MockServer::start().await;
    let net = Net::with_stand_in(*server.address()).unwrap();
    let tube = Tube::new(net, Place::default(), None);
    let chip = json!({"chipCloudChipRenderer": {"navigationEndpoint": {
        "continuationCommand": {"token": "chip"},
    }}});
    let rows = [
        found_video("aaaaaaaaaaa", "Somebody", Some("3:20")),
        found_video("bbbbbbbbbbb", "A radio", None),
        found_video("not an id", "Somebody", Some("3:20")),
        found_video("ccccccccccc", "A Band - Topic", Some("1:00:01")),
    ];
    let first = json!({
        "header": [chip],
        "contents": [{"itemSectionRenderer": {"contents": rows}}, more("second")],
    });
    let wanted = json!({"query": "a song", "params": "EgIQAQ%3D%3D"});
    serve_videos(&server, wanted, first).await;
    let nothing = json!({"itemSectionRenderer": {"contents": [{"messageRenderer": {}}]}});
    let last = json!({
        "header": [chip],
        "onResponseReceivedCommands": [
            {"appendContinuationItemsAction": {"continuationItems": [nothing]}},
        ],
    });
    serve_videos(&server, json!({"continuation": "second"}), last).await;

    let filter = Some(SearchFilter::YouTube);
    let mut found = tube.search("a song", filter).await.unwrap();
    let songs: Vec<_> = found.shelves[0]
        .items
        .iter()
        .map(|item| match item {
            Item::Song(song) => (song.id.as_str(), &*song.artists[0].name, song.kind),
            other => panic!("{other:?} is no song"),
        })
        .collect();
    assert_eq!(
        songs,
        [
            ("aaaaaaaaaaa", "Somebody", SongKind::Video),
            ("ccccccccccc", "A Band", SongKind::Song),
        ]
    );
    assert!(found.skipped.is_empty());
    let next = found.shelves.remove(0).next.unwrap();
    let last = tube.more_from_youtube(next).await.unwrap();
    assert!(last.shelves[0].items.is_empty() && last.shelves[0].next.is_none());
}

#[tokio::test]
async fn a_page_of_live_streams_leads_to_the_next() {
    let server = MockServer::start().await;
    let net = Net::with_stand_in(*server.address()).unwrap();
    let tube = Tube::new(net, Place::default(), None);
    let page = |row: Value| json!({"itemSectionRenderer": {"contents": [row]}});
    let live = page(found_video("bbbbbbbbbbb", "A radio", None));
    let first = json!({"contents": [live, more("second")]});
    serve_videos(&server, json!({"query": "radio"}), first).await;
    let second = json!({"contents": [page(found_video("aaaaaaaaaaa", "A radio", Some("3:20")))]});
    serve_videos(&server, json!({"continuation": "second"}), second).await;
    let filter = Some(SearchFilter::YouTube);
    let found = tube.search("radio", filter).await.unwrap();
    assert_eq!(found.shelves[0].items.len(), 1);
}

#[tokio::test]
async fn youtube_music_knows_which_videos_are_music() {
    let official = json!({"videoDetails": {"musicVideoType": "MUSIC_VIDEO_TYPE_OMV"}});
    let cooking = json!({"videoDetails": {"title": "Soup"}});
    for (body, expected) in [
        (official, Some(true)),
        (cooking, Some(false)),
        (json!({"playabilityStatus": {}}), None),
    ] {
        let (server, tube) = guest(Place::default()).await;
        Mock::given(path("/music.youtube.com/youtubei/v1/player"))
            .and(body_partial_json(json!({"videoId": "gAjR4_CbPpQ"})))
            .respond_with(answer(body))
            .mount(&server)
            .await;
        let video = VideoId::parse("gAjR4_CbPpQ").unwrap();
        assert_eq!(tube.is_music(&video).await.ok(), expected);
    }
}

#[tokio::test]
async fn only_pictures_count_as_covers() {
    let server = MockServer::start().await;
    let net = Net::with_stand_in(*server.address()).unwrap();
    for (name, kind) in [("picture", "image/jpeg"), ("page", "text/html")] {
        Mock::given(path(format!(
            "/lh3.googleusercontent.com/{name}=w544-h544-l90-rj"
        )))
        .respond_with(ResponseTemplate::new(200).set_body_raw(b"bytes".to_vec(), kind))
        .mount(&server)
        .await;
    }
    let folder = tempfile::tempdir().unwrap();
    let folder = |name| folder.path().join(name);
    let covers = CoverStore::new(folder("covers"), folder("saved"));
    let covers = Arc::new(covers);
    let cover = |url: &str| Cover::new(url.parse().unwrap());
    let picture = cover("https://lh3.googleusercontent.com/picture=w60-h60-l90-rj");
    assert_eq!(
        covers::load(&net, &covers, &picture, 544).await.unwrap(),
        "bytes"
    );
    let page = cover("https://lh3.googleusercontent.com/page=w60-h60-l90-rj");
    assert!(matches!(
        covers::load(&net, &covers, &page, 544).await,
        Err(NetError::Unreadable)
    ));
    let elsewhere = cover("https://tracker.example/x=w60");
    assert!(matches!(
        covers::load(&net, &covers, &elsewhere, 544).await,
        Err(NetError::HostRefused(_))
    ));
    while covers.get(&picture.sized(544)).is_none() {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    let asked = server.received_requests().await.unwrap().len();
    let again = covers::load(&net, &covers, &picture, 544).await;
    assert_eq!(again.unwrap(), "bytes");
    covers::save(&net, &covers, &picture).await.unwrap();
    assert_eq!(server.received_requests().await.unwrap().len(), asked);

    let nobody = Net::with_stand_in("127.0.0.1:9".parse().unwrap()).unwrap();
    let small = covers::load(&nobody, &covers, &picture, 128).await;
    assert_eq!(small.unwrap(), "bytes");
    covers::keep_only(&covers, Vec::new()).await;
    assert!(covers::load(&nobody, &covers, &picture, 128).await.is_err());
}

fn playlist_page(rows: std::ops::Range<u32>, total: &str, next: Option<&str>) -> Value {
    let mut rows: Vec<_> = rows.map(row).collect();
    rows.extend(next.map(more));
    let shelf = json!({"musicPlaylistShelfRenderer": {"contents": rows}});
    let suggested = json!({"musicShelfRenderer": {
        "title": {"runs": [{"text": "Suggestions"}]},
        "contents": [row(900)],
    }});
    let header = json!({"musicResponsiveHeaderRenderer": {
        "title": {"runs": [{"text": "A list"}]},
        "secondSubtitle": {"runs": [{"text": total}]},
    }});
    json!({"contents": {"twoColumnBrowseResultsRenderer": {
        "tabs": [{"tabRenderer": {"content": {"sectionListRenderer": {"contents": [header]}}}}],
        "secondaryContents": {"sectionListRenderer": {"contents": [shelf, suggested]}},
    }}})
}

fn row(number: u32) -> Value {
    let title = json!({"text": {"runs": [{
        "text": format!("Song {number}"),
        "navigationEndpoint": {"watchEndpoint": {"videoId": format!("{number:011}")}},
    }]}});
    json!({"musicResponsiveListItemRenderer": {
        "playlistItemData": {"videoId": format!("{number:011}")},
        "flexColumns": [{"musicResponsiveListItemFlexColumnRenderer": title}],
    }})
}

fn more(token: &str) -> Value {
    json!({"continuationItemRenderer": {"continuationEndpoint": {
        "continuationCommand": {"token": token},
    }}})
}

fn more_rows(rows: Vec<Value>) -> Value {
    let action = json!({"appendContinuationItemsAction": {"continuationItems": rows}});
    json!({"onResponseReceivedActions": [action]})
}

async fn serve_more(server: &MockServer, token: &str, body: Value) {
    Mock::given(path("/music.youtube.com/youtubei/v1/browse"))
        .and(body_partial_json(json!({"continuation": token})))
        .respond_with(answer(body))
        .mount(server)
        .await;
}

#[tokio::test]
async fn a_whole_list_says_how_many_songs_youtube_hides() {
    let list = link("VLPLabc");
    let unknown = json!({"somethingNewRenderer": {}});
    let second = |extra: &[Value]| {
        let rows = (100..150).map(row).chain(extra.iter().cloned());
        more_rows(rows.collect())
    };
    for (total, rest, count, hidden) in [
        ("150 songs", second(&[]), 150, Some(0)),
        ("1,150 songs", second(&[]), 150, Some(1_000)),
        ("140 songs", second(&[]), 150, Some(0)),
        ("many", second(&[]), 150, None),
        ("150 songs", second(&[unknown]), 150, None),
        ("100 songs", more_rows(Vec::new()), 100, None),
    ] {
        let (server, tube) = guest(Place::default()).await;
        let first = playlist_page(0..100, total, Some("second"));
        serve_page(&server, list.id.as_str(), first).await;
        serve_more(&server, "second", rest).await;
        let found = tube.whole_list(&list).await.unwrap();
        assert_eq!(
            (found.songs.len(), found.hidden),
            (count, hidden),
            "{total}"
        );
        assert_eq!(found.about.title, "A list");
    }

    let (server, tube) = guest(Place::default()).await;
    let first = playlist_page(0..100, "150 songs", Some("second"));
    serve_page(&server, list.id.as_str(), first).await;
    let refused = ResponseTemplate::new(500);
    Mock::given(body_partial_json(json!({"continuation": "second"})))
        .respond_with(refused)
        .mount(&server)
        .await;
    assert!(tube.whole_list(&list).await.is_err());
}
