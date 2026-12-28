use serde_json::{Value, json};
use serenade_core::{
    provider::NetworkId,
    rules::Rules,
    stream::{Codec, StreamSource},
};
use serenade_net::Net;
use serenade_testkit::{SoundServer, Trouble, song};

use super::*;
use crate::Place;

const SONG: &str = "gAjR4_CbPpQ";

struct Rig {
    server: SoundServer,
    store: Store,
    resolver: Resolver,
}

impl Rig {
    fn new() -> Self {
        let server = SoundServer::start();
        server.file(
            "visitor_id",
            json!({ "responseContext": { "visitorData": "visitor" } })
                .to_string()
                .into_bytes(),
        );
        let net = Net::with_stand_in(server.address()).unwrap();
        Self::with_net(server, net)
    }

    fn with_net(server: SoundServer, net: Net) -> Self {
        let tube = Arc::new(Tube::new(net, Place::default(), None));
        let mut resolver = Resolver::new(tube, server.store().clone(), server.songs().clone());
        resolver.per_way = Duration::from_millis(400);
        resolver.together = Duration::from_millis(800);
        let rig = Self {
            store: server.store().clone(),
            server,
            resolver,
        };
        rig.answers(&good_answer());
        rig
    }

    fn answers(&self, answer: &Value) {
        self.server.file("player", answer.to_string().into_bytes());
    }

    fn resolve(&self, skip: &[WayId]) -> Result<Resolved, Failed> {
        self.resolve_on("home", Quality::High, skip)
    }

    fn resolve_on(
        &self,
        network: &str,
        quality: Quality,
        skip: &[WayId],
    ) -> Result<Resolved, Failed> {
        let want = Want {
            quality,
            purpose: Purpose::Play,
            network: NetworkId(network.into()),
        };
        let runtime = self.server.runtime();
        runtime.block_on(self.resolver.resolve(&song(SONG), &want, skip))
    }

    fn way(&self) -> String {
        self.resolve(&[]).unwrap().playable.way().to_string()
    }

    fn stream(&self, quality: Quality, skip: &[WayId]) -> Stream {
        let resolved = self.resolve_on("home", quality, skip).unwrap();
        resolved.playable.stream().unwrap().clone()
    }

    fn directly(&self) -> ResolveError {
        self.resolve(&[WayId::Official]).unwrap_err().error
    }

    fn report(&self, way: &str, why: Why) -> Next {
        self.report_for(SONG, way, why).next
    }

    fn report_for(&self, song: &str, way: &str, why: Why) -> Advice {
        let way = match way {
            "store" => WayId::Store,
            "official" => WayId::Official,
            other => other.parse().unwrap(),
        };
        self.resolver
            .report(&VideoId::parse(song).unwrap(), &way, why)
    }

    fn asked(&self, name: &str) -> usize {
        let asked = self.server.asked();
        asked.iter().filter(|it| it.starts_with(name)).count()
    }

    fn keep(&self, itag: u16) -> SongFile {
        let mut stream = self.stream(Quality::High, &[]);
        stream.itag = itag;
        let songs = self.server.songs();
        let id = songs.keep(&song(SONG), &stream).unwrap().unwrap();
        let file = songs.file(id).unwrap();
        file.write(0, &[vec![1; 500].into()]).unwrap();
        file
    }
}

fn good_answer() -> Value {
    let format = |itag: u16, mime: &str| {
        json!({
            "itag": itag,
            "mimeType": mime,
            "bitrate": 1,
            "contentLength": "500",
            "approxDurationMs": "2500",
            "url": format!("https://r1.googlevideo.com/videoplayback?itag={itag}"),
        })
    };
    json!({
        "playabilityStatus": { "status": "OK" },
        "videoDetails": { "lengthSeconds": "3" },
        "streamingData": {
            "expiresInSeconds": "21540",
            "hlsManifestUrl": "https://manifest.googlevideo.com/x.m3u8",
            "adaptiveFormats": [
                format(140, "audio/mp4; codecs=\"mp4a.40.2\""),
                format(249, "audio/webm; codecs=\"opus\""),
                format(251, "audio/webm; codecs=\"opus\""),
            ],
        },
    })
}

fn refusal(status: &str, reason: &str) -> Value {
    json!({ "playabilityStatus": { "status": status, "reason": reason } })
}

#[test]
fn quality_decides_the_format() {
    let rig = Rig::new();
    let high = rig.stream(Quality::High, &[]);
    assert_eq!((high.itag, high.codec), (251, Codec::Opus));
    let low = rig.stream(Quality::Low, &[]);
    assert_eq!(low.itag, 249);
}

#[test]
fn a_kept_song_is_used_when_it_is_good_enough() {
    let rig = Rig::new();
    let file = rig.keep(251);
    let before = rig.asked("player");
    assert_eq!(rig.way(), "store");
    assert_eq!(rig.asked("player"), before);
    let skipped = rig.stream(Quality::High, &[WayId::Store]);
    assert_eq!(skipped.way.to_string(), "visionos.file");
    file.lose_everything();
    assert_eq!(rig.way(), "visionos.file");
}

#[test]
fn a_low_quality_copy_plays_only_without_internet() {
    let rig = Rig::new();
    let file = rig.keep(249);
    assert_eq!(rig.way(), "visionos.file");
    let low = rig.stream(Quality::Low, &[]);
    assert_eq!(low.source, StreamSource::Stored(file.id()));

    let nobody = "127.0.0.1:9".parse().unwrap();
    let offline = Net::with_stand_in(nobody).unwrap();
    let mut rig = Rig::with_net(rig.server, offline);
    rig.resolver.per_way = Duration::from_secs(10);
    rig.resolver.together = Duration::from_secs(10);
    assert_eq!(rig.way(), "store");
    file.lose_everything();
    let failed = rig.resolve(&[]).unwrap_err();
    assert_eq!(failed.error, ResolveError::Offline);
    assert_eq!(failed.tried.len(), 1);
}

#[test]
fn the_second_cut_switches_to_hls_for_a_day_on_this_network() {
    let rig = Rig::new();
    assert_eq!(rig.way(), "visionos.file");
    assert_eq!(rig.asked("visitor_id"), 1);
    assert_eq!(rig.report("visionos.file", Why::Cut), Next::SameWay);
    assert_eq!(rig.way(), "visionos.file");
    assert_eq!(rig.way(), "visionos.file");
    assert_eq!(rig.asked("visitor_id"), 2);
    assert_eq!(rig.report("visionos.file", Why::Cut), Next::NextWay);
    assert_eq!(rig.way(), "visionos.hls");
    let elsewhere = rig.resolve_on("cafe", Quality::High, &[]).unwrap();
    assert_eq!(elsewhere.playable.way().to_string(), "visionos.file");
    assert_eq!(rig.way(), "visionos.hls");
    let left = rig.store.prefers_hls_for("home");
    let left = rig.server.runtime().block_on(left).unwrap();
    assert!(left > Duration::from_hours(23));
}

#[test]
fn an_expired_address_is_only_renewed() {
    let rig = Rig::new();
    for _ in 0..10 {
        assert_eq!(rig.report("visionos.file", Why::Expired), Next::SameWay);
    }
    assert_eq!(rig.way(), "visionos.file");
}

#[test]
fn a_way_that_fails_for_three_songs_is_skipped_and_the_feed_is_asked() {
    let rig = Rig::new();
    rig.way();
    let refused = |song| rig.report_for(song, "visionos.file", Why::Refused);
    assert!(!refused("00000000001").ask_feed && !refused("00000000002").ask_feed);
    assert!(refused("00000000003").ask_feed);
    assert_eq!(rig.way(), "visionos.hls");
    for song in ["00000000001", "00000000002", "00000000003"] {
        rig.report_for(song, "visionos.hls", Why::Refused);
    }
    let resolved = rig.resolve(&[]).unwrap();
    assert_eq!(resolved.playable, Playable::Official);
    let ways = resolved.tried.iter().map(|(way, _)| way.to_string());
    assert_eq!(ways.collect::<Vec<_>>(), ["visionos.file", "visionos.hls"]);
    let without = rig.stream(Quality::High, &[WayId::Official]);
    assert_eq!(without.way.to_string(), "visionos.file");
    rig.resolver.use_rules(Rules::built_in());
    rig.report_for(SONG, "visionos.hls", Why::Refused);
    assert_eq!(rig.way(), "visionos.file");
}

#[test]
fn a_refusal_keeps_its_reason_and_costs_one_request() {
    let rig = Rig::new();
    for (answer, error) in [
        (
            refusal("ERROR", "This video is unavailable"),
            ResolveError::Unavailable(Reason::Gone),
        ),
        (
            refusal("LOGIN_REQUIRED", "Sign in to confirm your age"),
            ResolveError::NeedsAccount(Reason::Age),
        ),
        (
            refusal("LOGIN_REQUIRED", "Sign in to confirm you’re not a bot"),
            ResolveError::Refused,
        ),
    ] {
        rig.answers(&answer);
        let before = rig.asked("player");
        assert_eq!(rig.directly(), error);
        assert_eq!(rig.asked("player"), before + 1);
    }
}

#[test]
fn a_server_that_hangs_or_wants_a_pause_is_left_alone() {
    let rig = Rig::new();
    let slow = Trouble::Slow(Duration::from_secs(30));
    rig.server.trouble("player", slow);
    let started = Instant::now();
    assert_eq!(rig.directly(), ResolveError::TimedOut);
    assert!(started.elapsed() < Duration::from_secs(5));
    let nothing_answers = rig.resolve(&[]).unwrap_err();
    assert_eq!(nothing_answers.error, ResolveError::Offline);

    rig.server.trouble("player", Trouble::Status(429));
    assert_eq!(
        rig.directly(),
        ResolveError::RateLimited {
            retry_after: LEAST_SLOWDOWN
        }
    );
    let now = Instant::now();
    let way = "visionos.file".parse().unwrap();
    let memory = rig.resolver.memory();
    let halfway = now + LEAST_SLOWDOWN / 2;
    assert!(memory.why_skipped(&way, halfway).is_some());
}

#[test]
fn a_song_whose_sound_is_nonsense_is_fetched_again_once() {
    let rig = Rig::new();
    let file = rig.keep(251);
    assert_eq!(rig.report("store", Why::Damaged), Next::SameWay);
    assert!(!file.is_complete());
    assert_eq!(rig.way(), "visionos.file");
    assert_eq!(rig.report("visionos.file", Why::Damaged), Next::NextWay);
}

#[test]
fn many_songs_in_an_hour_slow_the_skipping_down() {
    let rig = Rig::new();
    for _ in 0..MANY_SONGS {
        assert_eq!(rig.resolver.pause_before_next(), Duration::ZERO);
        let net = rig.resolver.tube.net();
        net.count_song(Caller::Guest, Purpose::Play).unwrap();
    }
    assert_eq!(rig.resolver.pause_before_next(), PAUSE_WITH_MANY_SONGS);
    while rig.resolve(&[]).is_ok() {}
    let error = rig.resolve(&[]).unwrap_err().error;
    assert!(matches!(error, ResolveError::TooManySongs { retry_in } if retry_in > SAME_MINUTE));
}

#[test]
fn the_official_player_is_the_way_after_every_other() {
    let rig = Rig::new();
    let is_official = |status, reason| {
        rig.answers(&refusal(status, reason));
        let resolved = rig.resolve(&[]);
        resolved.is_ok_and(|it| it.playable == Playable::Official && !it.tried.is_empty())
    };
    let bot = "Sign in to confirm you\u{2019}re not a bot";
    assert!(is_official("LOGIN_REQUIRED", bot));
    assert!(!is_official("ERROR", "This video is unavailable"));
    assert!(!is_official(
        "LOGIN_REQUIRED",
        "Sign in to confirm your age"
    ));
}

#[test]
fn a_running_live_stream_is_left_to_the_official_player() {
    let rig = Rig::new();
    let mut live = good_answer();
    live["videoDetails"]["isLive"] = true.into();
    rig.answers(&live);
    let failed = rig.resolve(&[]).unwrap_err();
    assert_eq!(failed.error, ResolveError::Unavailable(Reason::Live));
}

#[test]
fn a_song_to_keep_never_comes_from_the_official_player() {
    let rig = Rig::new();
    rig.answers(&json!({}));
    let want = Want {
        quality: Quality::High,
        purpose: Purpose::Save,
        network: NetworkId("home".into()),
    };
    let song = song(SONG);
    let found = rig.resolver.resolve(&song, &want, &[]);
    assert!(rig.server.runtime().block_on(found).is_err());
    assert_eq!(rig.way(), "official");
}

#[test]
fn the_official_player_does_not_start_without_internet() {
    let nobody = "127.0.0.1:9".parse().unwrap();
    let offline = Net::with_stand_in(nobody).unwrap();
    let mut rig = Rig::with_net(SoundServer::start(), offline);
    rig.resolver.per_way = Duration::from_secs(10);
    rig.resolver.together = Duration::from_secs(10);
    assert_eq!(rig.resolve(&[]).unwrap_err().error, ResolveError::Offline);
}

#[test]
fn a_song_the_official_player_cannot_play_has_no_way_left() {
    let rig = Rig::new();
    assert_eq!(rig.report("official", Why::Refused), Next::NextWay);
    let all = ["visionos.file", "visionos.hls"].map(|way| way.parse().unwrap());
    let skip = [all.to_vec(), vec![WayId::Official]].concat();
    assert!(rig.resolve(&skip).is_err());
    assert_eq!(rig.way(), "visionos.file");
}
