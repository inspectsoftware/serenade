use std::time::{Duration, Instant};

use serenade_audio::{CHANNELS, Command, DeviceState, Engine, Event, Join, PlayState};
use serenade_core::{
    Volume,
    stream::{LoadId, Stream, Why},
};
use serenade_net::Net;
use serenade_testkit::{
    FRAMES_IN_A, FRAMES_IN_BOTH, FakeDevices, SoundServer, Trouble, noise_db, perfect_tone,
};
use tokio::sync::mpsc::UnboundedReceiver;

const LONGEST: Duration = Duration::from_secs(20);
const SEGMENTS: [(&str, f64); 3] = [
    ("b0.aac", 2.020_136),
    ("b1.aac", 1.996_916),
    ("b2.aac", 1.878_617),
];
const STEEPEST_TONE_STEP: f32 = 0.0145;
const ENCODER_SETTLES: usize = 2_000;
const ONE: LoadId = LoadId(1);
const TWO: LoadId = LoadId(2);

struct Rig {
    engine: Engine,
    events: UnboundedReceiver<Event>,
    server: SoundServer,
    devices: FakeDevices,
}

impl Rig {
    fn new() -> Self {
        Self::on(FakeDevices::plugged(&["speakers"]))
    }

    fn on(devices: FakeDevices) -> Self {
        let server = SoundServer::start();
        let net = Net::with_stand_in(server.address()).unwrap();
        let for_engine = devices.clone();
        let make = move |notice| for_engine.with_notice(notice);
        let (songs, runtime) = (server.songs().clone(), server.runtime().clone());
        let (engine, events) = Engine::start(net, songs, runtime, make).unwrap();
        Self {
            server,
            devices,
            engine,
            events,
        }
    }

    fn load(&self, load: LoadId, stream: &Stream) {
        self.load_at(load, stream, Duration::ZERO);
    }

    fn load_at(&self, load: LoadId, stream: &Stream, start: Duration) {
        self.engine.send(Command::Load {
            load,
            stream: stream.clone(),
            start,
            play: true,
        });
    }

    fn prepare(&self, load: LoadId, stream: &Stream, join: Join) {
        let stream = stream.clone();
        self.engine.send(Command::Prepare { load, stream, join });
    }

    fn next(&mut self) -> Event {
        let deadline = Instant::now() + LONGEST;
        loop {
            if let Ok(event) = self.events.try_recv() {
                return event;
            }
            assert!(Instant::now() < deadline, "no event in time");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn until(&mut self, wanted: &Event) -> Vec<Event> {
        let mut seen = Vec::new();
        let deadline = Instant::now() + LONGEST;
        while seen.last() != Some(wanted) {
            assert!(Instant::now() < deadline, "{wanted:?} missing in {seen:?}");
            seen.push(self.next());
        }
        seen
    }

    fn until_idle(&mut self) -> Vec<Event> {
        self.until(&Event::State(PlayState::Idle))
    }

    fn heard(&self) -> Vec<f32> {
        trimmed(&self.devices.played_on("speakers"))
    }
}

fn trimmed(sound: &[f32]) -> Vec<f32> {
    let block = 480 * CHANNELS;
    let is_silent = |block: &&[f32]| block.iter().all(|sample| *sample == 0.0);
    let before = sound.chunks(block).take_while(is_silent).count() * block;
    let after = sound.iter().rev().take_while(|sample| **sample == 0.0);
    let end = sound.len() - after.count();
    sound[before..end.max(before)].to_vec()
}

fn alone(stream: impl Fn(&SoundServer) -> Stream) -> Vec<f32> {
    let mut rig = Rig::new();
    let stream = stream(&rig.server);
    rig.load(ONE, &stream);
    rig.until_idle();
    rig.heard()
}

fn has_click(sound: &[f32]) -> bool {
    let after_the_encoder_settled = sound.iter().skip(ENCODER_SETTLES * CHANNELS);
    let left: Vec<f32> = after_the_encoder_settled
        .step_by(CHANNELS)
        .copied()
        .collect();
    left.windows(2)
        .any(|pair| (pair[1] - pair[0]).abs() > STEEPEST_TONE_STEP * 1.6)
}

#[test]
fn joined_songs_equal_the_reference_sample_by_sample() {
    let mut rig = Rig::new();
    let [a, b] = ["a.webm", "b.webm"].map(|file| rig.server.tone(file));
    rig.load(ONE, &a);
    rig.until(&Event::NearEnd(ONE));
    rig.prepare(TWO, &b, Join::Album);
    let events = rig.until_idle();
    let joined = rig.heard();
    let mut reference = alone(|server| server.tone("a.webm"));
    assert_eq!(reference.len(), FRAMES_IN_A * CHANNELS);
    reference.extend(alone(|server| server.tone("b.webm")));
    assert_eq!(joined.len(), FRAMES_IN_BOTH * CHANNELS);
    assert!(joined == reference);
    assert!(noise_db(&joined, &perfect_tone(0, FRAMES_IN_BOTH)) < -20.0);
    let told = |wanted: &Event| events.iter().position(|event| event == wanted);
    assert!(told(&Event::Ended(ONE)) < told(&Event::Started(TWO)));
    assert!(told(&Event::Started(TWO)) < told(&Event::Ended(TWO)));
}

#[test]
fn a_song_without_padding_information_still_joins() {
    let mut rig = Rig::new();
    let (a, b) = (rig.server.tone("a.webm"), rig.server.segments(&SEGMENTS));
    rig.load(ONE, &a);
    rig.prepare(TWO, &b, Join::Album);
    rig.until_idle();
    let missing = (FRAMES_IN_BOTH * CHANNELS).abs_diff(rig.heard().len()) / CHANNELS;
    assert!(missing < 4_800, "{missing}");
}

#[test]
fn a_seek_goes_to_the_exact_frame_without_a_click() {
    let whole = alone(|server| server.tone("b.webm"));
    let mut rig = Rig::new();
    let stream = rig.server.tone("b.webm");
    rig.load(ONE, &stream);
    rig.until(&Event::Started(ONE));
    let to = Duration::from_secs(4);
    rig.engine.send(Command::Seek(to));
    rig.until(&Event::Position { load: ONE, at: to });
    let events = rig.until_idle();
    assert!(!events.contains(&Event::Started(ONE)));
    let heard = rig.heard();
    assert!(!has_click(&heard));
    let tail = &whole[(4 * 48_000 + 48_000) * CHANNELS..];
    assert!(noise_db(&heard[heard.len() - tail.len()..], tail) < -60.0);
}

#[test]
fn a_seek_past_the_end_ends_the_song() {
    let mut rig = Rig::new();
    let stream = rig.server.tone("a.webm");
    rig.load(ONE, &stream);
    rig.until(&Event::Started(ONE));
    rig.engine.send(Command::Seek(Duration::from_hours(1)));
    let events = rig.until_idle();
    assert!(events.contains(&Event::Ended(ONE)));
}

#[test]
fn skip_starts_the_prepared_song_at_once() {
    let mut rig = Rig::new();
    let [a, b] = ["a.webm", "b.webm"].map(|file| rig.server.tone(file));
    rig.load(ONE, &a);
    rig.prepare(TWO, &b, Join::Other);
    rig.until(&Event::Started(ONE));
    rig.engine.send(Command::Skip);
    let events = rig.until_idle();
    assert!(!events.contains(&Event::Ended(ONE)));
    assert!(events.contains(&Event::Started(TWO)));
    let heard = rig.heard();
    let second = &alone(|server| server.tone("b.webm"));
    assert!(heard[heard.len() - second.len()..] == *second);
    assert!(heard.len() < FRAMES_IN_BOTH * CHANNELS);
}

#[test]
fn twenty_quick_loads_play_only_the_last() {
    let mut rig = Rig::new();
    let [a, b] = ["a.webm", "b.webm"].map(|file| rig.server.tone(file));
    for load in 10..30 {
        rig.load(LoadId(load), &a);
    }
    rig.load(TWO, &b);
    let events = rig.until_idle();
    let started = |event: &&Event| matches!(event, Event::Started(_));
    let started: Vec<_> = events.iter().filter(started).collect();
    assert_eq!(started, [&Event::Started(TWO)]);
}

#[test]
fn pause_keeps_the_place_and_play_goes_on() {
    let mut rig = Rig::new();
    let stream = rig.server.tone("b.webm");
    rig.load_at(ONE, &stream, Duration::from_secs(1));
    rig.until(&Event::State(PlayState::Playing));
    rig.engine.send(Command::Pause);
    rig.until(&Event::State(PlayState::Paused));
    std::thread::sleep(Duration::from_millis(100));
    let so_far = rig.devices.played_on("speakers").len();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(rig.devices.played_on("speakers").len(), so_far);
    rig.engine.send(Command::Play);
    rig.until_idle();
    let heard = rig.heard();
    let wanted = (FRAMES_IN_BOTH - FRAMES_IN_A - 48_000) * CHANNELS;
    let silence_in_the_pause = heard.len() - wanted;
    assert!(silence_in_the_pause <= 2 * 480 * CHANNELS);
    assert!(!has_click(&heard));
}

#[test]
fn a_refused_song_plays_with_its_next_stream() {
    let mut rig = Rig::new();
    let stream = rig.server.tone("a.webm");
    rig.server.trouble("a.webm", Trouble::Status(403));
    rig.load(ONE, &stream);
    let why = Why::Refused;
    let seen = rig.until(&Event::NeedStream { load: ONE, why });
    assert!(seen.contains(&Event::State(PlayState::Loading)));
    rig.server.no_trouble("a.webm");
    rig.engine.send(Command::Replace { load: ONE, stream });
    rig.until_idle();
    assert_eq!(rig.heard().len(), FRAMES_IN_A * CHANNELS);
}

#[test]
fn a_song_cut_in_the_middle_goes_on_from_another_source() {
    let mut rig = Rig::new();
    rig.server.trouble("b1.aac", Trouble::Status(403));
    let stream = rig.server.segments(&SEGMENTS);
    rig.load(ONE, &stream);
    let why = Why::Cut;
    rig.until(&Event::NeedStream { load: ONE, why });
    let stream = rig.server.tone("b.webm");
    rig.engine.send(Command::Replace { load: ONE, stream });
    let events = rig.until_idle();
    assert!(!events.contains(&Event::Started(TWO)));
    let heard = rig.heard();
    let wanted = (FRAMES_IN_BOTH - FRAMES_IN_A) * CHANNELS;
    assert!(heard.len().abs_diff(wanted) < 200, "{}", heard.len());
    assert!(!has_click(&heard));
}

#[test]
fn a_damaged_song_goes_on_when_it_is_fetched_again() {
    let mut rig = Rig::new();
    let broken = rig.server.file("broken.webm", vec![3; 9_000]);
    rig.load(ONE, &broken);
    let why = Why::Damaged;
    rig.until(&Event::NeedStream { load: ONE, why });
    let stream = rig.server.tone("a.webm");
    rig.engine.send(Command::Replace { load: ONE, stream });
    rig.until_idle();
    let missing = (FRAMES_IN_A * CHANNELS).abs_diff(rig.heard().len());
    assert!(missing <= 2, "{missing}");
}

#[test]
fn a_dropped_line_shows_reconnecting_and_resumes() {
    let mut rig = Rig::new();
    let stream = rig.server.tone("a.webm");
    rig.server.trouble("a.webm", Trouble::Status(503));
    rig.load(ONE, &stream);
    rig.until(&Event::State(PlayState::Reconnecting));
    rig.server.no_trouble("a.webm");
    let events = rig.until_idle();
    let asks = |event: &Event| matches!(event, Event::NeedStream { .. });
    assert!(!events.iter().any(asks));
    assert_eq!(rig.heard().len(), FRAMES_IN_A * CHANNELS);
}

#[test]
fn album_songs_share_the_lower_gain_without_a_step() {
    let mut rig = Rig::new();
    let [mut a, mut b] = ["a.webm", "b.webm"].map(|file| rig.server.tone(file));
    a.loudness_db = Some(3.0);
    b.loudness_db = Some(9.0);
    rig.load(ONE, &a);
    rig.prepare(TWO, &b, Join::Album);
    rig.until_idle();
    let heard = rig.heard();
    let around = (FRAMES_IN_A - 2_400) * CHANNELS..(FRAMES_IN_A + 2_400) * CHANNELS;
    let loudest = |sound: &[f32]| sound.iter().fold(0.0_f32, |max, s| max.max(s.abs()));
    let (before, after) = heard[around].split_at(2_400 * CHANNELS);
    assert!((loudest(before) - loudest(after)).abs() < 0.01);
    assert!((loudest(&heard[heard.len() - 48_000..]) - 0.0887).abs() < 0.004);
}

#[test]
fn volume_zero_is_silent() {
    let mut rig = Rig::new();
    let stream = rig.server.tone("a.webm");
    rig.engine
        .send(Command::SetVolume(Volume::typed("0").unwrap()));
    rig.load(ONE, &stream);
    rig.until_idle();
    let heard = rig.devices.played_on("speakers");
    assert!(heard[960..].iter().all(|sample| *sample == 0.0));
}

#[test]
fn a_vanished_device_pauses_and_nothing_reaches_the_speakers() {
    let mut rig = Rig::on(FakeDevices::plugged(&["headphones", "speakers"]));
    let stream = rig.server.tone("b.webm");
    rig.load(ONE, &stream);
    rig.until(&Event::State(PlayState::Playing));
    rig.devices.unplug("headphones");
    rig.until(&Event::Device(DeviceState::Vanished));
    rig.until(&Event::State(PlayState::Paused));
    std::thread::sleep(Duration::from_millis(500));
    assert!(rig.devices.played_on("speakers").is_empty());
    rig.engine.send(Command::Play);
    rig.until_idle();
    assert!(!rig.devices.played_on("speakers").is_empty());
}

#[test]
fn without_the_switch_the_song_moves_to_the_new_default() {
    let mut rig = Rig::on(FakeDevices::plugged(&["headphones", "speakers"]));
    let stream = rig.server.tone("b.webm");
    rig.engine.send(Command::PauseOnLoss(false));
    rig.load(ONE, &stream);
    rig.until(&Event::State(PlayState::Playing));
    rig.devices.unplug("headphones");
    let events = rig.until_idle();
    assert!(!events.contains(&Event::State(PlayState::Paused)));
    assert!(!rig.devices.played_on("speakers").is_empty());
}

#[test]
fn a_new_format_reopens_the_same_device_at_the_same_place() {
    let mut rig = Rig::new();
    let stream = rig.server.tone("a.webm");
    rig.load(ONE, &stream);
    rig.until(&Event::State(PlayState::Playing));
    rig.devices.change_format();
    let events = rig.until_idle();
    assert_eq!(rig.devices.openings(), 2);
    assert!(!events.contains(&Event::State(PlayState::Paused)));
    let lost = FRAMES_IN_A * CHANNELS - rig.heard().len();
    assert!(lost <= 480 * CHANNELS, "{lost}");
}

#[test]
fn without_a_device_the_player_waits_for_play() {
    let mut rig = Rig::on(FakeDevices::default());
    let stream = rig.server.tone("a.webm");
    rig.load(ONE, &stream);
    rig.until(&Event::Device(DeviceState::NoDevice));
    rig.until(&Event::State(PlayState::Paused));
    rig.devices.plug("speakers");
    std::thread::sleep(Duration::from_millis(400));
    assert!(rig.heard().is_empty());
    rig.engine.send(Command::Play);
    rig.until_idle();
    assert_eq!(rig.heard().len(), FRAMES_IN_A * CHANNELS);
}

#[test]
fn stop_goes_quiet_and_idle() {
    let mut rig = Rig::new();
    let stream = rig.server.tone("b.webm");
    rig.load(ONE, &stream);
    rig.until(&Event::State(PlayState::Playing));
    rig.engine.send(Command::Stop);
    let events = rig.until_idle();
    assert!(!events.contains(&Event::Ended(ONE)));
    assert!(!has_click(&rig.heard()));
}
