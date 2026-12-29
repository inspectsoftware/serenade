use std::time::Duration;

use serenade_audio::PlayState;
use serenade_core::{
    Volume,
    effects::{Pitch, Speed, Tune},
    queue::Repeat,
    settings::Settings,
};
use serenade_testkit::FRAMES_IN_A;

use super::{CHANNELS, Rig, assert_about, current, songs};
use crate::{Command, Sleep, SleepRule};

const LOUDNESS: f32 = 0.25;

fn loudest(sound: &[f32]) -> f32 {
    sound.iter().fold(0.0, |max, sample| max.max(sample.abs()))
}

fn sleep_in(time: Duration) -> Command {
    Command::SetSleepTimer(Some(SleepRule::After(time)))
}

#[test]
fn the_sleep_timer_fades_out_pauses_and_leaves_the_volume_alone() {
    let mut rig = Rig::slow();
    rig.pace.falling_asleep = Duration::from_millis(400);
    rig.restart();
    let songs = songs(2);
    rig.playable(&songs);
    rig.send(Command::SetVolume(Volume::from(90)));
    rig.play(&songs);
    rig.until_playing(&songs[0]);
    rig.send(sleep_in(Duration::from_millis(900)));
    let view = rig.until("the timer runs", |view| view.now.sleep.is_some());
    assert_eq!(view.now.sleep, Some(Sleep::InMinutes(1)));
    let view = rig.until_state(PlayState::Paused);
    assert_eq!((view.now.sleep, view.now.volume.percent()), (None, 90));
    std::thread::sleep(Duration::from_millis(200));
    let heard = rig.devices.played_on("speakers");
    let sounding = heard.iter().rposition(|sample| *sample != 0.0).unwrap();
    let last_moment = &heard[sounding - 2_400 * CHANNELS..sounding];
    assert!(loudest(last_moment) < LOUDNESS / 10.0);
    let before = heard.len();
    rig.send(Command::Play);
    rig.until_playing(&songs[0]);
    std::thread::sleep(Duration::from_millis(300));
    let after = loudest(&rig.devices.played_on("speakers")[before..]);
    assert!(after > LOUDNESS * 0.7, "{after}");
}

#[test]
fn a_timer_that_ends_in_a_pause_changes_nothing() {
    let rig = Rig::slow();
    let songs = songs(1);
    rig.playable(&songs);
    rig.play(&songs);
    rig.until_playing(&songs[0]);
    rig.send(Command::Pause);
    rig.until_state(PlayState::Paused);
    rig.send(sleep_in(Duration::from_millis(100)));
    rig.until("the timer runs", |view| view.now.sleep.is_some());
    let view = rig.until("the timer is over", |view| view.now.sleep.is_none());
    assert_eq!(view.now.state, PlayState::Paused);
    rig.send(Command::Play);
    rig.until_playing(&songs[0]);
}

#[test]
fn a_timer_can_be_taken_back() {
    let rig = Rig::slow();
    let songs = songs(1);
    rig.playable(&songs);
    rig.play(&songs);
    rig.until_playing(&songs[0]);
    rig.send(sleep_in(Duration::from_millis(400)));
    std::thread::sleep(Duration::from_millis(200));
    rig.send(Command::SetSleepTimer(None));
    std::thread::sleep(Duration::from_millis(400));
    let view = rig.view();
    assert_eq!((view.now.state, view.now.sleep), (PlayState::Playing, None));
    let heard = rig.devices.played_on("speakers");
    assert!(loudest(&heard[heard.len() - 4_800 * CHANNELS..]) > LOUDNESS * 0.9);
}

#[test]
fn sleep_after_this_song_stops_there_and_play_goes_on_with_the_next() {
    let rig = Rig::slow();
    let songs = songs(2);
    rig.playable(&songs);
    rig.play(&songs);
    rig.until("the next song is found", |_| rig.asked_for(&songs[1]) == 1);
    rig.send(Command::SetSleepTimer(Some(SleepRule::EndOfSong)));
    let view = rig.until_state(PlayState::Idle);
    assert_eq!(current(&view).unwrap(), songs[0].id.as_str());
    assert_eq!(view.now.sleep, None);
    assert_about(rig.heard_frames(), FRAMES_IN_A);
    rig.send(Command::Play);
    rig.until_playing(&songs[1]);
}

#[test]
fn sleep_after_the_queue_ignores_repeat_and_similar_songs() {
    let mut rig = Rig::new();
    rig.settings = Settings::default();
    rig.restart();
    let songs = songs(3);
    rig.playable(&songs);
    rig.provider.finds_similar(vec![songs[2].clone()]);
    rig.send(Command::Repeat(Repeat::All));
    rig.send(Command::SetSleepTimer(Some(SleepRule::EndOfQueue)));
    rig.play(&songs[..2]);
    rig.until_song(&songs[1]);
    let view = rig.until_state(PlayState::Idle);
    assert_eq!(view.now.sleep, None);
    assert_eq!(view.queue.len(), 2);
    assert_about(rig.heard_frames(), 2 * FRAMES_IN_A);
    assert_eq!(rig.provider.similar_asked(), []);
}

#[test]
fn speed_and_pitch_are_heard_and_come_back_after_a_restart() {
    let mut rig = Rig::new();
    let songs = songs(1);
    rig.playable(&songs);
    let tune = Tune {
        speed: Speed::FASTEST,
        pitch: Pitch::from_semitones(-3),
    };
    rig.send(Command::SetTune(tune));
    rig.until("the tune is set", |view| view.now.tune == tune);
    rig.restart();
    assert_eq!(rig.view().now.tune, tune);
    rig.play(&songs);
    rig.until("it plays at double speed", |_| rig.position().rate > 1.99);
    rig.until_state(PlayState::Idle);
    assert_about(rig.heard_frames(), FRAMES_IN_A / 2);
}
