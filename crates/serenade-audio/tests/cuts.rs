mod rig;

use std::{ops::Range, time::Duration};

use rig::{ONE, Rig, TWO, alone, has_click};
use serenade_audio::{CHANNELS, Command, Event, Join, PlayState};
use serenade_core::{
    cuts::Cuts,
    effects::{Crossfade, Effects, Pitch, Speed, Tune},
    stream::{LoadId, Stream, Why},
};
use serenade_testkit::{FakeDevices, Trouble, noise_db};

const SECOND: usize = 48_000;
const LENGTH: usize = 12;

fn at(seconds: f64) -> Duration {
    Duration::from_secs_f64(seconds)
}

fn clicking(rig: &Rig) -> Stream {
    let mut stream = rig.server.tone("clicks.webm");
    stream.duration = at(LENGTH as f64);
    stream
}

fn cut(rig: &Rig, load: LoadId, parts: &[Range<f64>]) {
    let parts = parts.iter().map(|part| at(part.start)..at(part.end));
    let cuts = Cuts::new(parts, at(LENGTH as f64));
    rig.engine.send(Command::Cut { load, cuts });
}

fn seconds(sound: &[f32]) -> f64 {
    (sound.len() / CHANNELS) as f64 / SECOND as f64
}

fn samples(seconds: f64) -> usize {
    (seconds * SECOND as f64) as usize * CHANNELS
}

fn seconds_of_clicks(sound: &[f32]) -> Vec<f64> {
    let mut found: Vec<usize> = Vec::new();
    for (at, frame) in sound.as_chunks::<CHANNELS>().0.iter().enumerate() {
        let is_new = found.last().is_none_or(|last| at - last > SECOND / 5);
        if frame[0].abs() > 0.2 && is_new {
            found.push(at);
        }
    }
    let rounded = |at: &usize| (*at as f64 / SECOND as f64 * 100.0).round() / 100.0;
    found.iter().map(rounded).collect()
}

fn places(events: &[Event]) -> Vec<f64> {
    let place = |event: &Event| match event {
        Event::Position { at, .. } => Some(at.as_secs_f64()),
        _ => None,
    };
    events.iter().filter_map(place).collect()
}

#[test]
fn parts_are_left_out_without_a_gap_or_a_click() {
    let whole = alone(|server| server.tone("clicks.webm"));
    let mut rig = Rig::new();
    let stream = clicking(&rig);
    rig.load(ONE, &stream);
    cut(&rig, ONE, &[0.0..1.5, 4.5..7.2, 9.6..12.0]);
    let events = rig.until_idle();
    assert!(events.contains(&Event::Ended(ONE)));
    let heard = rig.heard();
    assert!((seconds(&heard) - 5.4).abs() < 0.001, "{}", seconds(&heard));
    assert_eq!(seconds_of_clicks(&heard), [0.5, 1.5, 2.5, 3.8, 4.8]);
    assert!(!has_click(&heard[samples(2.6)..samples(3.7)]));
    let kept = &heard[samples(0.6)..samples(2.9)];
    assert!(noise_db(kept, &whole[samples(2.1)..samples(4.4)]) < -60.0);
    let after = &heard[samples(3.1)..samples(5.3)];
    assert!(noise_db(after, &whole[samples(7.3)..samples(9.5)]) < -60.0);
    let places = places(&events);
    assert!((places.last().unwrap() - 9.6).abs() < 0.05, "{places:?}");
    assert!(!places.iter().any(|place| (0.1..1.4).contains(place)));
}

#[test]
fn a_part_that_becomes_known_late_is_left_as_soon_as_possible() {
    let mut rig = Rig::on(FakeDevices::plugged(&["speakers"]).in_real_time());
    let stream = clicking(&rig);
    rig.load(ONE, &stream);
    rig.until(&Event::Started(ONE));
    cut(&rig, ONE, &[0.0..8.5]);
    rig.until_idle();
    let heard = seconds(&rig.heard());
    assert!((3.5..4.5).contains(&heard), "{heard}");
}

#[test]
fn a_seek_into_a_part_plays_it() {
    let mut rig = Rig::new();
    let stream = clicking(&rig);
    rig.load_at(ONE, &stream, at(5.0));
    cut(&rig, ONE, &[4.5..7.5, 9.5..12.0]);
    rig.until_idle();
    assert!((seconds(&rig.heard()) - 4.5).abs() < 0.001);
    let mut rig = Rig::on(FakeDevices::plugged(&["speakers"]).in_real_time());
    let stream = clicking(&rig);
    rig.load(ONE, &stream);
    cut(&rig, ONE, &[0.0..3.5, 9.5..12.0]);
    rig.until(&Event::Started(ONE));
    rig.engine.send(Command::Seek(at(10.0)));
    let events = rig.until_idle();
    assert!((places(&events).last().unwrap() - 12.0).abs() < 0.05);
}

#[test]
fn a_song_that_starts_again_leaves_its_beginning_out_again() {
    let mut rig = Rig::new();
    let stream = clicking(&rig);
    rig.load(ONE, &stream);
    cut(&rig, ONE, &[0.0..8.5]);
    rig.until_idle();
    rig.engine.send(Command::Play);
    let events = rig.until_idle();
    assert!(places(&events).iter().all(|place| *place >= 8.4));
    let heard = seconds_of_clicks(&rig.heard());
    assert_eq!(heard.len(), 6, "{heard:?}");
}

#[test]
fn the_next_song_follows_the_last_sound_that_is_wanted() {
    for (seconds_of_fade, wanted) in [(0, 6.0), (1, 5.0)] {
        let mut rig = Rig::new();
        rig.set_effects(Effects {
            crossfade: Crossfade::from(seconds_of_fade),
            ..Effects::default()
        });
        let stream = clicking(&rig);
        rig.load(ONE, &stream);
        cut(&rig, ONE, &[3.0..12.0]);
        rig.prepare(TWO, &stream, Join::Other);
        cut(&rig, TWO, &[0.0..9.0]);
        let events = rig.until_idle();
        let told = |wanted: &Event| events.iter().position(|event| event == wanted);
        assert!(told(&Event::Ended(ONE)) < told(&Event::Started(TWO)));
        let heard = seconds(&rig.heard());
        assert!((heard - wanted).abs() < 0.03, "{heard}");
    }
}

#[test]
fn parts_are_left_out_at_every_speed_and_with_skipped_silence() {
    let tunes = [(150, 0, false), (75, 3, false), (100, 0, true)];
    for (percent, semitones, skips_silence) in tunes {
        let mut rig = Rig::new();
        rig.set_effects(Effects {
            tune: Tune {
                speed: Speed::from_percent(percent),
                pitch: Pitch::from_semitones(semitones),
            },
            skips_silence,
            ..Effects::default()
        });
        let stream = clicking(&rig);
        rig.load(ONE, &stream);
        cut(&rig, ONE, &[2.5..5.5, 9.5..12.0]);
        let events = rig.until_idle();
        let heard = seconds(&rig.heard()) * f64::from(percent) / 100.0;
        assert!((heard - 6.5).abs() < 0.2, "{percent}: {heard}");
        let places = places(&events);
        assert!(!places.iter().any(|place| (2.7..5.4).contains(place)));
        assert!(places.last().unwrap() < &9.7);
    }
}

#[test]
fn parts_can_be_taken_back() {
    let mut rig = Rig::new();
    let stream = clicking(&rig);
    rig.load(ONE, &stream);
    cut(&rig, ONE, &[2.5..5.5]);
    cut(&rig, ONE, &[]);
    rig.until_idle();
    assert!((seconds(&rig.heard()) - LENGTH as f64).abs() < 0.001);
}

#[test]
fn another_source_leaves_the_same_parts_out() {
    let mut rig = Rig::new();
    let broken = rig.server.file("broken.webm", vec![3; 9_000]);
    rig.load(ONE, &broken);
    cut(&rig, ONE, &[2.5..5.5, 9.5..12.0]);
    let why = Why::Damaged;
    rig.until(&Event::NeedStream { load: ONE, why });
    let stream = clicking(&rig);
    rig.engine.send(Command::Replace { load: ONE, stream });
    rig.until_idle();
    let heard = seconds(&rig.heard());
    assert!(heard < 7.0 && heard > 6.4, "{heard}");
}

#[test]
fn a_slow_line_plays_the_part_until_the_sound_behind_it_is_there() {
    let mut rig = Rig::on(FakeDevices::plugged(&["speakers"]).in_real_time());
    let stream = rig.server.segments(&[
        ("b0.aac", 2.020_136),
        ("b1.aac", 1.996_916),
        ("b2.aac", 1.878_617),
    ]);
    rig.server
        .trouble("b2.aac", Trouble::Slow(Duration::from_secs(3)));
    rig.load(ONE, &stream);
    cut(&rig, ONE, &[2.2..4.2]);
    rig.until(&Event::State(PlayState::Playing));
    let events = rig.until_idle();
    assert!(!events.contains(&Event::State(PlayState::Loading)));
    let heard = rig.heard();
    assert!(!has_click(&heard));
    let heard = seconds(&heard);
    assert!((4.4..5.6).contains(&heard), "{heard}");
}
