use std::{sync::Arc, time::Duration};

use serde_json::{Value, json};
use serenade_core::{
    VideoId,
    account::Marks,
    catalogue::{Named, Song, SongKind},
    lyrics::{Lyrics, LyricsSource, LyricsText, Shift},
};
use serenade_innertube::{Place, Tube, TubeError};
use serenade_net::{Net, NetError};
use serenade_services::LyricsFinder;
use serenade_store::Store;
use tempfile::TempDir;
use wiremock::{
    Mock, MockServer, Request, ResponseTemplate,
    matchers::{body_partial_json, path, query_param},
};

const SONG: &str = "abcdefghijk";
const LYRICS_PAGE: &str = "MPLYt_test-1";
const TIMED: &str = "[00:01.00]from the other side";

struct Rig {
    server: MockServer,
    finder: LyricsFinder,
    _folder: TempDir,
}

fn song() -> Song {
    let named = |name: &str| Named {
        name: name.to_owned(),
        page: None,
    };
    Song {
        id: VideoId::parse(SONG).unwrap(),
        title: "One Song (feat. Other)".to_owned(),
        artists: vec![named("Some Band"), named("Other")],
        album: Some(named("One Album")),
        duration: Some(Duration::from_secs(200)),
        cover: None,
        kind: SongKind::Song,
        explicit: false,
        playable: true,
        note: None,
        counterpart: None,
        marks: Marks::default(),
    }
}

fn record(title: &str, seconds: f64, synced: Option<&str>) -> Value {
    json!({
        "id": 1, "trackName": title, "artistName": "Some Band", "albumName": "One Album",
        "duration": seconds, "instrumental": false, "hasWordSync": false,
        "plainLyrics": "plain from the other side", "syncedLyrics": synced, "lyricsfile": null,
    })
}

fn model(model: Value) -> Value {
    json!({"contents": {"elementRenderer": {"newElement": {"type": {"componentType": {
        "model": model
    }}}}}})
}

fn official(lines: Value) -> Value {
    model(json!({"timedLyricsModel": {"lyricsData": {"timedLyricsData": lines}}}))
}

fn official_plain() -> Value {
    official(json!([{"lyricLine": "official"}]))
}

fn official_none() -> Value {
    model(json!({"musicMessageModel": {"text": "Lyrics not available"}}))
}

impl Rig {
    async fn new(official: Value) -> Self {
        let server = MockServer::start().await;
        let answers = [
            (
                "visitor_id",
                json!({"responseContext": {"visitorData": "v"}}),
            ),
            (
                "next",
                json!({"contents": {"tabs": [{"tabRenderer": {"endpoint": {
                    "browseEndpoint": {"browseId": LYRICS_PAGE}
                }}}]}}),
            ),
        ];
        for (name, answer) in answers {
            for host in ["www.youtube.com", "music.youtube.com"] {
                Mock::given(path(format!("/{host}/youtubei/v1/{name}")))
                    .respond_with(ResponseTemplate::new(200).set_body_json(&answer))
                    .mount(&server)
                    .await;
            }
        }
        Mock::given(path("/music.youtube.com/youtubei/v1/browse"))
            .and(body_partial_json(json!({
                "browseId": LYRICS_PAGE,
                "context": {"client": {"clientName": "ANDROID_MUSIC"}},
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(official))
            .mount(&server)
            .await;
        let folder = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(&folder.path().join("serenade.db")).unwrap();
        let net = Net::with_stand_in(*server.address()).unwrap();
        let tube = Arc::new(Tube::new(net, Place::default(), None));
        Self {
            server,
            finder: LyricsFinder::new(tube, store),
            _folder: folder,
        }
    }

    async fn lrclib(&self, name: &str, answer: ResponseTemplate) {
        Mock::given(path(format!("/lrclib.net/api/{name}")))
            .respond_with(answer)
            .mount(&self.server)
            .await;
    }

    async fn lrclib_has(&self, records: &[Value]) {
        self.lrclib("get", ResponseTemplate::new(404)).await;
        let answer = ResponseTemplate::new(200).set_body_json(records);
        self.lrclib("search", answer).await;
    }

    async fn asked(&self, part: &str) -> Vec<Request> {
        let requests = self.server.received_requests().await.unwrap();
        let mut asked = requests;
        asked.retain(|request| request.url.path().contains(part));
        asked
    }

    async fn find(&self, may_ask_lrclib: bool) -> Result<Option<Lyrics>, TubeError> {
        let found = self.finder.find(&song(), None, may_ask_lrclib).await?;
        Ok(found.lyrics)
    }
}

fn first_line(lyrics: Option<Lyrics>) -> Option<(LyricsSource, bool, String)> {
    let lyrics = lyrics?;
    let is_timed = lyrics.text.is_timed();
    let line = match lyrics.text {
        LyricsText::Timed(lines) => lines[0].text.clone(),
        LyricsText::Plain(lines) => lines[0].clone(),
        LyricsText::Instrumental => String::new(),
    };
    Some((lyrics.source, is_timed, line))
}

#[tokio::test]
async fn official_times_are_enough() {
    let lines = json!([{
        "lyricLine": "official",
        "cueRange": {"startTimeMilliseconds": "1000", "endTimeMilliseconds": "2000"},
    }]);
    let rig = Rig::new(official(lines)).await;
    let found = first_line(rig.find(true).await.unwrap());
    assert_eq!(
        found,
        Some((LyricsSource::YouTube, true, "official".into()))
    );
    assert_eq!(rig.asked("lrclib").await.len(), 0);
    rig.find(true).await.unwrap();
    assert_eq!(
        rig.asked("browse").await.len(),
        1,
        "the second time it is kept"
    );
}

#[tokio::test]
async fn times_from_lrclib_win_over_official_plain_text() {
    let rig = Rig::new(official_plain()).await;
    let answer = ResponseTemplate::new(200).set_body_json(record("One Song", 201.0, Some(TIMED)));
    rig.lrclib("get", answer).await;
    let before = first_line(rig.find(false).await.unwrap());
    assert_eq!(
        before,
        Some((LyricsSource::YouTube, false, "official".into()))
    );
    assert_eq!(rig.asked("lrclib").await.len(), 0, "the switch is off");
    let after = first_line(rig.find(true).await.unwrap());
    let expected = (LyricsSource::Lrclib, true, "from the other side".into());
    assert_eq!(after, Some(expected));
    let asked = &rig.asked("lrclib").await[0];
    let app = asked.headers["user-agent"].to_str().unwrap();
    assert!(app.starts_with("Serenade/") && app.contains("https://github.com/"));
    let sent: Vec<_> = asked.url.query_pairs().into_owned().collect();
    let expected = [
        ("track_name", "One Song"),
        ("artist_name", "Some Band"),
        ("duration", "200"),
        ("album_name", "One Album"),
    ];
    assert_eq!(sent, expected.map(|(k, v)| (k.to_owned(), v.to_owned())));
}

#[tokio::test]
async fn only_the_same_song_with_the_same_length_counts() {
    let rig = Rig::new(official_none()).await;
    rig.lrclib_has(&[
        record("One Song", 203.0, Some(TIMED)),
        record("Another Song", 200.0, Some(TIMED)),
        record("One Song", 202.0, None),
    ])
    .await;
    let found = first_line(rig.find(true).await.unwrap());
    let expected = (
        LyricsSource::Lrclib,
        false,
        "plain from the other side".into(),
    );
    assert_eq!(found, Some(expected));
}

#[tokio::test]
async fn a_song_without_lyrics_is_asked_for_once_a_day() {
    let rig = Rig::new(official_none()).await;
    rig.lrclib_has(&[]).await;
    assert_eq!(rig.find(true).await.unwrap(), None);
    assert_eq!(rig.find(true).await.unwrap(), None);
    assert_eq!(rig.asked("lrclib").await.len(), 2, "one get, one search");
    assert_eq!(rig.asked("browse").await.len(), 1);
}

#[tokio::test]
async fn lrclib_is_left_alone_when_it_asks_for_a_pause() {
    let rig = Rig::new(official_plain()).await;
    let busy = ResponseTemplate::new(429).insert_header("retry-after", "30");
    rig.lrclib("get", busy).await;
    for _ in 0..3 {
        let found = first_line(rig.find(true).await.unwrap());
        assert_eq!(
            found,
            Some((LyricsSource::YouTube, false, "official".into()))
        );
    }
    assert_eq!(rig.asked("lrclib").await.len(), 1);
    let refused = rig.finder.search("one song").await;
    let Err(NetError::RateLimited { retry_after }) = refused else {
        panic!("{refused:?} should name the pause");
    };
    assert!(retry_after.unwrap() > Duration::from_secs(35));
}

#[tokio::test]
async fn a_chosen_text_and_its_shift_stay() {
    let rig = Rig::new(official_plain()).await;
    let answer = json!([record("One Song", 90.0, Some(TIMED))]);
    Mock::given(path("/lrclib.net/api/search"))
        .and(query_param("q", "my words"))
        .respond_with(ResponseTemplate::new(200).set_body_json(answer))
        .mount(&rig.server)
        .await;
    let matches = rig.finder.search("my words").await.unwrap();
    assert_eq!(matches[0].length, Some(Duration::from_secs(90)));
    let id = song().id;
    rig.finder.choose(&id, &matches[0].lyrics);
    rig.finder.shift(&id, Shift::from_ms(-250));
    let found = rig.finder.find(&song(), None, false).await.unwrap();
    assert!(found.is_chosen);
    assert_eq!(found.shift.ms(), -250);
    assert_eq!(found.lyrics.as_ref(), Some(&matches[0].lyrics));
    assert_eq!(rig.asked("browse").await.len(), 0);
    rig.finder.start_over(&id);
    let found = rig.finder.find(&song(), None, false).await.unwrap();
    assert_eq!((found.is_chosen, found.shift.ms()), (false, 0));
}

#[tokio::test]
async fn an_episode_has_no_lyrics_and_asks_nobody() {
    let rig = Rig::new(official_plain()).await;
    let episode = Song {
        kind: SongKind::Episode,
        ..song()
    };
    let found = rig.finder.find(&episode, None, true).await.unwrap();
    assert_eq!(found.lyrics, None);
    assert!(rig.server.received_requests().await.unwrap().is_empty());
}
