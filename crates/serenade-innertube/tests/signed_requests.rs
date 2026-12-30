use std::sync::Arc;

use serde_json::{Value, json};
use serenade_core::{
    Cookie, PageId, PlaylistId, SecretUrl, Token, VideoId,
    account::{Opinion, Visibility, Wish},
    catalogue::PageLink,
    provider::Purpose,
};
use serenade_innertube::{
    Added, CookieJar, Login, NewPlaylist, Place, PlaylistEdit, Session, Tube, TubeError, history,
    request::catalogue::SearchFilter,
};
use serenade_net::Net;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{body_partial_json, body_string, header, header_exists, method, path, query_param},
};

const API: &str = "/music.youtube.com/youtubei/v1";
const RENEWAL: &str = "/accounts.youtube.com/RotateCookies";

fn login() -> Arc<Login> {
    let cookie = |name: &str, value: &str| Cookie {
        name: name.into(),
        value: Token::new(value),
        domain: ".youtube.com".into(),
        path: "/".into(),
    };
    Login::new(CookieJar::new(vec![
        cookie("SAPISID", "planted-secret"),
        cookie("SIDTS", "old"),
    ]))
}

fn not_there() -> Value {
    json!({"microformat": {"microformatDataRenderer": {"noindex": true}}})
}

async fn signed_in() -> (MockServer, Tube, Session) {
    let server = MockServer::start().await;
    let net = Net::with_stand_in(*server.address()).unwrap();
    let session = Session::new(login());
    let tube = Tube::new(net, Place::default(), Some(session.clone()));
    (server, tube, session)
}

fn song() -> VideoId {
    VideoId::parse("gAjR4_CbPpQ").unwrap()
}

fn answers(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

fn asks(endpoint: &str) -> wiremock::MockBuilder {
    Mock::given(method("POST")).and(path(format!("{API}/{endpoint}")))
}

fn renewal() -> ResponseTemplate {
    ResponseTemplate::new(200).append_header("set-cookie", "SIDTS=new; Domain=.youtube.com; Path=/")
}

#[tokio::test]
async fn the_player_request_is_signed_and_carries_the_timestamp() {
    let (server, tube, session) = signed_in().await;
    asks("player")
        .and(header("cookie", "SAPISID=planted-secret; SIDTS=old"))
        .and(header("x-goog-authuser", "0"))
        .and(header("x-origin", "https://music.youtube.com"))
        .and(header("x-youtube-client-name", "67"))
        .and(header_exists("authorization"))
        .and(body_partial_json(json!({
            "videoId": "gAjR4_CbPpQ",
            "context": {"client": {"clientName": "WEB_REMIX", "hl": "en"}},
            "playbackContext": {"contentPlaybackContext": {"signatureTimestamp": 20732}},
        })))
        .respond_with(answers(json!({"playabilityStatus": {"status": "OK"}})))
        .expect(1)
        .mount(&server)
        .await;
    let answer = tube
        .account_player(&session, &song(), Some(20732), Purpose::Play)
        .await
        .unwrap();
    assert_eq!(answer.status, "OK");
}

#[tokio::test]
async fn a_brand_channel_is_named_in_the_request() {
    let (server, tube, session) = signed_in().await;
    asks("account/account_menu")
        .and(header("x-goog-authuser", "1"))
        .and(header("x-goog-pageid", "1234"))
        .respond_with(answers(json!({"activeAccountHeaderRenderer": {
            "accountName": {"runs": [{"text": "Band"}]},
        }})))
        .expect(1)
        .mount(&server)
        .await;
    let band = session.as_channel(1, Some("1234".into()));
    let channel = tube.active_channel(&band).await.unwrap();
    assert_eq!((channel.name.as_str(), channel.auth_user), ("Band", 1));
}

#[tokio::test]
async fn a_strange_list_of_channels_still_leaves_the_one_in_use() {
    let (server, tube, session) = signed_in().await;
    asks("account/accounts_list")
        .respond_with(answers(json!({"actions": []})))
        .expect(1)
        .mount(&server)
        .await;
    asks("account/account_menu")
        .respond_with(answers(json!({"activeAccountHeaderRenderer": {
            "accountName": {"runs": [{"text": "Main"}]},
        }})))
        .expect(1)
        .mount(&server)
        .await;
    let channels = tube.channels(&session).await.unwrap();
    assert_eq!(channels.len(), 1);
    assert!(channels[0].is_selected && channels[0].name == "Main");
}

#[tokio::test]
async fn a_play_reaches_the_account_it_was_started_with() {
    let (server, tube, session) = signed_in().await;
    asks("player")
        .respond_with(answers(json!({
            "playabilityStatus": {"status": "UNPLAYABLE"},
            "playbackTracking": {"videostatsPlaybackUrl": {
                "baseUrl": "https://s.youtube.com/api/stats/playback?docid=gAjR4_CbPpQ",
            }},
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/s.youtube.com/api/stats/playback"))
        .and(query_param("docid", "gAjR4_CbPpQ"))
        .and(query_param("ver", "2"))
        .and(query_param("c", "WEB_REMIX"))
        .and(header("cookie", "SAPISID=planted-secret; SIDTS=old"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    tube.use_session(None);
    history::record(&tube, &session, &song()).await.unwrap();
}

#[tokio::test]
async fn a_play_is_never_sent_to_another_host() {
    let (_server, tube, session) = signed_in().await;
    let url = SecretUrl::new("https://r1.googlevideo.com/x".parse().unwrap());
    let refused = history::record_at(&tube, &session, &url).await;
    assert!(matches!(refused, Err(TubeError::CookiesRefused(_))));
}

#[tokio::test]
async fn refused_cookies_are_renewed_once_and_used_again() {
    let (server, tube, session) = signed_in().await;
    asks("like/like")
        .and(header("cookie", "SAPISID=planted-secret; SIDTS=old"))
        .respond_with(ResponseTemplate::new(401))
        .expect(1)
        .mount(&server)
        .await;
    asks("like/like")
        .and(header("cookie", "SAPISID=planted-secret; SIDTS=new"))
        .and(body_partial_json(
            json!({"target": {"videoId": "gAjR4_CbPpQ"}}),
        ))
        .respond_with(
            answers(json!({})).append_header("set-cookie", "SIDCC=x; Domain=.youtube.com"),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path(RENEWAL))
        .and(header("cookie", "SAPISID=planted-secret; SIDTS=old"))
        .and(body_string(r#"[000,"-0000000000000000000"]"#))
        .respond_with(renewal())
        .expect(1)
        .mount(&server)
        .await;
    let wish = Wish::Opinion {
        song: song(),
        opinion: Opinion::Liked,
    };
    tube.fulfil(&session, &wish).await.unwrap();
    assert!(!session.login().is_over());
    assert!(session.login().jar().has("SIDCC"));
}

#[tokio::test]
async fn a_sign_in_that_cannot_be_renewed_is_over_and_guests_go_on() {
    let (server, tube, session) = signed_in().await;
    let page = json!({"contents": {"sectionListRenderer": {"contents": []}}});
    asks("browse")
        .and(header_exists("authorization"))
        .respond_with(answers(json!({
            "responseContext": {"serviceTrackingParams": [{"params": [{"key": "logged_in", "value": "0"}]}]},
        })))
        .mount(&server)
        .await;
    asks("browse")
        .and(header("x-goog-visitor-id", "guest"))
        .respond_with(answers(page))
        .expect(2)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(path("/www.youtube.com/youtubei/v1/visitor_id"))
        .respond_with(answers(
            json!({"responseContext": {"visitorData": "guest"}}),
        ))
        .mount(&server)
        .await;
    Mock::given(path(RENEWAL))
        .respond_with(ResponseTemplate::new(401))
        .expect(1)
        .mount(&server)
        .await;
    let home = PageLink {
        id: PageId::fixed("FEmusic_home"),
        params: None,
    };
    for _ in 0..2 {
        assert!(tube.page(&home).await.unwrap().shelves.is_empty());
    }
    assert!(session.login().is_over());
    let own = tube.own_page(&PageId::fixed("FEmusic_history")).await;
    assert!(matches!(own, Err(TubeError::Expired)));
}

#[tokio::test]
async fn a_renewal_that_comes_too_soon_does_not_end_the_sign_in() {
    let (server, tube, session) = signed_in().await;
    Mock::given(path(RENEWAL))
        .respond_with(ResponseTemplate::new(429))
        .mount(&server)
        .await;
    let before = session.login().jar();
    assert!(tube.renew(session.login()).await.is_err());
    assert!(!session.login().is_over());
    assert_eq!(session.login().jar(), before);
}

#[tokio::test]
async fn a_lent_sign_in_is_left_to_the_borrower() {
    let (server, tube, session) = signed_in().await;
    Mock::given(path(RENEWAL))
        .respond_with(renewal())
        .expect(0)
        .mount(&server)
        .await;
    asks("browse")
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    let _loan = session.login().lend().unwrap();
    let own = tube.own_page(&PageId::fixed("FEmusic_history")).await;
    assert!(matches!(own, Err(TubeError::Expired)));
    assert!(!session.login().is_over());
}

#[tokio::test]
async fn private_searches_and_those_of_the_app_carry_no_account() {
    let (server, tube, _) = signed_in().await;
    asks("search")
        .and(header("x-goog-visitor-id", "guest"))
        .respond_with(answers(
            json!({"contents": {"sectionListRenderer": {"contents": []}}}),
        ))
        .expect(2)
        .mount(&server)
        .await;
    Mock::given(path("/www.youtube.com/youtubei/v1/visitor_id"))
        .respond_with(answers(
            json!({"responseContext": {"visitorData": "guest"}}),
        ))
        .mount(&server)
        .await;
    tube.look_up("asked by the app", SearchFilter::Songs)
        .await
        .unwrap();
    tube.be_private(true);
    tube.search("a secret", None).await.unwrap();
    let requests = server.received_requests().await.unwrap();
    assert!(requests.iter().all(|it| !it.headers.contains_key("cookie")));
}

#[tokio::test]
async fn youtube_does_not_learn_who_searches_it() {
    let (server, tube, _) = signed_in().await;
    let videos = json!({"contents": [{"itemSectionRenderer": {"contents": []}}]});
    Mock::given(path("/www.youtube.com/youtubei/v1/search"))
        .respond_with(answers(videos))
        .expect(1)
        .mount(&server)
        .await;
    let filter = Some(SearchFilter::YouTube);
    tube.search("a song", filter).await.unwrap();
    let requests = server.received_requests().await.unwrap();
    let search = requests.last().unwrap();
    for name in [
        "cookie",
        "authorization",
        "x-goog-authuser",
        "x-goog-visitor-id",
    ] {
        assert!(!search.headers.contains_key(name), "{name}");
    }
}

#[tokio::test]
async fn a_long_new_playlist_is_filled_in_parts() {
    let (server, tube, _) = signed_in().await;
    asks("playlist/create")
        .and(body_partial_json(json!({
            "title": "Loud", "description": "", "privacyStatus": "PRIVATE",
        })))
        .respond_with(answers(json!({"playlistId": "PLnew"})))
        .expect(1)
        .mount(&server)
        .await;
    asks("browse/edit_playlist")
        .and(body_partial_json(json!({"playlistId": "PLnew"})))
        .respond_with(answers(json!({"status": "STATUS_SUCCEEDED"})))
        .expect(2)
        .mount(&server)
        .await;
    let new = NewPlaylist {
        title: " <Loud> ".into(),
        description: String::new(),
        visibility: Visibility::Private,
        songs: vec![song(); 250],
    };
    let list = tube.create_playlist(&new).await.unwrap();
    assert_eq!(list.as_str(), "PLnew");
}

#[tokio::test]
async fn songs_that_are_there_already_are_asked_about() {
    let (server, tube, _) = signed_in().await;
    asks("browse/edit_playlist")
        .and(body_partial_json(json!({"actions": [
            {"action": "ACTION_ADD_VIDEO", "addedVideoId": "gAjR4_CbPpQ", "dedupeOption": "DEDUPE_OPTION_SKIP"},
        ]})))
        .respond_with(answers(json!({"status": "STATUS_SUCCEEDED"})))
        .with_priority(1)
        .mount(&server)
        .await;
    let again = json!({"buttonRenderer": {"command": {"playlistEditEndpoint": {"actions": [
        {"action": "ACTION_ADD_VIDEO", "addedVideoId": "gAjR4_CbPpQ", "dedupeOption": "DEDUPE_OPTION_SKIP"},
    ]}}}});
    let about_one = json!({"addToToastAction": {"item": {"notificationActionRenderer": {
        "actionButton": again,
        "responseText": {"runs": [{"text": "This track is already in the playlist"}]},
    }}}});
    let about_several = json!({"confirmDialogEndpoint": {"content": {"confirmDialogRenderer": {
        "confirmButton": again,
        "title": {"runs": [{"text": "Duplicates"}]},
    }}}});
    for question in [about_one, about_several] {
        asks("browse/edit_playlist")
            .respond_with(answers(
                json!({"status": "STATUS_FAILED", "actions": [question]}),
            ))
            .up_to_n_times(1)
            .expect(1)
            .mount(&server)
            .await;
    }
    let list = PlaylistId::parse("PL1").unwrap();
    let songs = [song()];
    let add = |even_twice| tube.add_to_playlist(&list, &songs, even_twice);
    assert_eq!(add(false).await.unwrap(), Added::SomeAreThere);
    assert_eq!(add(false).await.unwrap(), Added::SomeAreThere);
    assert_eq!(add(true).await.unwrap(), Added::All);
}

#[tokio::test]
async fn a_new_playlist_is_looked_for_until_youtube_shows_it() {
    let (server, tube, _) = signed_in().await;
    asks("playlist/create")
        .respond_with(answers(json!({"playlistId": "PLnew"})))
        .mount(&server)
        .await;
    asks("browse")
        .respond_with(answers(not_there()))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    asks("browse")
        .respond_with(answers(
            json!({"contents": {"singleColumnBrowseResultsRenderer": {
                "tabs": [{"tabRenderer": {"content": {"sectionListRenderer": {"contents": []}}}}],
            }}}),
        ))
        .mount(&server)
        .await;
    let page = |list: &PlaylistId| PageLink {
        id: list.page(),
        params: None,
    };
    let foreign = tube
        .page(&page(&PlaylistId::parse("PLother").unwrap()))
        .await;
    assert!(foreign.is_err());
    asks("browse")
        .respond_with(answers(not_there()))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    let new = NewPlaylist {
        title: "New".into(),
        description: String::new(),
        visibility: Visibility::Private,
        songs: Vec::new(),
    };
    let list = tube.create_playlist(&new).await.unwrap();
    assert!(tube.page(&page(&list)).await.is_ok());
}

#[tokio::test]
async fn a_refused_edit_says_why() {
    let (server, tube, _) = signed_in().await;
    asks("browse/edit_playlist")
        .and(body_partial_json(json!({"actions": [
            {"action": "ACTION_MOVE_VIDEO_BEFORE", "setVideoId": "A", "movedSetVideoIdSuccessor": "B"},
        ]})))
        .respond_with(answers(json!({
            "status": "STATUS_FAILED",
            "actions": [{"addToToastAction": {"item": {"notificationTextRenderer": {
                "responseText": {"runs": [{"text": "Playlist is full"}]},
            }}}}],
        })))
        .mount(&server)
        .await;
    let list = PlaylistId::parse("PL1").unwrap();
    let edit = PlaylistEdit::Move {
        entry: "A".into(),
        before: Some("B".into()),
    };
    let refused = tube.edit_playlist(&list, &[edit]).await;
    assert!(matches!(refused, Err(TubeError::Refused(why)) if why == "Playlist is full"));
}

#[test]
fn a_session_never_prints_its_cookies() {
    let session = Session::new(login());
    assert!(!format!("{session:?}").contains("planted-secret"));
}
