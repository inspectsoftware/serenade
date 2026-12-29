mod rig;

use std::{f32::consts::TAU, time::Duration};

use rig::{ONE, Rig, TWO, alone};
use serenade_audio::{CHANNELS, Command, Event, Join};
use serenade_core::{
    effects::{Crossfade, Curve, Decibels, Effects, Pitch, Speed, Tune},
    stream::{LoadId, Stream},
};
use serenade_testkit::{FRAMES_IN_A, FRAMES_IN_BOTH, FakeDevices, Trouble};

const THREE: LoadId = LoadId(3);
const SECOND: usize = 48_000;
const FRAMES_IN_B: usize = FRAMES_IN_BOTH - FRAMES_IN_A;
const BLOCK: usize = 480;
const TONE_LOUDNESS: f32 = 0.25;

fn crossfade(seconds: u8) -> Effects {
    Effects {
        crossfade: Crossfade::from(seconds),
        ..Effects::default()
    }
}

fn tune(percent: u16, semitones: i8) -> Effects {
    Effects {
        tune: Tune {
            speed: Speed::from_percent(percent),
            pitch: Pitch::from_semitones(semitones),
        },
        ..Effects::default()
    }
}

fn no_silence() -> Effects {
    Effects {
        skips_silence: true,
        ..Effects::default()
    }
}

fn lasting(mut stream: Stream, frames: usize) -> Stream {
    stream.duration = Duration::from_micros(frames as u64 * 1_000 / 48);
    stream
}

fn both(rig: &Rig) -> [Stream; 2] {
    [("a.webm", FRAMES_IN_A), ("b.webm", FRAMES_IN_B)]
        .map(|(file, frames)| lasting(rig.server.tone(file), frames))
}

fn frames(sound: &[f32]) -> usize {
    sound.len() / CHANNELS
}

fn left(sound: &[f32]) -> Vec<f32> {
    sound.iter().step_by(CHANNELS).copied().collect()
}

fn steepest_step(sound: &[f32]) -> f32 {
    let left = left(sound);
    let steps = left.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    steps.fold(0.0, f32::max)
}

fn steepest_step_of_a_tone(hertz: f32, loudness: f32) -> f32 {
    loudness * TAU * hertz / SECOND as f32
}

fn loudest(sound: &[f32]) -> f32 {
    sound.iter().fold(0.0, |max, sample| max.max(sample.abs()))
}

fn clicks(sound: &[f32]) -> Vec<usize> {
    let mut found: Vec<usize> = Vec::new();
    for (at, sample) in left(sound).iter().enumerate() {
        let is_new = found.last().is_none_or(|last| at - last > SECOND / 5);
        if sample.abs() > 0.2 && is_new {
            found.push(at);
        }
    }
    found
}

#[test]
fn songs_cross_for_the_wanted_time_and_stay_whole_around_it() {
    let mut rig = Rig::new();
    rig.set_effects(crossfade(1));
    let [a, b] = both(&rig);
    rig.load(ONE, &a);
    rig.prepare(TWO, &b, Join::Other);
    let events = rig.until_idle();
    let told = |wanted: &Event| events.iter().position(|event| event == wanted);
    assert!(told(&Event::Ended(ONE)) < told(&Event::Started(TWO)));
    let heard = rig.heard();
    let crossed = FRAMES_IN_BOTH - frames(&heard);
    assert!(crossed.abs_diff(SECOND) <= 2 * BLOCK, "{crossed}");
    let first = alone(|server| server.tone("a.webm"));
    let second = alone(|server| server.tone("b.webm"));
    let before = (FRAMES_IN_A - crossed) * CHANNELS;
    assert!(heard[..before] == first[..before]);
    let after = heard.len() - (FRAMES_IN_B - crossed) * CHANNELS;
    assert!(heard[after..] == second[crossed * CHANNELS..]);
    let fade = &heard[before..after];
    assert!(loudest(fade) > TONE_LOUDNESS * 0.6 && loudest(fade) < TONE_LOUDNESS * 1.6);
    assert!(steepest_step(fade) < 1.6 * steepest_step_of_a_tone(440.0, TONE_LOUDNESS * 1.42));
}

#[test]
fn songs_that_belong_together_never_cross() {
    let mut rig = Rig::new();
    rig.set_effects(crossfade(12));
    let [a, b] = both(&rig);
    rig.load(ONE, &a);
    rig.prepare(TWO, &b, Join::Album);
    rig.until_idle();
    assert_eq!(frames(&rig.heard()), FRAMES_IN_BOTH);
}

#[test]
fn a_fade_takes_at_most_half_of_a_song() {
    let mut rig = Rig::new();
    rig.set_effects(crossfade(12));
    let [a, b] = both(&rig);
    rig.load(ONE, &a);
    rig.prepare(TWO, &b, Join::Other);
    rig.until_idle();
    let crossed = FRAMES_IN_BOTH - frames(&rig.heard());
    assert!(crossed.abs_diff(FRAMES_IN_A / 2) <= 2 * BLOCK, "{crossed}");
}

#[test]
fn a_song_that_is_late_starts_without_a_fade() {
    let mut rig = Rig::new();
    rig.set_effects(crossfade(1));
    let [a, b] = both(&rig);
    let late = Duration::from_millis(1_500);
    rig.server.trouble("b.webm", Trouble::Slow(late));
    rig.load(ONE, &a);
    rig.prepare(TWO, &b, Join::Other);
    rig.until_idle();
    let heard = rig.heard();
    assert!(frames(&heard) >= FRAMES_IN_BOTH);
    let first = alone(|server| server.tone("a.webm"));
    let second = alone(|server| server.tone("b.webm"));
    assert!(heard[..first.len()] == first);
    assert!(heard[heard.len() - second.len()..] == second);
}

#[test]
fn a_skip_in_a_fade_leaves_neither_song_behind() {
    let mut rig = Rig::on(FakeDevices::plugged(&["speakers"]).in_real_time());
    rig.set_effects(crossfade(1));
    let [a, b] = both(&rig);
    rig.load_at(ONE, &a, Duration::from_millis(1_500));
    rig.prepare(TWO, &b, Join::Other);
    rig.until(&Event::Started(TWO));
    rig.prepare(THREE, &a, Join::Other);
    rig.engine.send(Command::Skip);
    let events = rig.until_idle();
    assert!(events.contains(&Event::Started(THREE)));
    assert!(!events.contains(&Event::Ended(TWO)));
    let heard = rig.heard();
    let third = alone(|server| server.tone("a.webm"));
    let (before, after) = heard.split_at(heard.len() - third.len());
    assert!(after == third);
    assert!(steepest_step(before) < 1.6 * steepest_step_of_a_tone(440.0, TONE_LOUDNESS * 1.42));
}

#[test]
fn a_step_back_in_a_fade_plays_that_song_alone() {
    let mut rig = Rig::on(FakeDevices::plugged(&["speakers"]).in_real_time());
    rig.set_effects(crossfade(1));
    let [a, b] = both(&rig);
    rig.load_at(ONE, &a, Duration::from_millis(1_500));
    rig.prepare(TWO, &b, Join::Other);
    rig.until(&Event::Started(TWO));
    rig.engine.send(Command::Seek(Duration::from_secs(4)));
    rig.until_idle();
    let heard = rig.heard();
    let whole = alone(|server| server.tone("b.webm"));
    let settled = SECOND * CHANNELS;
    let tail = &heard[heard.len() - settled..];
    let wanted = &whole[whole.len() - settled..];
    let difference = tail.iter().zip(wanted).map(|(a, b)| (a - b).abs());
    assert!(difference.fold(0.0, f32::max) < 0.001);
}

#[test]
fn only_long_and_really_silent_parts_are_skipped() {
    let play = |effects| {
        let mut rig = Rig::new();
        rig.set_effects(effects);
        let stream = lasting(rig.server.tone("pauses.webm"), 15 * SECOND);
        rig.load(ONE, &stream);
        let events = rig.until_idle();
        let last = events.iter().rev().find_map(|event| match event {
            Event::Position { at, .. } => Some(*at),
            _ => None,
        });
        (rig.heard(), last.unwrap())
    };
    let (whole, _) = play(Effects::default());
    assert_eq!(frames(&whole), 15 * SECOND);
    let (cut, last_place) = play(no_silence());
    let first_and_last_silence = (4 + 3) * SECOND - 2 * SECOND / 2;
    let missing = frames(&whole) - frames(&cut);
    assert!(
        missing.abs_diff(first_and_last_silence) < SECOND / 10,
        "{missing}"
    );
    assert!(last_place.abs_diff(Duration::from_secs(15)) < Duration::from_millis(50));
    let quiet_music = |sound: &[f32]| {
        let soft = left(sound).chunks(BLOCK).map(loudest).collect::<Vec<_>>();
        soft.iter()
            .filter(|peak| (0.004..0.01).contains(*peak))
            .count()
    };
    assert!(quiet_music(&cut).abs_diff(quiet_music(&whole)) <= 5);
}

#[test]
fn silence_is_still_skipped_after_a_seek() {
    let mut rig = Rig::new();
    rig.set_effects(no_silence());
    let stream = lasting(rig.server.tone("pauses.webm"), 15 * SECOND);
    rig.load(ONE, &stream);
    rig.engine
        .send(Command::Seek(Duration::from_millis(11_500)));
    rig.until_idle();
    assert!(frames(&rig.heard()) < 3 * SECOND);
}

#[test]
fn silence_inside_a_fade_stays() {
    let mut rig = Rig::new();
    rig.set_effects(Effects {
        skips_silence: true,
        ..crossfade(4)
    });
    let pauses = lasting(rig.server.tone("pauses.webm"), 15 * SECOND);
    let next = lasting(rig.server.tone("clicks.webm"), 12 * SECOND);
    rig.load_at(ONE, &pauses, Duration::from_secs(8));
    rig.prepare(TWO, &next, Join::Other);
    rig.until(&Event::Ended(ONE));
    rig.until_idle();
    let second_clicks = clicks(&rig.heard()[3 * SECOND * CHANNELS + SECOND..]);
    let steady = second_clicks
        .windows(2)
        .filter(|pair| (pair[1] - pair[0]).abs_diff(SECOND) < 100);
    assert!(steady.count() >= 3, "{second_clicks:?}");
}

#[test]
fn every_band_at_its_loudest_stays_below_full_scale() {
    let mut rig = Rig::new();
    let loudest_curve = Curve {
        preamp: Decibels::MOST,
        bands: [Decibels::MOST; 10],
    };
    rig.set_effects(Effects {
        curve: loudest_curve,
        ..Effects::default()
    });
    let [_, b] = both(&rig);
    rig.load(ONE, &b);
    rig.until_idle();
    let heard = rig.heard();
    assert_eq!(frames(&heard), FRAMES_IN_B);
    let peak = loudest(&heard);
    assert!(peak <= 1.0 && peak > 0.9, "{peak}");
    let settled = &heard[SECOND * CHANNELS..];
    assert!(steepest_step(settled) < 1.2 * steepest_step_of_a_tone(440.0, 1.0));
}

#[test]
fn effects_switched_back_leave_the_song_as_it_was() {
    let mut rig = Rig::on(FakeDevices::plugged(&["speakers"]).in_real_time());
    let [_, b] = both(&rig);
    rig.load(ONE, &b);
    rig.until(&Event::Started(ONE));
    rig.set_effects(tune(130, 3));
    std::thread::sleep(Duration::from_millis(600));
    rig.set_effects(Effects::default());
    let events = rig.until_idle();
    assert!(events.contains(&Event::Ended(ONE)));
    let heard = rig.heard();
    let whole = alone(|server| server.tone("b.webm"));
    let tail = SECOND * CHANNELS;
    assert!(heard[heard.len() - tail..] == whole[whole.len() - tail..]);
}

#[test]
fn a_new_pitch_is_heard_soon_and_without_a_click() {
    let mut rig = Rig::on(FakeDevices::plugged(&["speakers"]).in_real_time());
    let [_, b] = both(&rig);
    rig.load(ONE, &b);
    rig.until(&Event::Started(ONE));
    std::thread::sleep(Duration::from_millis(500));
    let turns_in = |sound: &[f32]| {
        let rising = |pair: &&[f32]| pair[0] <= 0.0 && pair[1] > 0.0;
        left(sound).windows(2).filter(rising).count()
    };
    for (semitones, turns_in_50_ms) in [(12, 44), (-12, 11), (0, 22)] {
        let before = rig.devices.played_on("speakers").len();
        rig.set_effects(tune(100, semitones));
        std::thread::sleep(Duration::from_millis(700));
        let since = &rig.devices.played_on("speakers")[before..];
        let window = SECOND / 20 * CHANNELS;
        let is_new = |at: &usize| {
            let turns = turns_in(&since[*at..*at + window]);
            turns.abs_diff(turns_in_50_ms) <= 2
        };
        let changed = (0..since.len() - window).step_by(window / 5).find(is_new);
        let late = changed.unwrap() / CHANNELS;
        assert!(late < SECOND * 3 / 10, "{semitones}: {late} frames");
    }
    rig.until_idle();
    let step = steepest_step(&rig.heard()[2 * SECOND / 10..]);
    assert!(
        step < 1.6 * steepest_step_of_a_tone(880.0, TONE_LOUDNESS),
        "{step}"
    );
}

#[test]
fn the_position_stays_right_at_every_speed() {
    struct Told {
        heard: usize,
        at: f64,
        rate: f64,
    }
    let mut rig = Rig::on(FakeDevices::plugged(&["speakers"]).in_real_time());
    let stream = lasting(rig.server.tone("clicks.webm"), 12 * SECOND);
    rig.load(ONE, &stream);
    let mut told = Vec::new();
    let mut speeds = [(1.2, 50), (3.4, 200), (7.4, 125), (9.6, 100)]
        .into_iter()
        .peekable();
    loop {
        match rig.next() {
            Event::Position { at, rate, .. } => {
                let heard = frames(&rig.devices.played_on("speakers"));
                let at = at.as_secs_f64();
                told.push(Told { heard, at, rate });
                if let Some((_, percent)) = speeds.next_if(|(from, _)| at >= *from) {
                    rig.set_effects(tune(percent, 0));
                }
            }
            Event::Ended(ONE) => break,
            _ => {}
        }
    }
    let clicks = clicks(&rig.devices.played_on("speakers"));
    assert_eq!(clicks.len(), 11, "{clicks:?}");
    let mut errors = Vec::new();
    for (second, pair) in clicks.windows(2).enumerate() {
        let rate = SECOND as f64 / (pair[1] - pair[0]) as f64;
        let is_steady = |told: &&Told| {
            (pair[0]..pair[1]).contains(&told.heard) && (told.rate / rate - 1.0).abs() < 0.01
        };
        for told in told.iter().filter(is_steady) {
            let since = (told.heard - pair[0]) as f64 / SECOND as f64;
            errors.push((told.at - (second + 1) as f64 - since * rate).abs());
        }
    }
    errors.sort_by(f64::total_cmp);
    assert!(errors.len() >= 10, "{errors:?}");
    assert!(errors[errors.len() * 9 / 10] < 0.05, "{errors:?}");
}
