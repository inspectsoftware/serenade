use std::{
    io,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use serenade_audio::PlayState;
use serenade_core::{
    VideoId, Volume,
    catalogue::Song,
    helper::{Consent, Doing, FromHelper, PlayerNews, PlayerReport, ToHelper, VideoNews},
    provider::{Reason, ResolveError},
    stream::{LoadId, WayId},
};
use serenade_testkit::{FRAMES_IN_A, FakeProvider};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use super::{LONGEST, Rig, SHORT_PATIENCE, assert_about, songs};
use crate::{Command, Link, Message, StartHelper};

pub const LENGTH: u64 = 200_000;

#[derive(Clone, Default)]
pub struct FakeHelper(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    starts: usize,
    cannot_start: bool,
    orders: Option<UnboundedReceiver<ToHelper>>,
    news: Option<UnboundedSender<FromHelper>>,
}

impl FakeHelper {
    pub fn starter(&self) -> StartHelper {
        let helper = self.clone();
        Arc::new(move || {
            let mut state = helper.lock();
            if state.cannot_start {
                return Err(io::ErrorKind::NotFound.into());
            }
            let (orders, taken) = unbounded_channel();
            let (news, told) = unbounded_channel();
            state.starts += 1;
            state.orders = Some(taken);
            state.news = Some(news);
            Ok(Link { orders, news: told })
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn starts(&self) -> usize {
        self.lock().starts
    }

    pub(super) fn is_running(&self) -> bool {
        let state = self.lock();
        state.orders.as_ref().is_some_and(|it| !it.is_closed())
    }

    pub(super) fn crash(&self) {
        let mut state = self.lock();
        (state.orders, state.news) = (None, None);
    }

    pub(super) fn tell(&self, message: FromHelper) {
        let state = self.lock();
        state.news.as_ref().unwrap().send(message).unwrap();
    }

    pub(super) fn report(&self, load: LoadId, report: PlayerReport) {
        self.tell(FromHelper::Player(PlayerNews { load, report }));
    }

    pub(super) fn sound(&self, load: LoadId, doing: Doing, at_ms: u64) {
        let length_ms = LENGTH;
        self.report(
            load,
            PlayerReport::Sound {
                doing,
                at_ms,
                length_ms,
            },
        );
    }

    pub(super) fn next_order(&self) -> ToHelper {
        let deadline = Instant::now() + LONGEST;
        loop {
            let order = self
                .lock()
                .orders
                .as_mut()
                .and_then(|it| it.try_recv().ok());
            if let Some(order) = order {
                return order;
            }
            assert!(Instant::now() < deadline, "no order for the helper");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub(super) fn order_that<T>(&self, is_it: impl Fn(ToHelper) -> Option<T>) -> T {
        loop {
            if let Some(it) = is_it(self.next_order()) {
                return it;
            }
        }
    }

    pub(super) fn loaded(&self) -> (LoadId, String, u64) {
        self.order_that(|order| match order {
            ToHelper::Load {
                load,
                song,
                start_ms,
                ..
            } => Some((load, song.as_str().to_owned(), start_ms)),
            _ => None,
        })
    }

    pub(super) fn opened_video(&self) -> LoadId {
        self.order_that(|order| match order {
            ToHelper::OpenVideo { load, .. } => Some(load),
            _ => None,
        })
    }
}

impl Rig<FakeProvider> {
    pub(super) fn until_helper(&self, what: &str, is_so: impl Fn(&FakeHelper) -> bool) {
        let deadline = Instant::now() + LONGEST;
        while !is_so(&self.helper) {
            assert!(Instant::now() < deadline, "never: {what}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    pub(super) fn play_officially(&self, songs: &[Song]) -> LoadId {
        self.provider.plays_officially(&songs[0]);
        self.play(songs);
        let (load, song, start) = self.helper.loaded();
        assert_eq!((song.as_str(), start), (songs[0].id.as_str(), 0));
        load
    }

    pub(super) fn until_at(&self, wanted: Duration) {
        self.until(&format!("{wanted:?}"), |_| self.position().at == wanted);
    }

    pub(super) fn open_video(&self) -> LoadId {
        self.send(Command::OpenVideo {
            video: VideoId::parse("K0HSD_i2DvA").unwrap(),
            from: Duration::ZERO,
            title: "Around the World".to_owned(),
        });
        self.helper.opened_video()
    }
}

#[test]
fn the_official_player_takes_over_and_hands_back() {
    let mut rig = Rig::new();
    let songs = songs(3);
    rig.playable(&songs);
    rig.provider.plays_officially(&songs[1]);
    rig.play(&songs);
    let (load, song, _) = rig.helper.loaded();
    assert_eq!(song, songs[1].id.as_str());
    assert_about(rig.heard_frames(), FRAMES_IN_A);
    let view = rig.until_state(PlayState::Loading);
    assert_eq!(view.now.way, Some(WayId::Official));
    rig.helper.sound(load, Doing::Playing, 1_500);
    let view = rig.until_playing(&songs[1]);
    assert_eq!(view.now.duration, Some(Duration::from_millis(LENGTH)));
    rig.until_at(Duration::from_millis(1_500));
    rig.helper.report(load, PlayerReport::Ended);
    rig.until_song(&songs[2]);
    rig.until_state(PlayState::Idle);
    assert_about(rig.heard_frames(), 2 * FRAMES_IN_A);
    assert_eq!(rig.messages(), []);
    rig.until_helper("the unused helper ends", |helper| !helper.is_running());
}

#[test]
fn an_ad_is_counted_down_and_cannot_be_moved() {
    let rig = Rig::new();
    let load = rig.play_officially(&songs(1));
    rig.helper
        .report(load, PlayerReport::Ad { left_ms: 11_200 });
    let view = rig.until("an ad", |view| view.now.ad.is_some());
    assert_eq!(view.now.ad, Some(Duration::from_secs(12)));
    assert_eq!(view.now.state, PlayState::Playing);
    rig.send(Command::Seek(Duration::from_secs(30)));
    rig.send(Command::SetVolume(Volume::from(9)));
    rig.until("both were heard", |view| view.now.volume == Volume::from(9));
    rig.helper.sound(load, Doing::Playing, 10);
    rig.until("no ad", |view| view.now.ad.is_none());
    rig.until_at(Duration::from_millis(10));
    rig.send(Command::Seek(Duration::from_secs(60)));
    let to = rig.helper.order_that(|order| match order {
        ToHelper::Seek { to_ms } => Some(to_ms),
        _ => None,
    });
    assert_eq!(to, 60_000);
}

#[test]
fn a_helper_that_ends_is_started_once_more_at_the_same_place() {
    let mut rig = Rig::new();
    let songs = songs(2);
    rig.playable(&songs);
    let load = rig.play_officially(&songs);
    rig.helper.sound(load, Doing::Playing, 42_000);
    rig.until_playing(&songs[0]);
    rig.helper.crash();
    let again = rig.helper.loaded();
    assert_eq!(again, (load, songs[0].id.as_str().to_owned(), 42_000));
    rig.helper.crash();
    let message = rig.message();
    assert!(matches!(message, Message::CannotPlay { .. }), "{message:?}");
    rig.until_playing(&songs[1]);
    assert_eq!(rig.helper.starts(), 2);
}

#[test]
fn a_helper_that_hangs_is_replaced() {
    let rig = Rig::impatient();
    let load = rig.play_officially(&songs(1));
    rig.helper.sound(load, Doing::Playing, 1_000);
    rig.until_at(Duration::from_secs(1));
    rig.until_helper("a second helper", |helper| helper.starts() == 2);
    assert_eq!(rig.helper.loaded().2, 1_000);
}

#[test]
fn a_song_goes_on_directly_when_the_helper_cannot_play_it() {
    let rig = Rig::new();
    let songs = songs(1);
    let load = rig.play_officially(&songs);
    rig.helper.sound(load, Doing::Playing, 0);
    rig.until_playing(&songs[0]);
    rig.playable(&songs);
    rig.helper.lock().cannot_start = true;
    rig.helper.crash();
    let view = rig.until_state(PlayState::Idle);
    assert_ne!(view.now.way, Some(WayId::Official));
    assert_about(rig.heard_frames(), FRAMES_IN_A);
}

#[test]
fn news_about_an_earlier_song_changes_nothing() {
    let rig = Rig::new();
    let songs = songs(2);
    rig.provider.plays_officially(&songs[1]);
    let first = rig.play_officially(&songs);
    rig.send(Command::Next);
    let (second, song, _) = rig.helper.loaded();
    assert_eq!(song, songs[1].id.as_str());
    rig.helper.report(first, PlayerReport::Ended);
    rig.helper.sound(first, Doing::Playing, 9_000);
    rig.helper.sound(second, Doing::Playing, 5);
    rig.until_playing(&songs[1]);
    rig.until_at(Duration::from_millis(5));
}

#[test]
fn the_page_says_why_a_song_is_not_there() {
    let mut rig = Rig::new();
    let songs = songs(2);
    rig.playable(&songs);
    let load = rig.play_officially(&songs);
    let report = PlayerReport::Refused {
        status: "ERROR".to_owned(),
        reason: "Video unavailable".to_owned(),
    };
    rig.helper.report(load, report);
    let why = ResolveError::Unavailable(Reason::Gone);
    let song = Arc::new(songs[0].clone());
    assert_eq!(rig.message(), Message::CannotPlay { song, why });
    let view = rig.until_playing(&songs[1]);
    let first = view.queue.entries().next().unwrap();
    assert_eq!(first.blocked, Some(Reason::Gone));
}

#[test]
fn a_closed_consent_page_is_not_shown_again() {
    let mut rig = Rig::impatient();
    let songs = songs(3);
    rig.playable(&songs);
    rig.provider.plays_officially(&songs[1]);
    rig.play_officially(&songs);
    rig.helper.tell(FromHelper::Consent(Consent::Asked));
    assert_eq!(rig.message(), Message::AsksConsent);
    std::thread::sleep(SHORT_PATIENCE * 3 / 2);
    assert_eq!(rig.helper.starts(), 1);
    rig.helper.tell(FromHelper::Consent(Consent::Closed));
    let song = Arc::new(songs[0].clone());
    assert_eq!(rig.message(), Message::NoConsent(song));
    let message = rig.message();
    assert!(matches!(message, Message::CannotPlay { .. }), "{message:?}");
    rig.until_playing(&songs[2]);
    assert_eq!(rig.helper.starts(), 1);
}

#[test]
fn without_webview_the_music_goes_on() {
    let mut rig = Rig::new();
    let songs = songs(2);
    rig.playable(&songs);
    rig.play_officially(&songs);
    rig.helper.tell(FromHelper::MissingWebview);
    assert_eq!(rig.message(), Message::NeedsWebview);
    rig.until_playing(&songs[1]);
}

#[test]
fn a_page_that_pauses_itself_pauses_the_song() {
    let rig = Rig::new();
    let load = rig.play_officially(&songs(1));
    rig.helper.sound(load, Doing::Playing, 10);
    rig.until_state(PlayState::Playing);
    rig.helper.report(load, PlayerReport::PausedItself);
    rig.until_state(PlayState::Paused);
    rig.send(Command::Toggle);
    rig.helper
        .order_that(|order| (order == ToHelper::Play).then_some(()));
}

#[test]
fn a_long_pause_ends_the_helper_and_play_goes_on_from_there() {
    let rig = Rig::new();
    let load = rig.play_officially(&songs(1));
    rig.helper.sound(load, Doing::Playing, 7_000);
    rig.until_at(Duration::from_secs(7));
    rig.send(Command::Pause);
    rig.until_state(PlayState::Paused);
    rig.until_helper("the paused helper ends", |helper| !helper.is_running());
    rig.send(Command::Play);
    assert_eq!(rig.helper.loaded().2, 7_000);
}

#[test]
fn the_volume_sounds_the_same_on_both_decks() {
    let rig = Rig::new();
    rig.send(Command::SetVolume(Volume::from(50)));
    let songs = songs(1);
    rig.provider.plays_officially(&songs[0]);
    rig.play(&songs);
    let volume = rig.helper.order_that(|order| match order {
        ToHelper::Load { volume, .. } => Some(volume),
        _ => None,
    });
    assert_eq!(volume, 25);
    rig.send(Command::SetVolume(Volume::from(3)));
    rig.send(Command::Mute(true));
    assert_eq!(rig.helper.next_order(), ToHelper::Volume(1));
    assert_eq!(rig.helper.next_order(), ToHelper::Volume(0));
}

#[test]
fn whoever_started_last_plays() {
    let rig = Rig::slow();
    let songs = songs(1);
    rig.playable(&songs);
    rig.play(&songs);
    rig.until_state(PlayState::Playing);
    let video = rig.open_video();
    let tell = |news| rig.helper.tell(FromHelper::Video { load: video, news });
    rig.until_state(PlayState::Paused);
    tell(VideoNews::Playing);
    std::thread::sleep(Duration::from_millis(50));
    rig.send(Command::Play);
    rig.helper
        .order_that(|order| (order == ToHelper::PauseVideo).then_some(()));
    tell(VideoNews::Playing);
    rig.until_state(PlayState::Playing);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(rig.view().now.state, PlayState::Playing);
    tell(VideoNews::Paused);
    tell(VideoNews::Playing);
    rig.until_state(PlayState::Paused);
    assert!(rig.helper.is_running());
    tell(VideoNews::Closed);
    rig.until_helper("the helper ends", |helper| !helper.is_running());
}

#[test]
fn a_video_without_a_helper_says_so() {
    let mut rig = Rig::new();
    rig.helper.lock().cannot_start = true;
    rig.send(Command::OpenVideo {
        video: VideoId::parse("K0HSD_i2DvA").unwrap(),
        from: Duration::ZERO,
        title: String::new(),
    });
    assert_eq!(rig.message(), Message::CannotOpenVideo);
}
