use std::{
    collections::HashMap,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};
use serenade_core::{
    Token, VideoId,
    listen::{ListenService, Track},
};
use serenade_net::Net;
use serenade_services::{JoinError, LastFmKeys, ListenAccounts, ScrobblePace, Scrobbler};
use serenade_store::{Secrets, Store};
use tempfile::TempDir;
use url::form_urlencoded;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{body_string_contains, header, method, path, query_param},
};

const LAST_FM: &str = "/ws.audioscrobbler.com/2.0/";
const BRAINZ: &str = "/api.listenbrainz.org/1";
const PATIENCE: Duration = Duration::from_secs(20);
const SHORT_WHILE: Duration = Duration::from_millis(150);

struct Rig {
    server: MockServer,
    folder: TempDir,
}

type Fields = HashMap<String, String>;

fn track(title: &str) -> Track {
    Track {
        id: VideoId::parse("gAjR4_CbPpQ").unwrap(),
        title: title.into(),
        artists: vec!["Band".into(), "Guest".into()],
        album: Some("Album".into()),
        length: Some(Duration::from_secs(200)),
    }
}

fn good() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({ "status": "ok" }))
}

fn last_fm_error(status: u16, error: u32) -> ResponseTemplate {
    let answer = json!({ "error": error, "message": "no" });
    ResponseTemplate::new(status).set_body_json(answer)
}

impl Rig {
    async fn new() -> Self {
        Self {
            server: MockServer::start().await,
            folder: tempfile::tempdir().unwrap(),
        }
    }

    async fn everybody_answers(&self) {
        let session = json!({ "session": { "name": "anna", "key": "session-key" } });
        self.last_fm("auth.getToken", json!({ "token": "asked" }))
            .await;
        self.last_fm("auth.getSession", session).await;
        let owner = json!({ "valid": true, "user_name": "anna_b" });
        self.brainz("GET", "/validate-token", owner).await;
        self.brainz(
            "POST",
            "/submit-listens",
            json!({ "recording_msid": "name" }),
        )
        .await;
        self.brainz("POST", "/feedback/recording-feedback", json!({}))
            .await;
        let last_fm = Mock::given(method("POST")).and(path(LAST_FM));
        last_fm
            .respond_with(good())
            .with_priority(9)
            .mount(&self.server)
            .await;
    }

    async fn last_fm(&self, name: &str, answer: Value) {
        Mock::given(path(LAST_FM))
            .and(query_param("method", name))
            .respond_with(ResponseTemplate::new(200).set_body_json(answer))
            .mount(&self.server)
            .await;
    }

    async fn brainz(&self, verb: &str, place: &str, answer: Value) {
        Mock::given(method(verb))
            .and(path(format!("{BRAINZ}{place}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(answer))
            .with_priority(9)
            .mount(&self.server)
            .await;
    }

    async fn refuses(&self, place: &str, words: &str, times: u64, answer: ResponseTemplate) {
        Mock::given(path(place))
            .and(body_string_contains(words))
            .respond_with(answer)
            .up_to_n_times(times)
            .with_priority(1)
            .mount(&self.server)
            .await;
    }

    fn open(&self) -> Scrobbler {
        let net = Net::with_stand_in(*self.server.address()).unwrap();
        let (store, _) = Store::open(&self.folder.path().join("serenade.db")).unwrap();
        let keys = LastFmKeys {
            key: "app-key".into(),
            secret: Token::new("app-secret"),
        };
        let pace = ScrobblePace {
            waits: [Duration::from_millis(60); 3],
            between_asks: Duration::from_millis(30),
            longest_ask: Duration::from_secs(5),
        };
        let secrets = Secrets::new(self.folder.path().join("secrets"));
        Scrobbler::open(net, store, secrets, Some(keys), pace)
    }

    async fn joined(&self) -> Scrobbler {
        self.everybody_answers().await;
        let scrobbler = self.open();
        scrobbler.join_last_fm().await.unwrap();
        scrobbler.join_listenbrainz(" token ").await.unwrap();
        shows(&scrobbler, |view| view.known.len() == 2).await;
        scrobbler
    }

    async fn sent_to_last_fm(&self, name: &str) -> Vec<Fields> {
        let requests = self.server.received_requests().await.unwrap();
        let posts = requests.iter().filter(|it| it.url.path() == LAST_FM);
        posts
            .map(|post| form_urlencoded::parse(&post.body).into_owned().collect())
            .filter(|fields: &Fields| fields.get("method").is_some_and(|it| it == name))
            .collect()
    }

    async fn sent_to_brainz(&self, place: &str) -> Vec<Value> {
        let requests = self.server.received_requests().await.unwrap();
        let place = format!("{BRAINZ}{place}");
        let posts = requests.iter().filter(|it| it.url.path() == place);
        posts
            .map(|post| serde_json::from_slice(&post.body).unwrap())
            .collect()
    }

    async fn listens_at_brainz(&self) -> Vec<String> {
        let sent = self.sent_to_brainz("/submit-listens").await;
        let listens = sent.iter().filter(|it| it["listen_type"] != "playing_now");
        let listens = listens.flat_map(|it| it["payload"].as_array().unwrap());
        listens
            .map(|it| it["track_metadata"]["track_name"].as_str().unwrap().into())
            .collect()
    }
}

async fn shows(scrobbler: &Scrobbler, wanted: impl FnMut(&ListenAccounts) -> bool) {
    let mut view = scrobbler.view();
    let shown = tokio::time::timeout(PATIENCE, view.wait_for(wanted)).await;
    assert!(shown.is_ok(), "the accounts do not become as expected");
}

async fn until<F: Future<Output = bool>>(what: &str, is_so: impl Fn() -> F) {
    let look = async {
        while !is_so().await {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(PATIENCE, look).await.expect(what);
}

#[tokio::test]
async fn a_sign_in_in_the_browser_is_waited_for_and_kept() {
    let rig = Rig::new().await;
    Mock::given(query_param("method", "auth.getSession"))
        .respond_with(last_fm_error(403, 14))
        .up_to_n_times(2)
        .with_priority(1)
        .mount(&rig.server)
        .await;
    rig.everybody_answers().await;
    let scrobbler = rig.open();
    let page = scrobbler.join_last_fm().await.unwrap();
    assert_eq!(
        page.as_str(),
        "https://www.last.fm/api/auth/?api_key=app-key&token=asked"
    );
    assert!(scrobbler.view().borrow().waits_for_browser);
    shows(&scrobbler, |view| !view.waits_for_browser).await;
    drop(scrobbler);
    let known = rig.open().view().borrow().known.clone();
    assert_eq!(known[&ListenService::LastFm].name, "anna");
}

#[tokio::test]
async fn a_wrong_token_is_not_kept() {
    let rig = Rig::new().await;
    rig.brainz("GET", "/validate-token", json!({ "valid": false }))
        .await;
    let scrobbler = rig.open();
    for token in ["wrong", "", "two words", "ä"] {
        let refused = scrobbler.join_listenbrainz(token).await;
        assert!(matches!(refused, Err(JoinError::NotAccepted)), "{token}");
    }
    assert!(scrobbler.view().borrow().known.is_empty());
}

#[tokio::test]
async fn both_websites_hear_what_plays_what_counts_and_what_is_loved() {
    let rig = Rig::new().await;
    let scrobbler = rig.joined().await;
    scrobbler.tell_playing(track("One"));
    until("the song that plays", || async {
        rig.sent_to_brainz("/submit-listens").await.len() == 1
            && rig.sent_to_last_fm("track.updateNowPlaying").await.len() == 1
    })
    .await;
    tokio::time::sleep(SHORT_WHILE).await;
    let since = Instant::now()
        .checked_sub(Duration::from_secs(100))
        .unwrap();
    scrobbler.add_listen(track("One"), since);
    scrobbler.love(track("One"), true);
    until("the love", || async {
        rig.sent_to_last_fm("track.love").await.len() == 1
            && rig
                .sent_to_brainz("/feedback/recording-feedback")
                .await
                .len()
                == 1
    })
    .await;

    let listen = &rig.sent_to_last_fm("track.scrobble").await[0];
    assert_eq!(listen["artist[0]"], "Band");
    assert_eq!(listen["track[0]"], "One");
    assert_eq!(listen["album[0]"], "Album");
    assert_eq!(listen["duration[0]"], "200");
    assert_eq!(listen["sk"], "session-key");
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let started: u64 = listen["timestamp[0]"].parse().unwrap();
    assert!((95..=110).contains(&(now.as_secs() - started)));

    let sent = rig.sent_to_brainz("/submit-listens").await;
    assert_eq!(sent[0]["payload"][0].get("listened_at"), None);
    let about = &sent[1]["payload"][0]["track_metadata"];
    assert_eq!(sent[1]["payload"][0]["listened_at"], started);
    assert_eq!(about["artist_name"], "Band, Guest");
    assert_eq!(about["release_name"], "Album");
    assert_eq!(about["additional_info"]["duration_ms"], 200_000);
    let love = &rig.sent_to_brainz("/feedback/recording-feedback").await[0];
    assert_eq!(*love, json!({ "recording_msid": "name", "score": 1 }));
    let requests = rig.server.received_requests().await.unwrap();
    let brainz = requests
        .iter()
        .filter(|it| it.url.path().starts_with(BRAINZ));
    assert!(
        brainz
            .into_iter()
            .all(|it| it.headers["authorization"] == "Token token")
    );
}

#[tokio::test]
async fn listens_made_offline_arrive_later_in_order_and_once() {
    let rig = Rig::new().await;
    let scrobbler = rig.joined().await;
    let busy = ResponseTemplate::new(503);
    rig.refuses(LAST_FM, "track.scrobble", 3, busy.clone())
        .await;
    rig.refuses(&format!("{BRAINZ}/submit-listens"), "single", 1, busy)
        .await;
    scrobbler.add_listen(track("One"), Instant::now());
    drop(scrobbler);
    let scrobbler = rig.open();
    for title in ["Two", "Three"] {
        scrobbler.add_listen(track(title), Instant::now());
    }
    let titles = || async {
        let sent = rig.sent_to_last_fm("track.scrobble").await;
        let last = sent.last().cloned().unwrap_or_default();
        let titles = (0..3).filter_map(|place| last.get(&format!("track[{place}]")).cloned());
        (sent.len(), titles.collect::<Vec<_>>())
    };
    until("everything", || async {
        let (sent, titles) = titles().await;
        sent > 3 && titles.last().is_some_and(|title| title == "Three")
    })
    .await;
    until("the other website", || async {
        rig.listens_at_brainz()
            .await
            .last()
            .is_some_and(|it| it == "Three")
    })
    .await;
    tokio::time::sleep(SHORT_WHILE).await;
    let calls = rig.sent_to_last_fm("track.scrobble").await.len();
    tokio::time::sleep(SHORT_WHILE).await;
    assert_eq!(rig.sent_to_last_fm("track.scrobble").await.len(), calls);
}

#[tokio::test]
async fn a_revoked_sign_in_asks_again_and_loses_nothing() {
    let rig = Rig::new().await;
    let scrobbler = rig.joined().await;
    rig.refuses(LAST_FM, "track.scrobble", 1, last_fm_error(403, 9))
        .await;
    scrobbler.add_listen(track("One"), Instant::now());
    let is_over = |view: &ListenAccounts, service| view.known[&service].is_over;
    shows(&scrobbler, |view| is_over(view, ListenService::LastFm)).await;
    scrobbler.add_listen(track("Two"), Instant::now());
    tokio::time::sleep(SHORT_WHILE).await;
    assert_eq!(rig.sent_to_last_fm("track.scrobble").await.len(), 1);
    assert!(!is_over(
        &scrobbler.view().borrow(),
        ListenService::ListenBrainz
    ));
    scrobbler.join_last_fm().await.unwrap();
    until("both listens", || async {
        let sent = rig.sent_to_last_fm("track.scrobble").await;
        sent.last().unwrap().get("track[1]").map(String::as_str) == Some("Two")
    })
    .await;
}

#[tokio::test]
async fn one_bad_listen_does_not_hold_up_the_others() {
    let rig = Rig::new().await;
    let scrobbler = rig.joined().await;
    let place = format!("{BRAINZ}/submit-listens");
    rig.refuses(&place, "Bad", u64::MAX, ResponseTemplate::new(400))
        .await;
    rig.refuses(&place, "First", 1, ResponseTemplate::new(503))
        .await;
    for title in ["First", "Bad", "Last"] {
        scrobbler.add_listen(track(title), Instant::now());
    }
    until("the last one", || async {
        rig.listens_at_brainz()
            .await
            .last()
            .is_some_and(|it| it == "Last")
    })
    .await;
    tokio::time::sleep(SHORT_WHILE).await;
    let listens = rig.listens_at_brainz().await;
    assert_eq!(listens[listens.len() - 3..], ["First", "Bad", "Last"]);
}

#[tokio::test]
async fn a_song_that_does_not_play_is_loved_by_its_known_name() {
    let rig = Rig::new().await;
    let found = json!({ "recording_mbid": "known" });
    rig.brainz("GET", "/metadata/lookup/", found).await;
    let scrobbler = rig.joined().await;
    scrobbler.love(track("One"), false);
    let place = "/feedback/recording-feedback";
    until("the feedback", || async {
        !rig.sent_to_brainz(place).await.is_empty()
    })
    .await;
    let sent = rig.sent_to_brainz(place).await;
    assert_eq!(sent, [json!({ "recording_mbid": "known", "score": 0 })]);
}

#[tokio::test]
async fn private_mode_sends_nothing_not_even_what_waits() {
    let rig = Rig::new().await;
    let scrobbler = rig.joined().await;
    rig.refuses(LAST_FM, "track.scrobble", 1, last_fm_error(200, 16))
        .await;
    scrobbler.add_listen(track("Before"), Instant::now());
    until("the first try", || async {
        rig.sent_to_last_fm("track.scrobble").await.len() == 1
    })
    .await;
    scrobbler.be_private(true);
    scrobbler.tell_playing(track("Secret"));
    scrobbler.add_listen(track("Secret"), Instant::now());
    scrobbler.love(track("Secret"), true);
    tokio::time::sleep(SHORT_WHILE * 2).await;
    assert_eq!(rig.sent_to_last_fm("track.scrobble").await.len(), 1);
    scrobbler.be_private(false);
    until("what waited", || async {
        rig.sent_to_last_fm("track.scrobble").await.len() == 2
    })
    .await;
    tokio::time::sleep(SHORT_WHILE).await;
    let requests = rig.server.received_requests().await.unwrap();
    let has_secret = |body: &[u8]| String::from_utf8_lossy(body).contains("Secret");
    assert!(!requests.iter().any(|request| has_secret(&request.body)));
}

#[tokio::test]
async fn whoever_leaves_takes_the_waiting_listens_along() {
    let rig = Rig::new().await;
    let scrobbler = rig.joined().await;
    rig.refuses(LAST_FM, "track.scrobble", 1, last_fm_error(403, 9))
        .await;
    scrobbler.add_listen(track("One"), Instant::now());
    shows(&scrobbler, |view| {
        view.known[&ListenService::LastFm].is_over
    })
    .await;
    scrobbler.leave(ListenService::LastFm);
    assert_eq!(scrobbler.view().borrow().known.len(), 1);
    scrobbler.join_last_fm().await.unwrap();
    shows(&scrobbler, |view| view.known.len() == 2).await;
    tokio::time::sleep(SHORT_WHILE).await;
    assert_eq!(rig.sent_to_last_fm("track.scrobble").await.len(), 1);
}

#[tokio::test]
async fn a_build_without_a_key_does_not_offer_last_fm() {
    let folder = tempfile::tempdir().unwrap();
    let (store, _) = Store::open(&folder.path().join("serenade.db")).unwrap();
    let secrets = Secrets::new(folder.path().to_owned());
    let pace = ScrobblePace::default();
    let scrobbler = Scrobbler::open(Net::new().unwrap(), store, secrets, None, pace);
    assert!(!scrobbler.view().borrow().offers_last_fm);
    let refused = scrobbler.join_last_fm().await;
    assert!(matches!(refused, Err(JoinError::NotAccepted)));
}

#[tokio::test]
async fn the_app_says_who_it_is() {
    let rig = Rig::new().await;
    let _scrobbler = rig.joined().await;
    let named = Mock::given(header("user-agent", "nobody")).respond_with(good());
    named.expect(0).mount(&rig.server).await;
    let requests = rig.server.received_requests().await.unwrap();
    let agents = requests.iter().map(|it| it.headers["user-agent"].to_str());
    assert!(
        agents
            .into_iter()
            .all(|it| it.unwrap().starts_with("Serenade/"))
    );
}
