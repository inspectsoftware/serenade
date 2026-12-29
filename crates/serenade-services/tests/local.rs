use std::{
    net::TcpListener,
    sync::Arc,
    time::{Duration, Instant},
};

use futures_util::StreamExt;
use serde_json::{Value, json};
use serenade_core::{
    VideoId, Volume,
    account::Marks,
    broadcast::{Broadcast, Colours, Place},
    catalogue::{Named, Song, SongKind},
};
use serenade_services::{Door, LocalCommand, LocalConnection, LocalState};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    runtime::Handle,
    sync::watch,
    time::timeout,
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{self, Message},
};

const PATIENCE: Duration = Duration::from_secs(20);
const TOKEN: &str = "planted-token";

struct Rig {
    port: u16,
    broadcast: watch::Sender<Broadcast>,
    door: watch::Sender<Option<Door>>,
    connection: LocalConnection,
}

struct Answer {
    status: u16,
    head: String,
    body: Vec<u8>,
}

type Line = WebSocketStream<MaybeTlsStream<TcpStream>>;

fn song(id: &str, title: &str) -> Arc<Song> {
    let named = |name: &str| Named {
        name: name.into(),
        page: None,
    };
    Arc::new(Song {
        id: VideoId::parse(id).unwrap(),
        title: title.into(),
        artists: vec![named("Band"), named("Guest")],
        album: Some(named("Album")),
        duration: Some(Duration::from_secs(200)),
        cover: None,
        kind: SongKind::Song,
        explicit: false,
        playable: true,
        note: None,
        counterpart: None,
        marks: Marks::default(),
    })
}

fn playing() -> Broadcast {
    Broadcast {
        song: Some(song("gAjR4_CbPpQ", "One")),
        length: Some(Duration::from_secs(200)),
        place: Place {
            at: Duration::from_secs(50),
            when: Instant::now(),
            rate: 1.0,
        },
        is_playing: true,
        is_liked: true,
        volume: Volume::from(40),
        next: vec![song("K0HSD_i2DvA", "Two")],
        cover: Some(Arc::new(b"picture".to_vec())),
        colours: Colours {
            background: "#101010".into(),
            text: "#ffffff".into(),
            accent: "#ff0000".into(),
        },
        ..Broadcast::default()
    }
}

fn unused_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

impl Rig {
    async fn new() -> Self {
        let port = unused_port();
        let (broadcast, heard) = watch::channel(playing());
        let (door, wanted) = watch::channel(None);
        let connection = LocalConnection::open(&Handle::current(), heard, wanted);
        let mut rig = Self {
            port,
            broadcast,
            door,
            connection,
        };
        rig.open(port, TOKEN);
        rig.becomes(LocalState::Open { port }).await;
        rig
    }

    fn open(&self, port: u16, token: &str) {
        let token = token.to_owned();
        self.door.send_replace(Some(Door { port, token }));
    }

    async fn becomes(&mut self, wanted: LocalState) {
        let shown = self.connection.state.wait_for(|state| *state == wanted);
        let shown = timeout(PATIENCE, shown).await;
        assert!(shown.is_ok(), "never {wanted:?}");
    }

    async fn send(&self, first_line: &str, headers: &[&str], body: &str) -> Answer {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).await.unwrap();
        let mut text = format!("{first_line} HTTP/1.1\r\nConnection: close\r\n");
        for header in headers {
            text += &format!("{header}\r\n");
        }
        text += &format!("Content-Length: {}\r\n\r\n{body}", body.len());
        stream.write_all(text.as_bytes()).await.unwrap();
        let mut answer = Vec::new();
        let read = stream.read_to_end(&mut answer);
        timeout(PATIENCE, read).await.unwrap().unwrap();
        let end = answer.windows(4).position(|it| it == b"\r\n\r\n").unwrap();
        let head = String::from_utf8(answer[..end].to_vec()).unwrap();
        Answer {
            status: head[9..12].parse().unwrap(),
            head: head.to_lowercase(),
            body: answer[end + 4..].to_vec(),
        }
    }

    fn host(&self) -> String {
        format!("Host: 127.0.0.1:{}", self.port)
    }

    async fn get(&self, path: &str) -> Answer {
        let token = format!("Authorization: Bearer {TOKEN}");
        let headers = [self.host(), token];
        let headers = headers.each_ref().map(String::as_str);
        self.send(&format!("GET {path}"), &headers, "").await
    }

    async fn order(&self, body: &str) -> u16 {
        let path = format!("POST /v1/command?token={TOKEN}");
        self.send(&path, &[&self.host()], body).await.status
    }

    async fn watch(&self) -> Result<Line, tungstenite::Error> {
        let address = format!("ws://127.0.0.1:{}/v1/events?token={TOKEN}", self.port);
        Ok(connect_async(address).await?.0)
    }
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }
}

async fn next(line: &mut Line) -> Option<Value> {
    let message = timeout(PATIENCE, line.next()).await.expect("no message");
    match message {
        Some(Ok(Message::Text(text))) => Some(serde_json::from_str(&text).unwrap()),
        _ => None,
    }
}

#[tokio::test]
async fn whoever_knows_the_token_hears_what_plays() {
    let rig = Rig::new().await;
    let mut state = rig.get("/v1/state").await.json();
    let at = state["position"].take().as_f64().unwrap();
    assert!((50.0..60.0).contains(&at), "{at}");
    let expected = json!({
        "private": false,
        "playing": true,
        "song": {
            "id": "gAjR4_CbPpQ",
            "title": "One",
            "artists": ["Band", "Guest"],
            "album": "Album",
            "duration": 200.0,
            "link": "https://music.youtube.com/watch?v=gAjR4_CbPpQ",
            "cover": "/v1/cover?song=gAjR4_CbPpQ",
        },
        "position": null,
        "duration": 200.0,
        "rate": 1.0,
        "volume": 40,
        "muted": false,
        "liked": true,
        "colours": { "background": "#101010", "text": "#ffffff", "accent": "#ff0000" },
    });
    assert_eq!(state, expected);
    let queue = rig.get("/v1/queue").await.json();
    assert_eq!(queue["songs"][0]["title"], "Two");
    let cover = rig.get("/v1/cover?song=gAjR4_CbPpQ").await;
    assert_eq!(cover.body, b"picture");
    assert!(cover.head.contains("content-type: image/png"));
    let page = rig.get("/overlay").await;
    assert!(page.head.contains("content-type: text/html"));
    assert!(page.head.contains("default-src 'none'"));
    assert!(page.head.contains("cache-control: no-store"));
    assert_eq!(rig.get("/v2").await.status, 404);
}

#[tokio::test]
async fn websites_and_strangers_are_refused() {
    let rig = Rig::new().await;
    let (port, own) = (rig.port, rig.host());
    let token = format!("Authorization: Bearer {TOKEN}");
    let localhost = format!("Host: localhost:{port}");
    let same = format!("Origin: http://localhost:{port}");
    let cases: [(&[&str], u16); 14] = [
        (&[&own, &token], 200),
        (&[&localhost, &token], 200),
        (&[&own, &token, &same], 200),
        (&[&own], 401),
        (&[&own, "Authorization: Bearer wrong"], 401),
        (&[&own, "Authorization: Basic planted-token"], 401),
        (&[&token], 403),
        (&["Host: evil.example", &token], 403),
        (&["Host: 127.0.0.1", &token], 403),
        (&["Host: 127.0.0.1:1", &token], 403),
        (&[&own, &token, "Origin: https://evil.example"], 403),
        (&[&own, &token, "Origin: null"], 403),
        (&[&own, &token, &same, "Origin: https://evil.example"], 403),
        (&[&own, &own, &token], 403),
    ];
    for (headers, expected) in cases {
        let answer = rig.send("GET /v1/state", headers, "").await;
        assert_eq!(answer.status, expected, "{headers:?}");
        assert!(expected == 200 || answer.body.is_empty());
        assert!(!answer.head.contains("access-control"));
    }
    let foreign = ["/v1/queue", "/v1/cover", "/v1/events", "/overlay", "/else"];
    for path in foreign {
        let answer = rig.send(&format!("GET {path}"), &[&own], "").await;
        assert_eq!(answer.status, 401, "{path}");
    }
    let next = r#"{"do":"next"}"#;
    let order = rig.send("POST /v1/command", &[&own], next).await;
    assert_eq!(order.status, 401);
}

#[tokio::test]
async fn commands_reach_the_player() {
    let mut rig = Rig::new().await;
    assert_eq!(rig.order(r#"{"do":"toggle"}"#).await, 204);
    assert_eq!(rig.order(r#"{"do":"seek","value":1.5}"#).await, 204);
    assert_eq!(rig.order(r#"{"do":"explode"}"#).await, 400);
    assert_eq!(rig.order(&"x".repeat(100_000)).await, 413);
    let commands = &mut rig.connection.commands;
    assert_eq!(commands.recv().await, Some(LocalCommand::Toggle));
    let seek = LocalCommand::Seek(Duration::from_millis(1_500));
    assert_eq!(commands.recv().await, Some(seek));
    assert!(commands.try_recv().is_err());
}

#[tokio::test]
async fn changes_are_told_at_once_and_only_when_there_is_one() {
    let rig = Rig::new().await;
    let mut line = rig.watch().await.unwrap();
    assert_eq!(next(&mut line).await.unwrap()["song"]["title"], "One");
    rig.broadcast.send_modify(|now| now.next.clear());
    rig.broadcast.send_modify(|now| now.is_playing = false);
    let told = next(&mut line).await.unwrap();
    assert_eq!(told["playing"], false);
    rig.broadcast.send_modify(|now| now.is_liked = false);
    assert_eq!(next(&mut line).await.unwrap()["liked"], false);
}

#[tokio::test]
async fn private_mode_tells_nothing_but_itself() {
    let rig = Rig::new().await;
    rig.broadcast.send_modify(|now| now.is_private = true);
    let state = rig.get("/v1/state").await.json();
    assert_eq!(state, json!({ "private": true, "playing": true }));
    assert_eq!(rig.get("/v1/queue").await.json(), json!({ "songs": [] }));
    assert_eq!(rig.get("/v1/cover").await.status, 404);
    let mut line = rig.watch().await.unwrap();
    assert_eq!(next(&mut line).await, Some(state));
}

#[tokio::test]
async fn sixteen_may_watch_and_a_seat_becomes_free_again() {
    let rig = Rig::new().await;
    let mut lines = Vec::new();
    for _ in 0..16 {
        let mut line = rig.watch().await.unwrap();
        next(&mut line).await.unwrap();
        lines.push(line);
    }
    for _ in 0..84 {
        assert!(rig.watch().await.is_err());
    }
    assert_eq!(rig.get("/v1/state").await.status, 200);
    lines.truncate(8);
    let deadline = Instant::now() + PATIENCE;
    while rig.watch().await.is_err() {
        assert!(Instant::now() < deadline, "no seat becomes free");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn a_watcher_that_never_reads_is_dropped() {
    let rig = Rig::new().await;
    let mut lines = Vec::new();
    for _ in 0..16 {
        lines.push(rig.watch().await.unwrap());
    }
    let long = "long ".repeat(20_000);
    let deadline = Instant::now() + PATIENCE;
    let mut number = 0;
    while rig.watch().await.is_err() {
        assert!(Instant::now() < deadline, "the slow ones stay");
        number += 1;
        let song = song("gAjR4_CbPpQ", &format!("{number} {long}"));
        rig.broadcast.send_modify(|now| now.song = Some(song));
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn a_taken_port_is_named_with_a_free_one() {
    let mut rig = Rig::new().await;
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = other.local_addr().unwrap().port();
    rig.open(port, TOKEN);
    let taken = |state: &LocalState| matches!(state, LocalState::Taken { .. });
    let state = *rig.connection.state.wait_for(taken).await.unwrap();
    let LocalState::Taken {
        port: named,
        free: Some(free),
    } = state
    else {
        panic!("{state:?}");
    };
    assert_eq!(named, port);
    assert_ne!(free, port);
    rig.open(free, TOKEN);
    rig.port = free;
    rig.becomes(LocalState::Open { port: free }).await;
    assert_eq!(rig.get("/v1/state").await.status, 200);
}

#[tokio::test]
async fn a_new_token_and_closing_end_every_connection() {
    let mut rig = Rig::new().await;
    let mut line = rig.watch().await.unwrap();
    next(&mut line).await.unwrap();
    rig.open(rig.port, "another");
    assert_eq!(next(&mut line).await, None);
    let port = rig.port;
    let deadline = Instant::now() + PATIENCE;
    while rig.get("/v1/state").await.status != 401 {
        assert!(Instant::now() < deadline, "the old token still works");
    }
    rig.door.send_replace(None);
    rig.becomes(LocalState::Closed).await;
    assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err());
}
