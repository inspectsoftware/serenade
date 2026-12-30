mod backup;
mod listener;
mod sound;
mod versions;
mod video;

use std::{
    fs, iter,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use minisign::{KeyAlgorithm, KeyPair};
use serde_json::json;
use serenade_audio::{Engine, PlayState};
use serenade_core::{
    Volume,
    catalogue::{Named, Song},
    provider::{Network, Reason, ResolveError, SimilarTo, StreamProvider},
    queue::{EntryId, Repeat},
    rules::Rules,
    settings::Settings,
    stream::{Stream, Why},
};
use serenade_innertube::{Place, Resolver, SolverKeeper, Tube};
use serenade_net::Net;
use serenade_services::{Feed, Keys, feed::signed_as};
use serenade_testkit::{
    FRAMES_IN_A, FRAMES_IN_BOTH, FakeDevices, FakeProvider, SoundServer, Trouble, noise_db,
    perfect_tone, song,
};
use tokio::sync::mpsc::UnboundedReceiver;

use self::{
    backup::FakeHelper,
    listener::{FakeListener, FakeReporter},
    versions::FakeParts,
};
use crate::{Command, Message, Parts, Player, Position, View, backup::Patience, core::Pace};

const LONGEST: Duration = Duration::from_secs(20);
const SHORT_PATIENCE: Duration = Duration::from_secs(1);
const CHANNELS: usize = 2;

struct Rig<P: StreamProvider> {
    player: Option<Player>,
    messages: UnboundedReceiver<Message>,
    provider: Arc<P>,
    devices: FakeDevices,
    settings: Settings,
    feed: Option<Arc<Feed>>,
    helper: FakeHelper,
    listener: Arc<FakeListener>,
    reporter: Arc<FakeReporter>,
    parts: FakeParts,
    pace: Pace,
    server: SoundServer,
}

fn quick() -> Pace {
    let short = Duration::from_millis(30);
    Pace {
        between_jumps: Duration::from_millis(150),
        before_moving_on: short,
        before_trying_offline_again: short,
        longest_offline: Duration::from_millis(400),
        between_replacements: short,
        between_saves: short,
        between_feed_checks: Duration::from_hours(1),
        falling_asleep: short,
        before_asking_for_parts_again: short,
        with_backup: Patience {
            without_progress: LONGEST,
            while_paused: Duration::from_millis(150),
            while_unused: Duration::from_millis(150),
            between_pings: Duration::from_millis(20),
            for_an_answer: Duration::from_millis(200),
        },
    }
}

fn without_similar() -> Settings {
    Settings {
        similar_songs_at_end: false,
        ..Settings::default()
    }
}

fn songs(count: usize) -> Vec<Song> {
    (1..=count).map(|it| song(&format!("{it:011}"))).collect()
}

impl Rig<FakeProvider> {
    fn new() -> Self {
        Self::on(FakeDevices::plugged(&["speakers"]))
    }

    fn slow() -> Self {
        Self::on(FakeDevices::plugged(&["speakers"]).in_real_time())
    }

    fn impatient() -> Self {
        let mut rig = Self::new();
        rig.pace.with_backup.without_progress = SHORT_PATIENCE;
        rig.restart();
        rig
    }

    fn on(devices: FakeDevices) -> Self {
        let server = SoundServer::start();
        Self::with(server, devices, without_similar(), |_, _| {
            FakeProvider::default()
        })
    }

    fn playable(&self, songs: &[Song]) {
        for song in songs {
            let stream = Stream {
                duration: Duration::from_millis(3_128),
                ..self.server.tone("a.webm")
            };
            self.provider.plays(song, stream);
        }
    }

    fn asked_for(&self, song: &Song) -> usize {
        let asked = self.provider.asked();
        asked.iter().filter(|id| *id == song.id.as_str()).count()
    }
}

impl<P: StreamProvider> Rig<P> {
    fn with(
        server: SoundServer,
        devices: FakeDevices,
        settings: Settings,
        provider: impl FnOnce(&SoundServer, Net) -> P,
    ) -> Self {
        let net = Net::with_stand_in(server.address()).unwrap();
        let provider = Arc::new(provider(&server, net));
        let (_, messages) = tokio::sync::mpsc::unbounded_channel();
        let mut rig = Self {
            player: None,
            messages,
            provider,
            devices,
            settings,
            feed: None,
            helper: FakeHelper::default(),
            listener: Arc::default(),
            reporter: Arc::default(),
            parts: FakeParts::default(),
            pace: quick(),
            server,
        };
        rig.restart();
        rig
    }

    fn restart(&mut self) {
        self.close();
        let net = Net::with_stand_in(self.server.address()).unwrap();
        let runtime = self.server.runtime().clone();
        let devices = self.devices.clone();
        let songs = self.server.songs().clone();
        let make = move |notice| devices.with_notice(notice);
        let (engine, events) = Engine::start(net, songs.clone(), runtime.clone(), make).unwrap();
        let parts = Parts {
            provider: self.provider.clone(),
            engine,
            events,
            store: self.server.store().clone(),
            songs,
            settings: self.settings.clone(),
            feed: self.feed.clone(),
            network: Arc::new(Network::default),
            parts_without_music: self.parts.ask(),
            listener: self.listener.clone(),
            reporter: self.reporter.clone(),
            start_helper: self.helper.starter(),
            consent_title: "YouTube asks".to_owned(),
        };
        let started = runtime.block_on(Player::start_at_pace(parts, self.pace));
        let (player, messages) = started.unwrap();
        self.player = Some(player);
        self.messages = messages;
    }

    fn close(&mut self) {
        if let Some(player) = self.player.take() {
            self.server.runtime().block_on(player.close());
        }
    }

    fn send(&self, command: Command) {
        self.player.as_ref().unwrap().send(command);
    }

    fn play(&self, songs: &[Song]) {
        self.send(Command::PlaySongs {
            songs: songs.to_vec(),
            origin: None,
            first: 0,
            from: Duration::ZERO,
        });
    }

    fn view(&self) -> View {
        self.player.as_ref().unwrap().view().borrow().clone()
    }

    fn position(&self) -> Position {
        *self.player.as_ref().unwrap().position().borrow()
    }

    fn until(&self, what: &str, is_so: impl Fn(&View) -> bool) -> View {
        let deadline = Instant::now() + LONGEST;
        loop {
            let view = self.view();
            if is_so(&view) {
                return view;
            }
            assert!(
                Instant::now() < deadline,
                "never: {what}; now {:?}",
                view.now
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn until_state(&self, state: PlayState) -> View {
        self.until(&format!("{state:?}"), |view| view.now.state == state)
    }

    fn until_song(&self, wanted: &Song) -> View {
        self.until(&format!("{:?}", wanted.id), |view| {
            current(view) == Some(wanted.id.as_str().to_owned())
        })
    }

    fn until_playing(&self, wanted: &Song) -> View {
        self.until(&format!("{:?} plays", wanted.id), |view| {
            current(view) == Some(wanted.id.as_str().to_owned())
                && view.now.state == PlayState::Playing
        })
    }

    fn message(&mut self) -> Message {
        let deadline = Instant::now() + LONGEST;
        loop {
            if let Ok(message) = self.messages.try_recv() {
                return message;
            }
            assert!(Instant::now() < deadline, "no message in time");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn messages(&mut self) -> Vec<Message> {
        iter::from_fn(|| self.messages.try_recv().ok()).collect()
    }

    fn heard_frames(&self) -> usize {
        let sound = self.devices.played_on("speakers");
        let frames = sound.as_chunks::<CHANNELS>().0.iter();
        frames.filter(|frame| **frame != [0.0, 0.0]).count()
    }
}

impl<P: StreamProvider> Drop for Rig<P> {
    fn drop(&mut self) {
        self.close();
    }
}

fn current(view: &View) -> Option<String> {
    let entry = view.queue.current()?;
    Some(entry.song.id.as_str().to_owned())
}

fn entry(view: &View, place: usize) -> EntryId {
    view.queue.entries().nth(place).unwrap().id
}

fn assert_about(frames: usize, wanted: usize) {
    assert!(
        frames.abs_diff(wanted) < 1_000,
        "{frames} instead of {wanted}"
    );
}

#[test]
fn a_queue_plays_to_its_end_and_can_start_again() {
    let mut rig = Rig::new();
    let songs = songs(3);
    rig.playable(&songs);
    rig.play(&songs);
    rig.until_song(&songs[2]);
    let view = rig.until_state(PlayState::Idle);
    assert_about(rig.heard_frames(), 3 * FRAMES_IN_A);
    assert_eq!(rig.provider.asked().len(), 3);
    assert_eq!(current(&view).unwrap(), songs[2].id.as_str());
    assert_eq!(rig.position().at, Duration::ZERO);
    assert_eq!(rig.messages(), []);
    rig.send(Command::Play);
    rig.until("four songs heard", |_| {
        rig.heard_frames() > 4 * FRAMES_IN_A - 1_000
    });
    assert_eq!(rig.provider.asked().len(), 3);
}

#[test]
fn twenty_quick_presses_of_next_ask_for_few_songs() {
    let rig = Rig::slow();
    let songs = songs(30);
    rig.playable(&songs);
    rig.play(&songs);
    rig.until_playing(&songs[0]);
    std::thread::sleep(quick().between_jumps);
    let before = rig.provider.asked().len();
    for _ in 0..20 {
        rig.send(Command::Next);
        std::thread::sleep(Duration::from_millis(5));
    }
    rig.until_playing(&songs[20]);
    let asked = &rig.provider.asked()[before..];
    assert!(asked.len() <= 4, "{asked:?}");
    assert!(asked.contains(&songs[20].id.as_str().to_owned()));
}

#[test]
fn the_prepared_song_starts_at_once_and_without_another_request() {
    let rig = Rig::slow();
    let songs = songs(2);
    rig.playable(&songs);
    rig.play(&songs);
    rig.until("the next song is found", |_| rig.asked_for(&songs[1]) == 1);
    rig.until_playing(&songs[0]);
    rig.send(Command::Next);
    rig.until_playing(&songs[1]);
    assert_eq!(rig.provider.asked().len(), 2);
}

#[test]
fn unavailable_songs_are_marked_and_passed() {
    let mut rig = Rig::new();
    let songs = songs(4);
    rig.playable(&[songs[1].clone(), songs[3].clone()]);
    let gone = ResolveError::Unavailable(Reason::Gone);
    rig.provider.always_fails(&songs[0], gone.clone());
    rig.provider
        .always_fails(&songs[2], ResolveError::NeedsAccount(Reason::Age));
    rig.play(&songs);
    assert_eq!(
        rig.message(),
        Message::CannotPlay {
            song: Arc::new(songs[0].clone()),
            why: gone
        }
    );
    rig.until_song(&songs[3]);
    let view = rig.until_state(PlayState::Idle);
    let blocked: Vec<_> = view.queue.entries().map(|entry| entry.blocked).collect();
    assert_eq!(blocked, [Some(Reason::Gone), None, Some(Reason::Age), None]);
    assert_about(rig.heard_frames(), 2 * FRAMES_IN_A);
}

#[test]
fn five_failures_in_a_row_stop_and_nothing_loops() {
    let mut rig = Rig::new();
    let songs = songs(8);
    for song in &songs {
        rig.provider.always_fails(song, ResolveError::Refused);
    }
    rig.send(Command::Repeat(Repeat::All));
    rig.play(&songs);
    rig.until_state(PlayState::Loading);
    rig.until_state(PlayState::Paused);
    let messages = rig.messages();
    assert_eq!(messages.len(), 6);
    assert_eq!(messages[5], Message::StoppedAfterFailures);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(rig.provider.asked().len(), 5);
}

#[test]
fn a_queue_with_nothing_playable_left_says_so() {
    let mut rig = Rig::new();
    let songs = songs(3);
    for song in &songs {
        let gone = ResolveError::Unavailable(Reason::Gone);
        rig.provider.always_fails(song, gone);
    }
    rig.send(Command::Repeat(Repeat::All));
    rig.play(&songs);
    rig.until_state(PlayState::Loading);
    rig.until_state(PlayState::Idle);
    assert_eq!(rig.messages().last(), Some(&Message::NothingLeftToPlay));
    assert_eq!(rig.provider.asked().len(), 3);
}

#[test]
fn a_wrong_clock_stops_the_music_without_blaming_the_song() {
    let mut rig = Rig::new();
    let songs = songs(1);
    rig.playable(&songs);
    rig.provider.fails_once(&songs[0], ResolveError::Untrusted);
    rig.play(&songs);
    assert_eq!(rig.message(), Message::Untrusted);
    rig.until_state(PlayState::Paused);
    rig.send(Command::Play);
    rig.until_state(PlayState::Idle);
    assert_about(rig.heard_frames(), FRAMES_IN_A);
}

#[test]
fn a_missing_connection_is_waited_for() {
    let mut rig = Rig::new();
    let songs = songs(1);
    rig.playable(&songs);
    rig.provider.always_fails(&songs[0], ResolveError::Offline);
    rig.play(&songs);
    rig.until_state(PlayState::Reconnecting);
    assert_eq!(rig.message(), Message::Offline);
    rig.until_state(PlayState::Paused);
    rig.provider.works_again(&songs[0]);
    rig.provider.fails_once(&songs[0], ResolveError::Offline);
    rig.send(Command::Play);
    rig.until_state(PlayState::Idle);
    assert_about(rig.heard_frames(), FRAMES_IN_A);
    assert_eq!(rig.messages(), []);
}

#[test]
fn too_many_songs_wait_for_a_free_place() {
    let mut rig = Rig::new();
    let songs = songs(1);
    rig.playable(&songs);
    let retry_in = Duration::from_millis(50);
    rig.provider
        .fails_once(&songs[0], ResolveError::TooManySongs { retry_in });
    rig.play(&songs);
    assert_eq!(rig.message(), Message::TooManySongs { retry_in });
    rig.until_playing(&songs[0]);
}

#[test]
fn a_removed_or_moved_song_never_starts_after_it_was_prepared() {
    let rig = Rig::slow();
    let songs = songs(4);
    rig.playable(&songs);
    rig.play(&songs);
    rig.until("the next song is found", |_| rig.asked_for(&songs[1]) == 1);
    let view = rig.until_playing(&songs[0]);
    rig.send(Command::Remove(vec![entry(&view, 1)]));
    rig.until("another song is found", |_| rig.asked_for(&songs[2]) == 1);
    let (moved, place) = (entry(&view, 3), 1);
    rig.send(Command::MoveEntry {
        entry: moved,
        place,
    });
    rig.until("the moved song is found", |_| rig.asked_for(&songs[3]) == 1);
    let view = rig.until("the first song ends", |view| {
        current(view).as_deref() != Some(songs[0].id.as_str())
    });
    assert_eq!(current(&view).unwrap(), songs[3].id.as_str());
    rig.until_playing(&songs[3]);
}

#[test]
fn removing_the_current_song_goes_on_with_the_next() {
    let rig = Rig::slow();
    let songs = songs(2);
    rig.playable(&songs);
    rig.play(&songs);
    let view = rig.until_playing(&songs[0]);
    rig.send(Command::Remove(vec![entry(&view, 0)]));
    let view = rig.until_playing(&songs[1]);
    rig.send(Command::Remove(vec![entry(&view, 0)]));
    let view = rig.until_state(PlayState::Idle);
    assert!(view.queue.is_empty());
}

#[test]
fn a_cleared_queue_comes_back() {
    let rig = Rig::slow();
    let songs = songs(5);
    rig.playable(&songs);
    rig.play(&songs);
    rig.until_playing(&songs[0]);
    rig.send(Command::Clear);
    let view = rig.until("one song is left", |view| view.queue.len() == 1);
    assert!(view.now.can_undo_clear);
    rig.send(Command::UndoClear);
    let view = rig.until("all are back", |view| view.queue.len() == 5);
    assert!(!view.now.can_undo_clear);
    assert_eq!(view.now.state, PlayState::Playing);
}

#[test]
fn one_song_can_repeat() {
    let rig = Rig::new();
    let songs = songs(2);
    rig.playable(&songs);
    rig.send(Command::Repeat(Repeat::One));
    rig.play(&songs);
    rig.until("three rounds", |_| rig.heard_frames() > 3 * FRAMES_IN_A);
    let view = rig.view();
    assert_eq!(current(&view).unwrap(), songs[0].id.as_str());
    assert_eq!(rig.asked_for(&songs[1]), 0);
}

#[test]
fn similar_songs_follow_the_last_one() {
    let mut rig = Rig::new();
    rig.settings.similar_songs_at_end = true;
    rig.send(Command::UseSettings(rig.settings.clone()));
    let songs = songs(4);
    rig.playable(&songs);
    let found = vec![songs[0].clone(), songs[1].clone(), songs[2].clone()];
    rig.provider.finds_similar(found);
    rig.provider.finds_similar(vec![songs[3].clone()]);
    rig.play(&songs[..1]);
    rig.until_song(&songs[3]);
    let view = rig.until_state(PlayState::Idle);
    assert_eq!(view.queue.len(), 4);
    assert_about(rig.heard_frames(), 4 * FRAMES_IN_A);
    let asked = rig.provider.similar_asked();
    assert_eq!(asked[0], SimilarTo::Song(songs[0].id.clone()));
    assert!(matches!(asked[1], SimilarTo::More(_)));
    assert_eq!(asked.len(), 3);
}

#[test]
fn next_on_the_last_song_brings_a_similar_one() {
    let mut rig = Rig::slow();
    let songs = songs(2);
    rig.playable(&songs);
    rig.play(&songs[..1]);
    rig.until_playing(&songs[0]);
    rig.send(Command::Next);
    assert_eq!(rig.message(), Message::NothingLeftToPlay);
    assert_eq!(rig.view().now.state, PlayState::Playing);
    rig.provider.finds_similar(vec![songs[1].clone()]);
    rig.settings.similar_songs_at_end = true;
    rig.send(Command::UseSettings(rig.settings.clone()));
    rig.send(Command::Next);
    rig.until_playing(&songs[1]);
}

#[test]
fn a_station_plays_and_a_missing_one_changes_nothing() {
    let mut rig = Rig::slow();
    let songs = songs(3);
    rig.playable(&songs);
    rig.play(&songs[..1]);
    rig.until_playing(&songs[0]);
    let station = Command::PlaySimilar(SimilarTo::Song(songs[0].id.clone()));
    rig.send(station.clone());
    let why = ResolveError::TimedOut;
    assert_eq!(rig.message(), Message::NothingSimilar(why));
    assert_eq!(rig.view().queue.len(), 1);
    rig.provider.finds_similar(songs[1..].to_vec());
    rig.send(station);
    let view = rig.until_playing(&songs[1]);
    assert_eq!(view.queue.len(), 2);
}

#[test]
fn queue_place_and_volume_are_back_after_a_restart() {
    let mut rig = Rig::slow();
    let songs = songs(3);
    rig.playable(&songs);
    let origin = Named {
        name: "Mix".to_owned(),
        page: None,
    };
    rig.send(Command::PlaySongs {
        songs: songs.clone(),
        origin: Some(origin.clone()),
        first: 1,
        from: Duration::ZERO,
    });
    rig.send(Command::SetVolume(Volume::from(35)));
    rig.send(Command::Mute(true));
    rig.until("a second has passed", |_| {
        rig.position().at > Duration::from_secs(1)
    });
    rig.send(Command::Pause);
    rig.until_state(PlayState::Paused);
    std::thread::sleep(Duration::from_millis(300));
    let (before, place) = (rig.view(), rig.position());
    let asked = rig.provider.asked().len();
    rig.restart();
    let after = rig.until_state(PlayState::Paused);
    assert_eq!(after.queue.saved(), before.queue.saved());
    let entry = after.queue.current().unwrap();
    assert_eq!(entry.origin.as_deref(), Some(&origin));
    assert_eq!(rig.position().entry, place.entry);
    let moved = rig.position().at.abs_diff(place.at);
    assert!(moved < Duration::from_millis(2), "{moved:?}");
    assert_eq!((after.now.volume.percent(), after.now.is_muted), (35, true));
    assert_eq!(rig.provider.asked().len(), asked);
    rig.send(Command::Play);
    rig.until_playing(&songs[1]);
    assert!(rig.position().at >= place.at - Duration::from_millis(2));
}

#[test]
fn previous_restarts_a_song_that_played_for_a_while() {
    let rig = Rig::slow();
    let songs = songs(2);
    rig.playable(&songs);
    rig.send(Command::PlaySongs {
        songs: songs.clone(),
        origin: None,
        first: 1,
        from: Duration::from_millis(3_050),
    });
    rig.until("it plays late", |_| {
        rig.position().at > Duration::from_secs(3)
    });
    rig.send(Command::Pause);
    rig.send(Command::Previous);
    rig.until("it is at its start", |_| {
        rig.position().at < Duration::from_secs(1)
    });
    assert_eq!(current(&rig.view()).unwrap(), songs[1].id.as_str());
    rig.send(Command::Previous);
    rig.until_playing(&songs[0]);
}

#[test]
fn a_song_paused_while_it_is_searched_stays_paused() {
    let rig = Rig::new();
    let songs = songs(1);
    rig.playable(&songs);
    rig.provider.takes(Duration::from_millis(100));
    rig.play(&songs);
    rig.until_state(PlayState::Loading);
    rig.send(Command::Pause);
    rig.until_state(PlayState::Paused);
    rig.until("the song is found", |view| view.now.way.is_some());
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(rig.heard_frames(), 0);
    rig.send(Command::Toggle);
    rig.until_state(PlayState::Idle);
    assert_about(rig.heard_frames(), FRAMES_IN_A);
}

#[test]
fn a_stream_that_keeps_failing_is_given_up() {
    let mut rig = Rig::new();
    let songs = songs(2);
    rig.playable(&songs[1..]);
    let refused = rig.server.tone("b.webm");
    rig.server.trouble("b.webm", Trouble::Status(403));
    rig.provider.plays(&songs[0], refused);
    rig.play(&songs);
    assert_eq!(
        rig.message(),
        Message::CannotPlay {
            song: Arc::new(songs[0].clone()),
            why: ResolveError::Refused,
        }
    );
    assert_eq!(rig.asked_for(&songs[0]), 6);
    rig.until_song(&songs[1]);
    rig.until_state(PlayState::Idle);
    assert_about(rig.heard_frames(), FRAMES_IN_A);
}

#[test]
fn a_damaged_song_without_internet_is_passed() {
    let mut rig = Rig::new();
    let songs = songs(2);
    rig.playable(&songs[1..]);
    let broken = rig.server.file("broken.webm", vec![3; 9_000]);
    rig.provider.plays(&songs[0], broken);
    rig.play(&songs);
    rig.until("it is found", |view| view.now.way.is_some());
    rig.provider.always_fails(&songs[0], ResolveError::Offline);
    let damaged = Message::SavedSongDamaged(Arc::new(songs[0].clone()));
    assert_eq!(rig.message(), damaged);
    assert!(rig.provider.reports().contains(&Why::Damaged));
    rig.until_song(&songs[1]);
}

#[test]
fn a_folder_that_cannot_be_written_stops_no_music() {
    let mut rig = Rig::new();
    let songs = songs(2);
    rig.playable(&songs);
    let audio = rig.server.folders().audio();
    fs::remove_dir_all(&audio).unwrap();
    fs::write(&audio, "not a folder").unwrap();
    rig.play(&songs);
    assert_eq!(rig.message(), Message::CannotKeepSongs);
    rig.until_song(&songs[1]);
    rig.until_state(PlayState::Idle);
    assert_about(rig.heard_frames(), 2 * FRAMES_IN_A);
    assert_eq!(rig.messages(), []);
}

fn player_answer(server: &SoundServer, file: &str) -> Vec<u8> {
    let stream = server.tone(file);
    let serenade_core::stream::StreamSource::File { length, .. } = stream.source else {
        unreachable!()
    };
    let answer = json!({
        "playabilityStatus": { "status": "OK" },
        "videoDetails": { "lengthSeconds": "6" },
        "streamingData": {
            "expiresInSeconds": "21540",
            "hlsManifestUrl": "https://manifest.googlevideo.com/overview.m3u8",
            "adaptiveFormats": [{
                "itag": 251,
                "mimeType": "audio/webm; codecs=\"opus\"",
                "bitrate": 1,
                "contentLength": length.to_string(),
                "approxDurationMs": "5873",
                "url": format!("https://r1.googlevideo.com/videoplayback/{file}?itag=251"),
            }],
        },
    });
    answer.to_string().into_bytes()
}

fn with_real_provider(file: &str, devices: FakeDevices) -> Rig<Resolver> {
    let server = SoundServer::start();
    server.segments(&[
        ("b0.aac", 2.020_136),
        ("b1.aac", 1.996_916),
        ("b2.aac", 1.878_617),
    ]);
    let answer = player_answer(&server, file);
    server.file("player", answer);
    let visitor = json!({ "responseContext": { "visitorData": "visitor" } });
    server.file("visitor_id", visitor.to_string().into_bytes());
    Rig::with(server, devices, without_similar(), |server, net| {
        let solver = Arc::new(SolverKeeper::new(net.clone(), server.folders().solver()));
        let tube = Arc::new(Tube::new(net, Place::default(), None));
        let (store, songs) = (server.store().clone(), server.songs().clone());
        Resolver::new(tube, store, songs, solver)
    })
}

#[test]
fn a_cut_file_goes_on_as_hls_in_the_middle_of_the_song() {
    let cut = Trouble::StatusFrom(256 << 10, 403);
    let rig = with_real_provider("b_large.webm", FakeDevices::plugged(&["speakers"]));
    rig.server.trouble("b_large.webm", cut);
    rig.play(&songs(1));
    let ways = Mutex::new(Vec::new());
    rig.until("the song has ended", |view| {
        let way = view.now.way.as_ref().map(ToString::to_string);
        let mut ways = ways.lock().unwrap();
        if let Some(way) = way.filter(|way| ways.last() != Some(way)) {
            ways.push(way);
        }
        !ways.is_empty() && view.now.state == PlayState::Idle
    });
    assert_eq!(
        ways.into_inner().unwrap(),
        ["visionos.file", "visionos.hls"]
    );
    let asked = |name: &str| {
        let asked = rig.server.asked();
        asked.iter().filter(|it| it.starts_with(name)).count()
    };
    assert_eq!((asked("visitor_id"), asked("player")), (2, 3));
    let wanted = FRAMES_IN_BOTH - FRAMES_IN_A;
    assert!(rig.heard_frames().abs_diff(wanted) < 3_000);
    let sound = rig.devices.played_on("speakers");
    let start = sound.iter().position(|sample| *sample != 0.0).unwrap();
    let from_file = &sound[start - start % CHANNELS..][..3 * 48_000 * CHANNELS];
    let reference = perfect_tone(FRAMES_IN_A, from_file.len() / CHANNELS);
    assert!(noise_db(&from_file[9_600..], &reference[9_600..]) < -20.0);
}

#[test]
fn a_kept_song_plays_without_internet() {
    let mut rig = with_real_provider("b.webm", FakeDevices::plugged(&["speakers"]));
    let songs = songs(1);
    rig.play(&songs);
    rig.until_playing(&songs[0]);
    rig.until_state(PlayState::Idle);
    rig.close();
    let kept = rig.server.songs().find(&songs[0].id);
    assert!(kept.len() == 1 && kept[0].is_complete());

    let before = rig.server.asked().len();
    let net = Net::with_stand_in("127.0.0.1:9".parse().unwrap()).unwrap();
    let solver = Arc::new(SolverKeeper::new(
        net.clone(),
        rig.server.folders().solver(),
    ));
    let tube = Arc::new(Tube::new(net, Place::default(), None));
    let (store, kept) = (rig.server.store().clone(), rig.server.songs().clone());
    rig.provider = Arc::new(Resolver::new(tube, store, kept, solver));
    rig.restart();
    rig.send(Command::Play);
    rig.until("both rounds are heard", |view| {
        view.now
            .way
            .as_ref()
            .is_some_and(|way| way.to_string() == "store")
            && view.now.state == PlayState::Idle
    });
    assert_about(rig.heard_frames(), 2 * (FRAMES_IN_BOTH - FRAMES_IN_A));
    assert_eq!(rig.server.asked().len(), before);
}

#[test]
fn signed_rules_reach_a_running_player() {
    let mut rig = with_real_provider("b.webm", FakeDevices::plugged(&["speakers"]));
    let pair = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap();
    let mut rules = Rules::built_in();
    rules.serial += 1;
    rules.clients.get_mut("visionos").unwrap().version = "77.7".to_owned();
    let text = serde_json::to_string(&rules).unwrap();
    let comment = signed_as(&rules);
    let signature = minisign::sign(None, &pair.sk, text.as_bytes(), Some(&comment), None);
    let signature = signature.unwrap().into_string();
    rig.server.file("rules.json", text.into_bytes());
    rig.server
        .file("rules.json.minisig", signature.into_bytes());
    let public = pair.pk.to_box().unwrap().into_string();
    let net = Net::with_stand_in(rig.server.address()).unwrap();
    let keys = Keys::read(&public, "", "").unwrap();
    rig.feed = Some(Arc::new(Feed::new(net, rig.server.folders().rules(), keys)));
    rig.restart();
    assert_eq!(rig.message(), Message::NewRules(rules.serial));
    rig.play(&songs(1));
    rig.until("the song is found", |view| view.now.way.is_some());
    let sent = rig.server.bodies_sent_to("player");
    assert!(sent.last().unwrap().contains("\"clientVersion\":\"77.7\""));
}
