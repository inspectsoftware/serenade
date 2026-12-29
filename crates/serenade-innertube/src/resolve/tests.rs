use serde_json::{Value, json};
use serenade_core::{
    Cookie, Token,
    catalogue::Named,
    provider::NetworkId,
    rules::Rules,
    stream::{Codec, StreamSource},
};
use serenade_net::Net;
use serenade_testkit::{SoundServer, Trouble, fixture, song};

use super::*;
use crate::{CookieJar, Login, Place, error::LEAST_SLOWDOWN};

const SONG: &str = "gAjR4_CbPpQ";
const ACCOUNT: &str = "music.youtube.com/player";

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
        let solver = SolverKeeper::new(tube.net().clone(), server.folders().solver());
        let (store, songs) = (server.store().clone(), server.songs().clone());
        let mut resolver = Resolver::new(tube, store, songs, Arc::new(solver));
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
            may_be_recorded: true,
        };
        let runtime = self.server.runtime();
        runtime.block_on(self.resolver.resolve(&song(SONG), &want, skip))
    }

    fn sign_in(&self, tier: Tier) {
        let jar = CookieJar::new(vec![Cookie {
            name: "SAPISID".into(),
            value: Token::new("planted-secret"),
            domain: ".youtube.com".into(),
            path: "/".into(),
        }]);
        let session = Session::new(Login::new(jar)).with_tier(tier);
        self.resolver.tube.use_session(Some(session));
    }

    fn account_answers(&self, answer: &Value) {
        let bytes = answer.to_string().into_bytes();
        self.server.file(ACCOUNT, bytes);
    }

    fn unrecorded(&self) -> Result<Resolved, Failed> {
        let want = Want {
            quality: Quality::High,
            purpose: Purpose::Play,
            network: NetworkId("home".into()),
            may_be_recorded: false,
        };
        let song = song(SONG);
        let found = self.resolver.resolve(&song, &want, &[]);
        self.server.runtime().block_on(found)
    }

    fn save(&self, song: &Song, quality: Quality) -> Result<Stream, ResolveError> {
        let want = Want {
            quality,
            purpose: Purpose::Save,
            network: NetworkId("home".into()),
            may_be_recorded: true,
        };
        let found = self.resolver.resolve(song, &want, &[]);
        let found = self.server.runtime().block_on(found);
        let found = found.map_err(|failed| failed.error)?;
        Ok(found.playable.stream().unwrap().clone())
    }

    fn saves(&self, quality: Quality) -> Result<(String, u16), ResolveError> {
        let stream = self.save(&song(SONG), quality)?;
        Ok((stream.way.to_string(), stream.itag))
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
        let stream = Stream {
            itag,
            ..self.server.file("kept", vec![1; 500])
        };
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
    assert_eq!(resolved.playable, Playable::Official(Guise::Guest));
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
    assert_eq!(rig.way(), "store");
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
        resolved
            .is_ok_and(|it| it.playable == Playable::Official(Guise::Guest) && !it.tried.is_empty())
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
fn a_song_is_saved_only_as_a_file() {
    let rig = Rig::new();
    let from = |way: &str, itag| Ok((way.to_owned(), itag));
    assert_eq!(rig.saves(Quality::High), from("visionos.file", 251));
    assert_eq!(rig.saves(Quality::Low), from("visionos.file", 249));

    rig.answers(&json!({}));
    assert!(matches!(
        rig.saves(Quality::High),
        Err(ResolveError::Changed(_))
    ));
    assert_eq!(rig.way(), "official");
}

#[test]
fn a_saved_song_is_not_made_of_a_worse_one_that_was_played() {
    let rig = Rig::new();
    rig.keep(249);
    assert_eq!(rig.saves(Quality::Low).unwrap().0, "store");
    assert_eq!(rig.saves(Quality::High).unwrap().0, "visionos.file");
    rig.keep(251);
    assert_eq!(rig.saves(Quality::High).unwrap().0, "store");
}

#[test]
fn a_song_to_save_waits_for_the_premium_sound() {
    let rig = Rig::new();
    rig.sign_in(Tier::Premium);
    rig.account_answers(&premium_answer());
    rig.keep(251);
    assert_eq!(rig.saves(Quality::High), Err(ResolveError::NotYet));
    assert_eq!(rig.saves(Quality::Normal).unwrap().0, "store");

    rig.resolver.solver.pretend(true);
    let high = "web_remix.high".to_owned();
    assert_eq!(rig.saves(Quality::High), Ok((high.clone(), 774)));
    rig.server.trouble(ACCOUNT, Trouble::Status(403));
    assert_eq!(rig.saves(Quality::High), Err(ResolveError::Refused));
    rig.server.no_trouble(ACCOUNT);
    rig.account_answers(&good_answer());
    assert_eq!(rig.saves(Quality::High), Ok((high, 251)));

    rig.server.trouble(ACCOUNT, Trouble::Status(401));
    rig.server.file("RotateCookies", Vec::new());
    assert_eq!(rig.saves(Quality::High), Err(ResolveError::NotYet));
    assert!(rig.resolver.tube.session().unwrap().login().is_over());
    assert_eq!(rig.saves(Quality::High), Err(ResolveError::NotYet));
}

#[test]
fn only_a_lasting_refusal_ends_the_saving_of_a_song() {
    let rig = Rig::new();
    let gone = refusal("ERROR", "This video is unavailable");
    let is_gone = Err(ResolveError::Unavailable(Reason::Gone));
    rig.answers(&gone);
    assert_eq!(rig.saves(Quality::High), is_gone);

    rig.sign_in(Tier::Premium);
    rig.account_answers(&premium_answer());
    assert_eq!(rig.saves(Quality::Normal), Err(ResolveError::NotYet));
    rig.resolver.solver.pretend(true);
    let normal = "web_remix.normal".to_owned();
    assert_eq!(rig.saves(Quality::Normal), Ok((normal, 251)));
    rig.account_answers(&gone);
    assert_eq!(rig.saves(Quality::Normal), is_gone);
}

#[test]
fn an_upload_is_saved_only_through_a_premium_account() {
    let rig = Rig::new();
    let upload = Song {
        kind: SongKind::Upload,
        ..song(SONG)
    };
    let never = Err(ResolveError::Unavailable(Reason::NotOffered));
    rig.account_answers(&premium_answer());
    rig.sign_in(Tier::Free);
    assert_eq!(rig.save(&upload, Quality::High), never);
    rig.sign_in(Tier::Premium);
    rig.resolver.solver.pretend(true);
    assert_eq!(rig.save(&upload, Quality::High).unwrap().itag, 774);
    assert_eq!(rig.asked("player"), 0);
}

#[test]
fn nothing_is_saved_from_memory_without_internet() {
    let nobody = "127.0.0.1:9".parse().unwrap();
    let offline = Net::with_stand_in(nobody).unwrap();
    let mut rig = Rig::with_net(SoundServer::start(), offline);
    rig.resolver.per_way = Duration::from_secs(10);
    rig.keep(249);
    assert_eq!(rig.saves(Quality::High), Err(ResolveError::Offline));
    assert_eq!(rig.way(), "store");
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

fn premium_answer() -> Value {
    let mut answer = good_answer();
    let formats = answer["streamingData"]["adaptiveFormats"].as_array_mut();
    let formats = formats.unwrap();
    let mut best = formats[2].clone();
    best["itag"] = 774.into();
    formats.push(best);
    answer
}

#[test]
fn premium_plays_its_better_sound_as_soon_as_the_solver_is_ready() {
    let rig = Rig::new();
    rig.sign_in(Tier::Premium);
    rig.account_answers(&premium_answer());
    assert_eq!(rig.way(), "visionos.file");
    assert_eq!(rig.asked(ACCOUNT), 0);
    let file = rig.keep(251);
    rig.resolver.solver.pretend(true);
    let high = rig.stream(Quality::High, &[]);
    assert_eq!(
        (high.way.to_string(), high.itag),
        ("web_remix.high".into(), 774)
    );
    assert_eq!(rig.stream(Quality::Normal, &[]).way, WayId::Store);
    file.lose_everything();
    let normal = rig.stream(Quality::Normal, &[]);
    assert_eq!(normal.way.to_string(), "visionos.file");
    rig.account_answers(&good_answer());
    assert_eq!(rig.stream(Quality::High, &[]).itag, 251);
}

#[test]
fn a_song_only_the_account_may_play_comes_through_the_account() {
    let rig = Rig::new();
    rig.answers(&refusal("ERROR", "This video is unavailable"));
    rig.account_answers(&premium_answer());
    assert_eq!(
        rig.resolve(&[]).unwrap_err().error,
        ResolveError::Unavailable(Reason::Gone)
    );
    assert_eq!(rig.asked(ACCOUNT), 0);

    rig.sign_in(Tier::Free);
    let resolved = rig.resolve(&[]).unwrap();
    assert_eq!(resolved.playable, Playable::Official(Guise::Account));
    assert_eq!(resolved.tried.len(), 1);
    assert_eq!(
        rig.unrecorded().unwrap_err().error,
        ResolveError::AccountUnused
    );

    rig.sign_in(Tier::Premium);
    rig.resolver.solver.pretend(true);
    let normal = rig.stream(Quality::Normal, &[]);
    assert_eq!(
        (normal.way.to_string(), normal.itag),
        ("web_remix.normal".into(), 251)
    );
}

#[test]
fn the_account_has_the_last_word_about_a_song() {
    let rig = Rig::new();
    let gone = refusal("ERROR", "This video is unavailable");
    rig.answers(&gone);
    rig.account_answers(&gone);
    rig.sign_in(Tier::Free);
    let failed = rig.resolve(&[]).unwrap_err();
    assert_eq!(failed.error, ResolveError::Unavailable(Reason::Gone));
    assert_eq!(rig.asked(ACCOUNT), 1);
}

#[test]
fn a_song_for_children_goes_on_without_the_account_when_nothing_is_recorded() {
    let rig = Rig::new();
    rig.answers(&refusal("UNPLAYABLE", "This video is not available"));
    rig.account_answers(&good_answer());
    rig.sign_in(Tier::Free);
    let as_account = Playable::Official(Guise::Account);
    assert_eq!(rig.resolve(&[]).unwrap().playable, as_account);
    let as_guest = Playable::Official(Guise::Guest);
    assert_eq!(rig.unrecorded().unwrap().playable, as_guest);
}

#[test]
fn the_official_player_runs_for_premium_with_the_account() {
    let rig = Rig::new();
    let bot = refusal(
        "LOGIN_REQUIRED",
        "Sign in to confirm you\u{2019}re not a bot",
    );
    rig.answers(&bot);
    rig.account_answers(&bot);
    for (tier, guise) in [(Tier::Free, Guise::Guest), (Tier::Premium, Guise::Account)] {
        rig.sign_in(tier);
        let found = rig.resolve(&[]).unwrap().playable;
        assert_eq!(found, Playable::Official(guise));
        assert_eq!(
            rig.unrecorded().unwrap().playable,
            Playable::Official(Guise::Guest)
        );
    }
}

#[test]
fn an_uploaded_song_is_asked_for_only_as_its_owner() {
    let rig = Rig::new();
    rig.answers(&refusal("LOGIN_REQUIRED", "Please sign in"));
    let upload = Song {
        kind: SongKind::Upload,
        ..song(SONG)
    };
    let want = Want {
        quality: Quality::High,
        purpose: Purpose::Play,
        network: NetworkId("home".into()),
        may_be_recorded: true,
    };
    let resolve = || {
        let found = rig.resolver.resolve(&upload, &want, &[]);
        rig.server.runtime().block_on(found)
    };
    let without = resolve().unwrap_err();
    assert_eq!(without.error, ResolveError::NeedsAccount(Reason::Private));
    assert!(!without.ask_feed);

    let as_guest = rig.asked("player");
    rig.account_answers(&premium_answer());
    for tier in [Tier::Free, Tier::Premium] {
        rig.sign_in(tier);
        let found = resolve().unwrap();
        assert_eq!(found.playable, Playable::Official(Guise::Account));
        assert!(found.tried.is_empty());
    }
    rig.resolver.solver.pretend(true);
    let direct = resolve().unwrap().playable;
    assert_eq!(direct.way().to_string(), "web_remix.high");
    assert_eq!(rig.asked("player"), as_guest);
}

#[test]
fn an_ended_sign_in_plays_like_a_guest() {
    let rig = Rig::new();
    rig.sign_in(Tier::Premium);
    rig.resolver.solver.pretend(true);
    rig.account_answers(&premium_answer());
    rig.server.trouble(ACCOUNT, Trouble::Status(401));
    rig.server.file("RotateCookies", Vec::new());
    for _ in 0..2 {
        let resolved = rig.resolve(&[]).unwrap();
        assert_eq!(resolved.playable.way().to_string(), "visionos.file");
        assert!(resolved.tried.is_empty());
    }
    assert_eq!(rig.asked(ACCOUNT), 2);
    let session = rig.resolver.tube.session().unwrap();
    assert!(session.login().is_over());
}

#[test]
fn a_cut_account_stream_makes_the_tier_doubtful_and_keeps_the_guest_ways() {
    let rig = Rig::new();
    rig.sign_in(Tier::Premium);
    let next = rig.report("web_remix.high", Why::Cut);
    assert_eq!(next, Next::NextWay);
    let doubted = rig.resolver.tube.tier_doubted();
    let runtime = rig.server.runtime();
    let doubted = runtime.block_on(async { timeout(Duration::from_secs(1), doubted).await });
    assert!(doubted.is_ok());
    assert_eq!(rig.way(), "visionos.file");
}

#[test]
fn the_album_version_of_a_video_is_looked_up_once() {
    let rig = Rig::new();
    let answer = |name: &str| fixture(name).to_string().into_bytes();
    rig.server.file("search", answer("search_songs"));
    rig.server.file("next", answer("up_next"));
    let video = |title: &str, seconds| Song {
        title: title.to_owned(),
        artists: vec![Named {
            name: "Daft Punk".to_owned(),
            page: None,
        }],
        duration: Some(Duration::from_secs(seconds)),
        kind: SongKind::Video,
        ..song("1hA9vyUeKRs")
    };
    let version = |video: &Song| {
        let look = rig.resolver.album_version(video);
        rig.server.runtime().block_on(look).unwrap()
    };
    let named = video("Daft Punk - Instant Crush (Official Video)", 340);
    let found = version(&named).unwrap();
    assert_eq!(found.id.as_str(), "khnokW3Mw24");
    assert_eq!(found.counterpart, Some(named.id.clone()));
    assert_eq!(version(&named), Some(found));
    assert_eq!(rig.asked("search"), 1);

    let longer = Song {
        id: VideoId::parse("RS83aTbjZeQ").unwrap(),
        ..video("Instant Crush", 400)
    };
    assert_eq!(version(&longer), None);
    let known_to_be_a_video = Song {
        id: VideoId::parse("em0MknB6wFo").unwrap(),
        counterpart: VideoId::parse(SONG),
        ..video("Harder, Better, Faster, Stronger", 224)
    };
    assert_eq!(version(&known_to_be_a_video), None);
    assert_eq!((rig.asked("search"), rig.asked("next")), (2, 1));
}
