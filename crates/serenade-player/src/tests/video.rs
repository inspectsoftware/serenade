use std::{sync::Arc, time::Duration};

use serenade_audio::PlayState;
use serenade_core::{
    VideoId, Volume,
    catalogue::Song,
    helper::{FromHelper, ToHelper, VideoNews, VideoPlace},
    queue::Repeat,
    stream::LoadId,
};
use serenade_testkit::{FakeProvider, song};

use super::{Rig, songs};
use crate::{Command, Message, SleepRule, Stands, View};

const VIDEO: &str = "K0HSD_i2DvA";
const LENGTH: u64 = 90_000;

pub(super) struct Opened {
    load: LoadId,
    volume: u8,
    place: VideoPlace,
}

impl Rig<FakeProvider> {
    pub(super) fn watch(&self, of: &Song, stands: Stands) -> Opened {
        self.send(Command::OpenVideo {
            video: Arc::new(song(VIDEO)),
            of: of.id.clone(),
            from: Duration::ZERO,
            stands,
        });
        self.helper.order_that(|order| match order {
            ToHelper::OpenVideo {
                load,
                volume,
                place,
                ..
            } => Some(Opened {
                load,
                volume,
                place,
            }),
            _ => None,
        })
    }

    fn tell_video(&self, load: LoadId, news: VideoNews) {
        self.helper.tell(FromHelper::Video { load, news });
    }

    fn video_at(&self, load: LoadId, at_ms: u64) {
        self.tell_video(
            load,
            VideoNews::At {
                at_ms,
                length_ms: LENGTH,
            },
        );
        self.until_at(Duration::from_millis(at_ms));
    }

    fn until_ordered(&self, wanted: &ToHelper) {
        self.helper
            .order_that(|order| (order == *wanted).then_some(()));
    }

    fn until_no_video(&self) -> View {
        self.until("the video is closed", |view| view.now.watched.is_none())
    }

    /// The player hears of the end of a video a moment after the video is gone.
    fn until_rest_after_video(&self, rest: &[PlayState]) {
        self.until("the player rests after the video", |view| {
            view.now.watched.is_none() && rest.contains(&view.now.state)
        });
    }

    fn place_inside(&self) -> VideoPlace {
        let place = VideoPlace::Inside {
            window: 7,
            at: [0, 0, 640, 360],
            holes: Vec::new(),
        };
        self.send(Command::PlaceVideo(place.clone()));
        place
    }

    fn answer_pings(&self, count: u32) {
        for _ in 0..count {
            let number = self.helper.order_that(|order| match order {
                ToHelper::Ping(number) => Some(number),
                _ => None,
            });
            self.helper.tell(FromHelper::Pong(number));
        }
    }

    /// Plays the first of the songs, with the video of `of` open and playing.
    fn watching(songs: &[Song], of: &Song) -> (Self, LoadId) {
        let rig = Self::slow();
        rig.playable(songs);
        rig.play(songs);
        rig.until_state(PlayState::Playing);
        let video = rig.watch(of, Stands::Inside).load;
        rig.tell_video(video, VideoNews::Playing);
        rig.video_at(video, 1_000);
        (rig, video)
    }
}

#[test]
fn an_open_video_is_what_the_controls_control() {
    let songs = songs(1);
    let rig = Rig::slow();
    rig.playable(&songs);
    rig.play(&songs);
    rig.until_state(PlayState::Playing);
    rig.send(Command::SetVolume(Volume::from(50)));
    let opened = rig.watch(&songs[0], Stands::Inside);
    assert_eq!((opened.volume, opened.place), (25, VideoPlace::Hidden));
    let video = opened.load;
    let view = rig.until("a video", |view| view.now.watched.is_some());
    assert_eq!(view.now.state, PlayState::Loading);
    let watched = view.now.watched.unwrap();
    assert_eq!(Some(&watched.song.id), VideoId::parse(VIDEO).as_ref());
    rig.tell_video(video, VideoNews::Playing);
    rig.until_state(PlayState::Playing);
    rig.video_at(video, 1_500);
    assert_eq!(rig.position().entry, None);
    assert_eq!(rig.view().now.duration, Some(Duration::from_millis(LENGTH)));

    rig.send(Command::Toggle);
    rig.until_ordered(&ToHelper::PauseVideo);
    rig.until_state(PlayState::Paused);
    rig.tell_video(video, VideoNews::Paused);
    rig.send(Command::Toggle);
    rig.until_ordered(&ToHelper::PlayVideo);
    rig.tell_video(video, VideoNews::Playing);
    rig.until_state(PlayState::Playing);
    rig.send(Command::Mute(true));
    rig.until_ordered(&ToHelper::VideoVolume(0));

    rig.send(Command::Seek(Duration::from_secs(30)));
    rig.send(Command::Seek(Duration::from_secs(40)));
    rig.send(Command::Seek(Duration::from_secs(4_000)));
    rig.until_ordered(&ToHelper::SeekVideo { to_ms: 40_000 });
    rig.until_ordered(&ToHelper::SeekVideo { to_ms: LENGTH });
    rig.until_at(Duration::from_millis(LENGTH));
    rig.tell_video(video, VideoNews::Ad { left_ms: 11_200 });
    let view = rig.until("an ad", |view| view.now.ad.is_some());
    assert_eq!(view.now.ad, Some(Duration::from_secs(12)));
    rig.send(Command::Seek(Duration::from_secs(10)));
    rig.send(Command::Pause);
    assert_eq!(rig.helper.next_order(), ToHelper::PauseVideo);
    assert!(rig.helper.is_running());
}

#[test]
fn a_pause_wins_over_a_video_that_starts_late() {
    let rig = Rig::slow();
    let video = rig.watch(&song(VIDEO), Stands::Inside).load;
    rig.send(Command::Toggle);
    rig.until_state(PlayState::Paused);
    rig.tell_video(video, VideoNews::Playing);
    rig.video_at(video, 10);
    assert_eq!(rig.view().now.state, PlayState::Paused);
    rig.tell_video(video, VideoNews::Paused);
    rig.tell_video(video, VideoNews::Playing);
    rig.until_state(PlayState::Playing);
}

#[test]
fn the_song_goes_on_after_a_video_if_it_played_before() {
    let songs = songs(2);
    let (rig, video) = Rig::watching(&songs, &songs[1]);
    rig.tell_video(video, VideoNews::Ended);
    rig.until_no_video();
    rig.until_playing(&songs[0]);

    rig.send(Command::Pause);
    rig.until_state(PlayState::Paused);
    let video = rig.watch(&songs[1], Stands::OwnWindow);
    assert_eq!(video.place, VideoPlace::OwnWindow);
    rig.tell_video(video.load, VideoNews::Playing);
    rig.tell_video(video.load, VideoNews::Closed);
    rig.until_no_video();
    assert_eq!(rig.view().now.state, PlayState::Paused);
}

#[test]
fn a_second_video_takes_the_place_of_the_first() {
    let songs = songs(2);
    let (rig, first) = Rig::watching(&songs, &songs[1]);
    let second = rig.watch(&songs[1], Stands::Inside).load;
    assert_ne!(first, second);
    rig.tell_video(first, VideoNews::Closed);
    rig.tell_video(second, VideoNews::Playing);
    rig.video_at(second, 2_000);
    rig.send(Command::CloseVideo);
    rig.until_ordered(&ToHelper::CloseVideo);
    rig.until_playing(&songs[0]);
}

#[test]
fn after_the_video_of_the_song_comes_the_next_song() {
    let songs = songs(2);
    let (rig, video) = Rig::watching(&songs, &songs[0]);
    rig.tell_video(video, VideoNews::Ended);
    rig.until_playing(&songs[1]);

    let (rig, video) = Rig::watching(&songs, &songs[0]);
    rig.send(Command::Repeat(Repeat::One));
    rig.tell_video(video, VideoNews::Ended);
    rig.until_playing(&songs[0]);

    let (rig, video) = Rig::watching(&songs, &songs[0]);
    rig.send(Command::SetSleepTimer(Some(SleepRule::EndOfSong)));
    rig.tell_video(video, VideoNews::Ended);
    rig.until_rest_after_video(&[PlayState::Idle, PlayState::Paused]);
}

#[test]
fn music_that_starts_closes_the_video() {
    let songs = songs(3);
    let (rig, _) = Rig::watching(&songs, &songs[0]);
    rig.send(Command::Next);
    rig.until_ordered(&ToHelper::CloseVideo);
    rig.until_playing(&songs[1]);
    assert_eq!(rig.view().now.watched, None);

    let video = rig.watch(&songs[1], Stands::Inside).load;
    rig.tell_video(video, VideoNews::Playing);
    rig.video_at(video, 1_000);
    rig.send(Command::Previous);
    rig.until_ordered(&ToHelper::CloseVideo);
    rig.until_playing(&songs[0]);

    rig.watch(&songs[1], Stands::Inside);
    rig.play(&songs[2..]);
    rig.until_ordered(&ToHelper::CloseVideo);
    rig.until_playing(&songs[2]);
}

#[test]
fn a_song_that_left_the_queue_does_not_come_back_after_the_video() {
    let songs = songs(2);
    let (rig, video) = Rig::watching(&songs, &songs[0]);
    rig.send(Command::Clear);
    rig.tell_video(video, VideoNews::Ended);
    rig.until_rest_after_video(&[PlayState::Idle]);

    let (rig, video) = Rig::watching(&songs, &songs[1]);
    let playing = rig.view().queue.current().unwrap().id;
    rig.send(Command::Remove(vec![playing]));
    rig.until_song(&songs[1]);
    rig.tell_video(video, VideoNews::Closed);
    rig.until_rest_after_video(&[PlayState::Paused]);
}

#[test]
fn falling_asleep_pauses_the_video() {
    let songs = songs(1);
    let (rig, _) = Rig::watching(&songs, &songs[0]);
    rig.send(Command::SetSleepTimer(Some(SleepRule::After(
        Duration::from_millis(50),
    ))));
    rig.until_ordered(&ToHelper::PauseVideo);
    rig.until_state(PlayState::Paused);
    rig.send(Command::CloseVideo);
    rig.until_rest_after_video(&[PlayState::Paused]);
}

#[test]
fn a_video_moves_between_its_places() {
    let songs = songs(1);
    let (mut rig, video) = Rig::watching(&songs, &songs[0]);
    let place = rig.place_inside();
    rig.until_ordered(&ToHelper::PlaceVideo { load: video, place });
    rig.answer_pings(3);
    rig.send(Command::StandVideo(Stands::OwnWindow));
    let own = ToHelper::PlaceVideo {
        load: video,
        place: VideoPlace::OwnWindow,
    };
    rig.until_ordered(&own);
    rig.place_inside();
    rig.send(Command::LeaveVideoKeyboard);
    assert_eq!(rig.helper.next_order(), ToHelper::LeaveVideoKeyboard);

    rig.send(Command::StandVideo(Stands::Inside));
    let place = rig.place_inside();
    rig.until_ordered(&ToHelper::PlaceVideo { load: video, place });
    rig.tell_video(video, VideoNews::NeedsOwnWindow);
    assert_eq!(rig.message(), Message::VideoNeedsOwnWindow);
    let watched = rig.view().now.watched.unwrap();
    assert_eq!(watched.stands, Stands::OwnWindow);
}

#[test]
fn a_helper_that_hangs_in_the_window_is_ended() {
    let songs = songs(1);
    let (mut rig, _) = Rig::watching(&songs, &songs[0]);
    rig.place_inside();
    rig.answer_pings(2);
    rig.until_helper("the helper is killed", |helper| helper.is_killed());
    assert_eq!(rig.message(), Message::VideoBroke);
    rig.until_no_video();
    rig.until_playing(&songs[0]);
    assert_eq!(rig.helper.starts(), 1);
}

#[test]
fn a_helper_that_crashes_takes_only_the_video_along() {
    let songs = songs(1);
    let (mut rig, _) = Rig::watching(&songs, &songs[0]);
    rig.helper.crash();
    assert_eq!(rig.message(), Message::VideoBroke);
    rig.until_playing(&songs[0]);
    assert_eq!(rig.helper.starts(), 1);
}

#[test]
fn a_video_that_cannot_open_leaves_the_song_alone() {
    let songs = songs(1);
    let mut rig = Rig::slow();
    rig.playable(&songs);
    rig.play(&songs);
    rig.until_state(PlayState::Playing);
    rig.helper.cannot_start();
    rig.send(Command::OpenVideo {
        video: Arc::new(song(VIDEO)),
        of: songs[0].id.clone(),
        from: Duration::ZERO,
        stands: Stands::Inside,
    });
    assert_eq!(rig.message(), Message::CannotOpenVideo);
    rig.until_playing(&songs[0]);
    assert_eq!(rig.view().now.watched, None);
}

#[test]
fn a_missing_webview_is_told_and_the_song_goes_on() {
    let songs = songs(1);
    let (mut rig, _) = Rig::watching(&songs, &songs[0]);
    rig.helper.tell(FromHelper::MissingWebview);
    assert_eq!(rig.message(), Message::NeedsWebview);
    rig.until_playing(&songs[0]);
}
