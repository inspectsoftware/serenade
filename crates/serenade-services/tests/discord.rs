use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};
use serenade_core::{
    VideoId, Volume,
    account::Marks,
    broadcast::{Broadcast, Place, Portrait},
    catalogue::{Cover, Named, Song, SongKind},
    settings::DiscordChoice,
};
use serenade_services::{DiscordLine, DiscordState};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::windows::named_pipe::{NamedPipeServer, ServerOptions},
    runtime::Handle,
    sync::watch,
    time::timeout,
};

const PATIENCE: Duration = Duration::from_secs(10);
const SHORT_WHILE: Duration = Duration::from_millis(200);
const BETWEEN_UPDATES: Duration = Duration::from_millis(400);
const WIDE_PICTURE: &str = "https://lh3.googleusercontent.com/band=w540-h225-p-l90-rj";

struct Rig {
    pipe: String,
    broadcast: watch::Sender<Broadcast>,
    choice: watch::Sender<DiscordChoice>,
    state: watch::Receiver<DiscordState>,
}

struct Discord(NamedPipeServer);

fn everything() -> DiscordChoice {
    DiscordChoice {
        is_on: true,
        ..DiscordChoice::default()
    }
}

fn named(name: &str) -> Named {
    Named {
        name: name.into(),
        page: None,
    }
}

fn song(title: &str) -> Arc<Song> {
    let cover = "https://lh3.googleusercontent.com/picture=w120-h120-l90-rj";
    Arc::new(Song {
        id: VideoId::parse("gAjR4_CbPpQ").unwrap(),
        title: title.into(),
        artists: vec![named("Band"), named("Guest")],
        album: Some(named("Album")),
        duration: None,
        cover: Some(Cover::new(cover.parse().unwrap())),
        kind: SongKind::Song,
        explicit: false,
        playable: true,
        note: None,
        counterpart: None,
        marks: Marks::default(),
    })
}

fn playing(title: &str) -> Broadcast {
    Broadcast {
        song: Some(song(title)),
        length: Some(Duration::from_secs(200)),
        place: Place {
            at: Duration::from_secs(50),
            when: Instant::now(),
            rate: 2.0,
        },
        is_playing: true,
        portrait: Some(Portrait {
            name: "Band".into(),
            picture: Cover::new(WIDE_PICTURE.parse().unwrap()),
        }),
        ..Broadcast::default()
    }
}

impl Rig {
    fn new() -> Self {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let pipe = format!(r"\\.\pipe\serenade-test-{}-{number}-", std::process::id());
        let (broadcast, heard) = watch::channel(Broadcast::default());
        let (choice, chosen) = watch::channel(everything());
        let line = DiscordLine {
            application: "123".into(),
            pipe: pipe.clone(),
            before_asking_again: SHORT_WHILE,
            between_updates: BETWEEN_UPDATES,
            longest_answer: SHORT_WHILE,
        };
        let state = line.open(&Handle::current(), heard, chosen);
        Self {
            pipe,
            broadcast,
            choice,
            state,
        }
    }

    fn start_discord(&self, number: u8) -> NamedPipeServer {
        let name = format!("{}{number}", self.pipe);
        ServerOptions::new().create(name).unwrap()
    }

    async fn discord(&self) -> Discord {
        Discord::greet(self.start_discord(0)).await
    }

    async fn becomes(&mut self, wanted: DiscordState) {
        let shown = self.state.wait_for(|state| *state == wanted);
        let shown = timeout(PATIENCE, shown).await;
        assert!(shown.is_ok(), "never {wanted:?}");
    }
}

impl Discord {
    async fn greet(pipe: NamedPipeServer) -> Self {
        timeout(PATIENCE, pipe.connect()).await.unwrap().unwrap();
        let mut discord = Self(pipe);
        let (kind, hello) = discord.next().await.unwrap();
        assert_eq!((kind, hello), (0, json!({ "v": 1, "client_id": "123" })));
        discord.say(1, json!({ "evt": "READY", "data": {} })).await;
        discord
    }

    async fn next(&mut self) -> Option<(u32, Value)> {
        let read = async {
            let kind = self.0.read_u32_le().await.ok()?;
            let length = self.0.read_u32_le().await.ok()?;
            let mut body = vec![0; length as usize];
            self.0.read_exact(&mut body).await.ok()?;
            Some((kind, serde_json::from_slice(&body).unwrap()))
        };
        timeout(PATIENCE, read)
            .await
            .expect("Discord hears nothing")
    }

    async fn say(&mut self, kind: u32, body: Value) {
        let body = body.to_string();
        self.0.write_u32_le(kind).await.unwrap();
        self.0.write_u32_le(body.len() as u32).await.unwrap();
        self.0.write_all(body.as_bytes()).await.unwrap();
    }

    async fn shown(&mut self) -> Value {
        let (kind, mut order) = self.next().await.expect("the app hung up");
        assert_eq!((kind, &order["cmd"]), (1, &json!("SET_ACTIVITY")));
        assert_eq!(order["args"]["pid"], std::process::id());
        order["args"]["activity"].take()
    }

    async fn is_quiet(&mut self, time: Duration) -> bool {
        timeout(time, self.0.read_u8()).await.is_err()
    }
}

fn now_ms() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    now.as_millis() as u64
}

#[tokio::test]
async fn the_status_tells_everything_about_the_song() {
    let mut rig = Rig::new();
    let pipe = rig.start_discord(3);
    rig.broadcast.send_replace(playing("Song"));
    let mut discord = Discord::greet(pipe).await;
    let mut shown = discord.shown().await;
    rig.becomes(DiscordState::Connected).await;
    let times = shown["timestamps"].take();
    let start = times["start"].as_u64().unwrap();
    let end = times["end"].as_u64().unwrap();
    assert!((now_ms() - start).abs_diff(25_000) < 1_500, "{start}");
    assert!((end - start).abs_diff(100_000) < 5);
    let link = "https://music.youtube.com/watch?v=gAjR4_CbPpQ";
    let expected = json!({
        "type": 2,
        "status_display_type": 2,
        "details": "Song",
        "details_url": link,
        "state": "Band, Guest",
        "assets": {
            "large_image": "https://lh3.googleusercontent.com/picture=w512-h512-l90-rj",
            "large_text": "Album",
            "small_image": "https://lh3.googleusercontent.com/band=w256-h256-p-l90-rj",
            "small_text": "Band",
        },
        "buttons": [
            { "label": "Listen on YouTube Music", "url": link },
            { "label": "Try Serenade", "url": "https://discord.gg/4AfG2uAczM" },
        ],
        "timestamps": null,
        "instance": false,
    });
    assert_eq!(shown, expected);
}

#[tokio::test]
async fn every_part_can_be_left_out() {
    let rig = Rig::new();
    let pipe = rig.start_discord(0);
    rig.choice.send_replace(DiscordChoice {
        is_on: true,
        shows_artist: false,
        shows_cover: false,
        shows_time: false,
        shows_link: false,
        shows_invitation: false,
    });
    rig.broadcast.send_replace(playing("Song"));
    let shown = Discord::greet(pipe).await.shown().await;
    let expected = json!({
        "type": 2,
        "status_display_type": 2,
        "details": "Song",
        "instance": false,
    });
    assert_eq!(shown, expected);
}

#[tokio::test]
async fn the_picture_of_an_artist_needs_the_artist_and_the_cover() {
    for (shows_artist, shows_cover) in [(true, false), (false, true)] {
        let rig = Rig::new();
        let pipe = rig.start_discord(0);
        rig.choice.send_replace(DiscordChoice {
            shows_artist,
            shows_cover,
            ..everything()
        });
        rig.broadcast.send_replace(playing("Song"));
        let shown = Discord::greet(pipe).await.shown().await;
        assert_eq!(shown["assets"]["small_image"], Value::Null);
        assert_eq!(shown["assets"]["large_image"].is_string(), shows_cover);
    }
}

#[tokio::test]
async fn only_the_latest_change_is_told_and_not_too_often() {
    let rig = Rig::new();
    let pipe = rig.start_discord(0);
    rig.broadcast.send_replace(playing("One"));
    let mut discord = Discord::greet(pipe).await;
    assert_eq!(discord.shown().await["details"], "One");
    let first = Instant::now();
    for title in ["Two", "Three", "Four"] {
        rig.broadcast.send_replace(playing(title));
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(discord.shown().await["details"], "Four");
    assert!(first.elapsed() > BETWEEN_UPDATES / 2);
    rig.broadcast
        .send_modify(|now| now.volume = Volume::from(3));
    assert!(discord.is_quiet(BETWEEN_UPDATES * 2).await);
}

#[tokio::test]
async fn a_rest_private_mode_and_the_switch_clear_the_status() {
    let mut rig = Rig::new();
    let hides: [fn(&Rig); 3] = [
        |rig| rig.broadcast.send_modify(|now| now.is_playing = false),
        |rig| rig.broadcast.send_modify(|now| now.is_private = true),
        |rig| rig.choice.send_modify(|choice| choice.is_on = false),
    ];
    for hide in hides {
        let pipe = rig.start_discord(0);
        rig.choice.send_replace(everything());
        rig.broadcast.send_replace(playing("Song"));
        let mut discord = Discord::greet(pipe).await;
        assert_eq!(discord.shown().await["details"], "Song");
        hide(&rig);
        assert_eq!(discord.shown().await, Value::Null);
        assert!(discord.next().await.is_none());
        rig.becomes(DiscordState::Resting).await;
    }
}

#[tokio::test]
async fn discord_may_start_later_and_close_at_any_time() {
    let mut rig = Rig::new();
    rig.broadcast.send_replace(playing("One"));
    rig.becomes(DiscordState::NotFound).await;
    let mut discord = rig.discord().await;
    assert_eq!(discord.shown().await["details"], "One");
    drop(discord);
    rig.becomes(DiscordState::NotFound).await;
    rig.broadcast.send_replace(playing("Two"));
    let mut discord = rig.discord().await;
    assert_eq!(discord.shown().await["details"], "Two");
    discord.say(2, json!({ "code": 1000 })).await;
    rig.becomes(DiscordState::NotFound).await;
}

#[tokio::test]
async fn pings_are_answered_and_errors_are_borne() {
    let rig = Rig::new();
    let pipe = rig.start_discord(0);
    rig.broadcast.send_replace(playing("One"));
    let mut discord = Discord::greet(pipe).await;
    discord.shown().await;
    let error = json!({ "evt": "ERROR", "data": { "code": 4000 } });
    discord.say(1, error).await;
    discord.say(3, json!({ "again": 1 })).await;
    assert_eq!(discord.next().await, Some((4, json!({ "again": 1 }))));
}

#[tokio::test]
async fn a_discord_that_never_answers_is_given_up() {
    let mut rig = Rig::new();
    let _silent = rig.start_discord(0);
    rig.broadcast.send_replace(playing("One"));
    rig.becomes(DiscordState::NotFound).await;
}
