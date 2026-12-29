use std::{
    collections::HashMap,
    ops::Range,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use serenade_audio::PlayState;
use serenade_core::{
    VideoId,
    bans::{Ban, Bans},
    catalogue::{Named, Song, SongKind},
    cuts::Part,
    helper::{Doing, ToHelper},
    provider::{Reason, ResolveError},
    settings::Settings,
    stream::Stream,
};
use serenade_store::Pin;
use serenade_testkit::{FRAMES_IN_A, FakeProvider};

use super::{Rig, assert_about, current, songs, without_similar};
use crate::{AskParts, Command, Message};

const SECOND: usize = 48_000;
const LENGTH: Duration = Duration::from_millis(3_128);

#[derive(Clone, Default)]
pub struct FakeParts(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    parts: HashMap<VideoId, Arc<[Part]>>,
    failures: usize,
    asked: Vec<VideoId>,
}

impl FakeParts {
    pub fn ask(&self) -> AskParts {
        let service = self.clone();
        Arc::new(move |video| {
            let mut state = service.lock();
            state.asked.push(video.clone());
            let answer = if state.failures > 0 {
                state.failures -= 1;
                None
            } else {
                Some(state.parts.get(&video).cloned().unwrap_or_default())
            };
            Box::pin(async move { answer })
        })
    }

    fn knows(&self, video: &Song, length: Duration, parts: &[Range<f64>]) {
        let part = |part: &Range<f64>| Part {
            at: Duration::from_secs_f64(part.start)..Duration::from_secs_f64(part.end),
            video_length: Some(length),
        };
        let parts = parts.iter().map(part).collect();
        self.lock().parts.insert(video.id.clone(), parts);
    }

    fn fails(&self, times: usize) {
        self.lock().failures = times;
    }

    fn asked(&self) -> usize {
        self.lock().asked.len()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn video(number: usize) -> Song {
    Song {
        kind: SongKind::Video,
        ..songs(number).remove(number - 1)
    }
}

fn by(artist: &str, song: &Song) -> Song {
    Song {
        artists: vec![Named {
            name: artist.to_owned(),
            page: None,
        }],
        ..song.clone()
    }
}

fn skipping() -> Settings {
    Settings {
        is_set_up: true,
        skip_parts_without_music: true,
        ..without_similar()
    }
}

fn never(bans: impl IntoIterator<Item = Ban>) -> Settings {
    let mut never_play = Bans::default();
    bans.into_iter().for_each(|ban| never_play.add(ban));
    Settings {
        never_play,
        ..without_similar()
    }
}

fn rig_with(mut rig: Rig<FakeProvider>, settings: Settings) -> Rig<FakeProvider> {
    rig.settings = settings;
    rig.restart();
    rig
}

#[test]
fn a_music_video_plays_as_the_song_of_its_album() {
    let mut rig = Rig::new();
    let (video, songs) = (video(1), songs(3));
    let on_album = Song {
        counterpart: Some(video.id.clone()),
        ..songs[1].clone()
    };
    rig.playable(&[video.clone(), on_album.clone(), songs[2].clone()]);
    rig.provider.has_on_an_album(&video, &on_album);
    rig.play(&[songs[2].clone(), video.clone()]);
    rig.until_song(&on_album);
    let view = rig.until_state(PlayState::Idle);
    assert_eq!(rig.asked_for(&video), 0);
    assert_eq!(rig.asked_for(&on_album), 1);
    assert_eq!(view.queue.len(), 2);
    assert_eq!(*view.queue.current().unwrap().song, on_album);
    rig.restart();
    assert_eq!(current(&rig.view()).unwrap(), on_album.id.as_str());
}

#[test]
fn a_video_is_heard_itself_without_an_album_version() {
    let video = video(1);
    let on_album = songs(2).remove(1);
    let plays_video = |rig: &Rig<FakeProvider>| {
        rig.play(std::slice::from_ref(&video));
        rig.until_playing(&video);
        rig.until_state(PlayState::Idle);
        assert_eq!(rig.asked_for(&video), 1);
        assert_eq!(current(&rig.view()).unwrap(), video.id.as_str());
    };
    let rig = Rig::new();
    rig.playable(std::slice::from_ref(&video));
    plays_video(&rig);

    let mut rig = Rig::new();
    rig.playable(std::slice::from_ref(&video));
    rig.provider.has_on_an_album(&video, &on_album);
    let gone = ResolveError::Unavailable(Reason::Gone);
    rig.provider.always_fails(&on_album, gone);
    plays_video(&rig);
    assert_eq!(rig.messages(), []);

    let as_it_is = Settings {
        prefer_album_version: false,
        ..without_similar()
    };
    let rig = rig_with(Rig::new(), as_it_is);
    rig.playable(&[video.clone(), on_album.clone()]);
    rig.provider.has_on_an_album(&video, &on_album);
    plays_video(&rig);

    let rig = Rig::new();
    rig.playable(&[video.clone(), on_album.clone()]);
    rig.provider.has_on_an_album(&video, &on_album);
    let stream = rig.server.tone("a.webm");
    let pins = vec![Pin::of_song(&video)];
    rig.server.songs().save(&video, &stream, pins).unwrap();
    plays_video(&rig);
}

#[test]
fn parts_without_music_are_left_out_from_the_first_sound_on() {
    let rig = rig_with(Rig::new(), skipping());
    let videos = [video(1), video(2)];
    rig.playable(&videos);
    rig.parts.knows(&videos[0], LENGTH, &[0.0..1.5]);
    rig.parts.knows(&videos[1], LENGTH, &[0.0..0.8, 2.2..3.0]);
    rig.provider.takes(Duration::from_millis(50));
    rig.play(&videos);
    let view = rig.until_playing(&videos[0]);
    assert_eq!(view.now.duration, Some(LENGTH));
    assert_eq!(view.now.cuts.iter().count(), 1);
    rig.until_song(&videos[1]);
    rig.until_state(PlayState::Idle);
    assert_about(
        rig.heard_frames(),
        FRAMES_IN_A - SECOND * 15 / 10 + SECOND * 14 / 10,
    );
    assert_eq!(rig.parts.asked(), 2);
}

#[test]
fn a_service_that_is_down_never_holds_music_up_and_is_asked_again() {
    let mut rig = Rig::slow();
    rig.pace.before_asking_for_parts_again = Duration::from_millis(900);
    let rig = rig_with(rig, skipping());
    let video = video(1);
    rig.playable(std::slice::from_ref(&video));
    rig.parts.knows(&video, LENGTH, &[2.6..3.128]);
    rig.parts.fails(2);
    rig.play(std::slice::from_ref(&video));
    let view = rig.until_playing(&video);
    assert!(view.now.cuts.is_empty());
    rig.until_state(PlayState::Idle);
    assert_eq!(rig.parts.asked(), 3);
    assert_about(rig.heard_frames(), SECOND * 26 / 10);
}

#[test]
fn the_switch_works_while_a_video_plays() {
    let rig = Rig::slow();
    let video = video(1);
    rig.playable(std::slice::from_ref(&video));
    rig.parts.knows(&video, LENGTH, &[1.9..3.128]);
    rig.play(std::slice::from_ref(&video));
    rig.until_playing(&video);
    assert_eq!(rig.parts.asked(), 0);
    rig.send(Command::UseSettings(skipping()));
    rig.until("the part is known", |view| !view.now.cuts.is_empty());
    rig.send(Command::UseSettings(without_similar()));
    rig.until("the part is played", |view| view.now.cuts.is_empty());
    rig.send(Command::UseSettings(skipping()));
    rig.until_state(PlayState::Idle);
    assert_about(rig.heard_frames(), SECOND * 19 / 10);
}

#[test]
fn previous_counts_only_what_was_heard() {
    let rig = rig_with(Rig::slow(), skipping());
    let videos = [video(1), video(2)];
    rig.playable(&videos[..1]);
    let longer = Stream {
        duration: Duration::from_secs(12),
        ..rig.server.tone("clicks.webm")
    };
    rig.parts.knows(&videos[1], longer.duration, &[0.0..8.0]);
    rig.provider.plays(&videos[1], longer);
    rig.play(&videos);
    rig.until_playing(&videos[0]);
    rig.send(Command::Next);
    rig.until("the second one is heard", |_| {
        rig.position().at > Duration::from_millis(8_100)
    });
    rig.send(Command::Previous);
    rig.until_song(&videos[0]);
}

#[test]
fn the_official_player_is_moved_past_such_parts() {
    let rig = rig_with(Rig::new(), skipping());
    let videos = [video(1)];
    let length = Duration::from_secs(200);
    rig.parts
        .knows(&videos[0], length, &[0.0..12.0, 60.0..70.0]);
    let load = rig.play_officially(&videos);
    let moved_to = || {
        rig.helper.order_that(|order| match order {
            ToHelper::Seek { to_ms, .. } => Some(to_ms),
            _ => None,
        })
    };
    rig.until("the parts are known", |_| rig.parts.asked() == 1);
    rig.helper.sound(load, Doing::Playing, 0);
    rig.until("they fit", |view| view.now.cuts.iter().count() == 2);
    rig.helper.sound(load, Doing::Playing, 250);
    assert_eq!(moved_to(), 12_000);
    rig.helper.sound(load, Doing::Playing, 59_900);
    rig.helper.sound(load, Doing::Playing, 60_150);
    assert_eq!(moved_to(), 70_000);
    rig.until_at(Duration::from_secs(70));
}

#[test]
fn banned_songs_and_artists_never_come_up_by_themselves() {
    let songs = songs(5);
    let songs = [
        songs[0].clone(),
        by("Some Band", &songs[1]),
        songs[2].clone(),
        by("Another Band", &songs[3]),
        by("Some Band", &songs[4]),
    ];
    let band = Ban::Artist(songs[1].artists[0].clone());
    let bans = never([Ban::of_song(&songs[2]), band]);
    let rig = rig_with(Rig::new(), bans.clone());
    rig.playable(&songs);
    rig.play(&songs);
    rig.until_song(&songs[3]);
    let view = rig.until_state(PlayState::Idle);
    assert_eq!(current(&view).unwrap(), songs[3].id.as_str());
    assert_eq!(rig.provider.asked().len(), 2);
    let chosen = view.queue.entries().nth(2).unwrap().id;
    rig.send(Command::PlayEntry(chosen));
    rig.until_song(&songs[2]);

    let everything = Settings {
        similar_songs_at_end: true,
        ..bans
    };
    let rig = rig_with(Rig::new(), everything);
    rig.playable(&songs);
    let similar = [&songs[1], &songs[3], &songs[4]].map(Song::clone);
    rig.provider.finds_similar(similar.to_vec());
    rig.play(&songs[..1]);
    let view = rig.until_song(&songs[3]);
    assert_eq!(view.queue.len(), 2);
}

#[test]
fn a_ban_on_the_song_that_plays_moves_on() {
    let mut rig = Rig::slow();
    let songs = songs(2);
    rig.playable(&songs);
    rig.play(&songs);
    rig.until_playing(&songs[0]);
    rig.send(Command::UseSettings(never([Ban::of_song(&songs[0])])));
    rig.until_playing(&songs[1]);
    rig.send(Command::UseSettings(never(songs.iter().map(Ban::of_song))));
    rig.until_state(PlayState::Idle);
    assert_eq!(rig.message(), Message::NothingLeftToPlay);
    let heard = rig.heard_frames();
    assert!(heard < FRAMES_IN_A, "{heard}");
    rig.send(Command::Play);
    rig.until_playing(&songs[1]);
}

#[test]
fn the_queue_of_private_mode_is_kept_once_it_is_over() {
    let mut rig = Rig::slow();
    let songs = songs(2);
    rig.playable(&songs);
    rig.play(&songs[..1]);
    rig.until_playing(&songs[0]);
    let privately = Settings {
        is_private: true,
        ..without_similar()
    };
    let store = rig.server.store().clone();
    store.be_private(true);
    rig.settings = privately.clone();
    rig.send(Command::UseSettings(privately));
    rig.play(&songs[1..]);
    rig.until_playing(&songs[1]);
    rig.restart();
    assert_eq!(current(&rig.view()).unwrap(), songs[0].id.as_str());
    rig.play(&songs[1..]);
    rig.until_playing(&songs[1]);
    store.be_private(false);
    rig.settings = without_similar();
    rig.send(Command::UseSettings(without_similar()));
    rig.restart();
    assert_eq!(current(&rig.view()).unwrap(), songs[1].id.as_str());
}
