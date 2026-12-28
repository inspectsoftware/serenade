use osmia_core::{
    provider::NetworkId,
    rules::Rules,
    stream::{Codec, StreamSource},
};
use osmia_net::Net;
use osmia_testkit::{SoundServer, Trouble, song};
use serde_json::{Value, json};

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
        self.resolve(&[]).unwrap().stream.way.to_string()
    }

    fn report(&self, way: &str, why: Why) -> Next {
        self.report_for(SONG, way, why).next
    }

    fn report_for(&self, song: &str, way: &str, why: Why) -> Advice {
        let way = if way == "store" {
            WayId::Store
        } else {
            way.parse().unwrap()
        };
        self.resolver
            .report(&VideoId::parse(song).unwrap(), &way, why)
    }

    fn asked(&self, name: &str) -> usize {
        let asked = self.server.asked();
        asked.iter().filter(|it| it.starts_with(name)).count()
    }

    fn keep(&self, itag: u16) -> SongFile {
        let mut stream = self.resolve(&[]).unwrap().stream;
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
    let high = rig.resolve(&[]).unwrap().stream;
    assert_eq!((high.itag, high.codec), (251, Codec::Opus));
    let low = rig.resolve_on("home", Quality::Low, &[]).unwrap().stream;
    assert_eq!(low.itag, 249);
}

#[test]
fn a_kept_song_is_used_when_it_is_good_enough() {
    let rig = Rig::new();
    let file = rig.keep(251);
    let before = rig.asked("player");
    assert_eq!(rig.way(), "store");
    assert_eq!(rig.asked("player"), before);
    let skipped = rig.resolve(&[WayId::Store]).unwrap().stream;
    assert_eq!(skipped.way.to_string(), "visionos.file");
    file.lose_everything();
    assert_eq!(rig.way(), "visionos.file");
}

#[test]
fn a_low_quality_copy_plays_only_without_internet() {
    let rig = Rig::new();
    let file = rig.keep(249);
    assert_eq!(rig.way(), "visionos.file");
    let low = rig.resolve_on("home", Quality::Low, &[]).unwrap().stream;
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
    assert_eq!(elsewhere.stream.way.to_string(), "visionos.file");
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
    assert_eq!(rig.way(), "visionos.file");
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
        assert_eq!(rig.resolve(&[]).unwrap_err().error, error);
        assert_eq!(rig.asked("player"), before + 1);
    }
}

#[test]
fn a_server_that_hangs_or_wants_a_pause_is_left_alone() {
    let rig = Rig::new();
    let slow = Trouble::Slow(Duration::from_secs(30));
    rig.server.trouble("player", slow);
    let started = Instant::now();
    let failed = rig.resolve(&[]).unwrap_err();
    assert_eq!(failed.error, ResolveError::TimedOut);
    assert!(started.elapsed() < Duration::from_secs(5));
    let nothing_answers = rig.resolve(&[]).unwrap_err();
    assert_eq!(nothing_answers.error, ResolveError::Offline);

    rig.server.trouble("player", Trouble::Status(429));
    let failed = rig.resolve(&[]).unwrap_err();
    assert_eq!(
        failed.error,
        ResolveError::RateLimited {
            retry_after: LEAST_SLOWDOWN
        }
    );
    let now = Instant::now();
    let way = "visionos.file".parse().unwrap();
    assert!(
        rig.resolver
            .memory()
            .is_skipped(&way, now + LEAST_SLOWDOWN / 2)
    );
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
