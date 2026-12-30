use std::{
    collections::HashSet,
    mem,
    ops::RangeInclusive,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use serenade_audio::PlayState;
use serenade_core::{
    Cookie, Token, VideoId,
    account::AccountId,
    catalogue::Song,
    helper::{Doing, FromHelper, ToHelper},
    provider::{Reason, ResolveError},
    settings::Settings,
    stream::WayId,
};
use serenade_innertube::{CookieJar, Loan, Login};
use serenade_testkit::{FakeDevices, FakeProvider, song};

use super::{LONGEST, Rig, songs, without_similar};
use crate::{Command, Listener, Message, Pass, Reporter, Stands};

const ANNA: AccountId = AccountId(1);
const BEN: AccountId = AccountId(2);

type Played = (Option<AccountId>, String);

#[derive(Default)]
pub struct FakeListener(Mutex<State>);

#[derive(Default)]
struct State {
    account: Option<AccountId>,
    login: Option<Arc<Login>>,
    disliked: HashSet<VideoId>,
    plays: Vec<Played>,
}

impl FakeListener {
    fn sign_in(&self, account: AccountId) {
        let mut state = self.lock();
        state.account = Some(account);
        state.login = Some(Login::new(CookieJar::new(cookies("first"))));
    }

    fn login(&self) -> Arc<Login> {
        self.lock().login.clone().unwrap()
    }

    fn dislike(&self, song: &Song) {
        self.lock().disliked.insert(song.id.clone());
    }

    fn plays(&self) -> Vec<Played> {
        self.lock().plays.clone()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Listener for FakeListener {
    fn account(&self) -> Option<AccountId> {
        self.lock().account
    }

    fn dislikes(&self, song: &VideoId) -> bool {
        self.lock().disliked.contains(song)
    }

    fn keep_play(&self, account: Option<AccountId>, song: Arc<Song>) {
        let played = (account, song.id.as_str().to_owned());
        self.lock().plays.push(played);
    }

    fn lend(&self) -> Option<Pass> {
        let state = self.lock();
        Some(Pass {
            account: state.account?,
            loan: state.login.as_ref()?.lend()?,
            auth_user: 1,
            page_id: Some("108".to_owned()),
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Told {
    Starts(String),
    Counts(String),
}

#[derive(Default)]
pub struct FakeReporter(Mutex<Vec<Told>>);

impl FakeReporter {
    fn hear(&self, told: Told) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(told);
    }

    fn told(&self) -> Vec<Told> {
        mem::take(&mut self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl Reporter for FakeReporter {
    fn starts(&self, song: &Song, _: Option<Duration>) {
        self.hear(Told::Starts(song.id.as_str().to_owned()));
    }

    fn counts(&self, song: &Song, length: Option<Duration>, since: Instant) {
        assert!(length.is_some() && since.elapsed() < LONGEST);
        self.hear(Told::Counts(song.id.as_str().to_owned()));
    }
}

fn cookies(value: &str) -> Vec<Cookie> {
    let names = ["SAPISID", "__Secure-1PSID", "__Secure-3PAPISID"];
    names
        .map(|name| Cookie {
            name: name.to_owned(),
            value: Token::new(value),
            domain: ".youtube.com".to_owned(),
            path: "/".to_owned(),
        })
        .to_vec()
}

fn played(account: impl Into<Option<AccountId>>, song: &Song) -> Played {
    (account.into(), song.id.as_str().to_owned())
}

fn privately() -> Settings {
    Settings {
        is_private: true,
        ..without_similar()
    }
}

impl Rig<FakeProvider> {
    fn use_settings(&self, settings: Settings) {
        self.send(Command::UseSettings(settings));
    }

    fn introduced(&self) -> ToHelper {
        self.helper.order_that(|order| match order {
            ToHelper::UseAccount { .. } | ToHelper::BePrivate | ToHelper::Load { .. } => {
                Some(order)
            }
            _ => None,
        })
    }

    fn play_as_account(&self, songs: &[Song]) -> serenade_core::stream::LoadId {
        self.listener.sign_in(ANNA);
        self.provider.plays_officially_as_account(&songs[0]);
        self.play(songs);
        assert!(matches!(self.introduced(), ToHelper::UseAccount { .. }));
        self.helper.loaded().0
    }

    fn until_lent(&self, is_lent: bool) {
        let login = self.listener.login();
        self.until("the sign-in changes hands", |_| login.is_lent() == is_lent);
    }
}

#[test]
fn a_song_heard_to_its_half_counts_for_whoever_listened_when_it_started() {
    let rig = Rig::slow();
    let songs = songs(2);
    rig.playable(&songs);
    rig.listener.sign_in(ANNA);
    rig.play(&songs);
    rig.until("the song moves", |_| {
        rig.position().at > Duration::from_millis(400)
    });
    assert_eq!(rig.listener.plays(), []);
    rig.listener.sign_in(BEN);
    rig.send(Command::ChangeListener);
    rig.until_song(&songs[1]);
    rig.until_state(PlayState::Idle);
    let wanted = [played(ANNA, &songs[0]), played(BEN, &songs[1])];
    assert_eq!(rig.listener.plays(), wanted);
}

#[test]
fn a_song_that_is_only_touched_does_not_count() {
    let rig = Rig::slow();
    let songs = songs(2);
    rig.playable(&songs);
    rig.play(&songs);
    rig.until("the song moves", |_| {
        rig.position().at > Duration::from_millis(300)
    });
    rig.send(Command::Seek(Duration::from_millis(2_800)));
    rig.until_song(&songs[1]);
    rig.until_state(PlayState::Idle);
    assert_eq!(rig.listener.plays(), [played(None, &songs[1])]);
}

#[test]
fn a_song_that_repeats_counts_every_time() {
    let rig = Rig::slow();
    let songs = songs(1);
    rig.playable(&songs);
    rig.play(&songs);
    rig.until_playing(&songs[0]);
    rig.until_state(PlayState::Idle);
    rig.send(Command::Play);
    rig.until_playing(&songs[0]);
    rig.until_state(PlayState::Idle);
    let once = played(None, &songs[0]);
    assert_eq!(rig.listener.plays(), [once.clone(), once]);
}

#[test]
fn nothing_is_kept_in_private_mode_or_without_history() {
    let mut rig = Rig::slow();
    let songs = songs(2);
    rig.playable(&songs);
    let without_history = Settings {
        record_plays: false,
        ..without_similar()
    };
    for settings in [privately(), without_history] {
        rig.settings = settings;
        rig.restart();
        rig.play(&songs[..1]);
        rig.until_playing(&songs[0]);
        rig.until_state(PlayState::Idle);
    }
    rig.use_settings(without_similar());
    rig.play(&songs);
    rig.until_playing(&songs[0]);
    rig.use_settings(privately());
    rig.use_settings(without_similar());
    rig.until_song(&songs[1]);
    rig.until_state(PlayState::Idle);
    assert_eq!(rig.listener.plays(), [played(None, &songs[1])]);
}

#[test]
fn a_song_is_reported_when_it_starts_and_once_it_is_heard_to_its_half() {
    let rig = Rig::new();
    let songs = songs(1);
    let name = songs[0].id.as_str().to_owned();
    let load = rig.play_officially(&songs);
    let hears = |seconds: RangeInclusive<u64>| {
        let last = *seconds.end();
        for second in seconds {
            rig.helper.sound(load, Doing::Playing, second * 1_000);
        }
        rig.until_at(Duration::from_secs(last));
    };
    let half = super::backup::LENGTH / 2_000;
    hears(0..=40);
    assert_eq!(rig.reporter.told(), [Told::Starts(name.clone())]);
    hears(half..=half + 20);
    assert_eq!(rig.reporter.told(), []);
    hears(half + 20..=half * 2 - 5);
    assert_eq!(rig.reporter.told(), [Told::Counts(name)]);
    hears(0..=half + 5);
    assert_eq!(rig.reporter.told(), []);
}

#[test]
fn nobody_is_told_about_short_songs_or_private_mode() {
    let mut rig = Rig::new();
    let songs = songs(1);
    let name = songs[0].id.as_str().to_owned();
    rig.playable(&songs);
    rig.play(&songs);
    rig.until_playing(&songs[0]);
    rig.until_state(PlayState::Idle);
    assert_eq!(rig.reporter.told(), [Told::Starts(name)]);
    rig.settings = privately();
    rig.restart();
    rig.play(&songs);
    rig.until_playing(&songs[0]);
    rig.until_state(PlayState::Idle);
    assert_eq!(rig.reporter.told(), []);
}

#[test]
fn disliked_songs_are_passed_unless_they_are_chosen() {
    let mut rig = Rig::new();
    let songs = songs(3);
    rig.playable(&songs);
    rig.listener.dislike(&songs[1]);
    rig.play(&songs);
    rig.until_song(&songs[2]);
    let view = rig.until_state(PlayState::Idle);
    assert_eq!(rig.asked_for(&songs[1]), 0);
    let disliked = super::entry(&view, 1);
    rig.send(Command::PlayEntry(disliked));
    rig.until("the chosen song plays", |_| rig.asked_for(&songs[1]) == 1);
    rig.until_song(&songs[2]);
    rig.until_state(PlayState::Idle);
    rig.settings.skip_disliked = false;
    rig.use_settings(rig.settings.clone());
    rig.play(&songs);
    rig.until("every song plays", |_| rig.asked_for(&songs[1]) == 2);
    assert_eq!(rig.messages(), []);
}

#[test]
fn a_dislike_takes_back_a_prepared_song() {
    let rig = Rig::slow();
    let songs = songs(3);
    rig.playable(&songs);
    rig.play(&songs);
    rig.until("the next song is found", |_| rig.asked_for(&songs[1]) == 1);
    rig.listener.dislike(&songs[1]);
    rig.send(Command::ReviewQueue);
    rig.until_song(&songs[2]);
    let heard: Vec<_> = rig.listener.plays();
    assert_eq!(heard, [played(None, &songs[0])]);
}

#[test]
fn a_signed_in_helper_gets_the_cookies_and_gives_them_back() {
    let rig = Rig::new();
    let songs = songs(2);
    rig.playable(&songs);
    let load = rig.play_as_account(&songs);
    let login = rig.listener.login();
    assert!(login.is_lent());
    rig.helper.tell(FromHelper::Cookies(cookies("second")));
    rig.until("the cookies are back", |_| {
        login.jar().cookies() == cookies("second")
    });
    rig.helper.sound(load, Doing::Playing, 0);
    for second in 1..40 {
        rig.helper.sound(load, Doing::Playing, second * 1_000);
    }
    rig.until_at(Duration::from_secs(39));
    assert_eq!(rig.listener.plays(), []);
    rig.send(Command::Next);
    rig.helper
        .order_that(|order| (order == ToHelper::Quit).then_some(()));
    assert!(login.is_lent());
    rig.helper.tell(FromHelper::Cookies(cookies("third")));
    rig.helper.crash();
    rig.until_lent(false);
    assert_eq!(login.jar().cookies(), cookies("third"));
}

#[test]
fn private_mode_ends_a_signed_in_helper_at_once() {
    let mut rig = Rig::new();
    let songs = songs(2);
    rig.playable(&songs);
    let load = rig.play_as_account(&songs);
    rig.helper.sound(load, Doing::Playing, 5_000);
    rig.until_playing(&songs[0]);
    rig.use_settings(privately());
    let song = Arc::new(songs[0].clone());
    let why = ResolveError::AccountUnused;
    assert_eq!(rig.message(), Message::CannotPlay { song, why });
    rig.helper
        .order_that(|order| (order == ToHelper::Quit).then_some(()));
    let view = rig.until_playing(&songs[1]);
    assert_eq!(view.queue.entries().next().unwrap().blocked, None);
    assert_eq!(rig.helper.starts(), 1);
}

#[test]
fn a_song_goes_on_without_the_account_when_there_is_another_way() {
    let rig = Rig::new();
    let songs = songs(1);
    let load = rig.play_as_account(&songs);
    rig.helper.sound(load, Doing::Playing, 1_000);
    rig.until_playing(&songs[0]);
    rig.playable(&songs);
    rig.use_settings(Settings {
        record_plays: false,
        ..without_similar()
    });
    let view = rig.until("another way", |view| {
        view.now.way.is_some() && view.now.way != Some(WayId::Official)
    });
    assert_eq!(super::current(&view).unwrap(), songs[0].id.as_str());
    assert_eq!(rig.asked_for(&songs[0]), 2);
}

#[test]
fn private_mode_opens_the_next_song_in_a_new_helper() {
    let rig = Rig::on(FakeDevices::plugged(&["speakers"]));
    let songs = songs(2);
    rig.provider.plays_officially(&songs[1]);
    let load = rig.play_officially(&songs);
    rig.helper.sound(load, Doing::Playing, 1_000);
    rig.until_playing(&songs[0]);
    rig.use_settings(privately());
    rig.helper.sound(load, Doing::Playing, 2_000);
    rig.until_at(Duration::from_secs(2));
    assert_eq!(rig.helper.starts(), 1);
    rig.send(Command::Next);
    rig.until_helper("a second helper", |helper| helper.starts() == 2);
    assert_eq!(rig.introduced(), ToHelper::BePrivate);
    assert_eq!(rig.helper.loaded().1, songs[1].id.as_str());
}

#[test]
fn a_video_that_opens_in_a_new_helper_lets_the_song_go_on_later() {
    let rig = Rig::new();
    let load = rig.play_officially(&songs(1));
    rig.helper.sound(load, Doing::Playing, 8_000);
    rig.until_at(Duration::from_secs(8));
    rig.use_settings(privately());
    rig.watch(&song("K0HSD_i2DvA"), Stands::Inside);
    assert_eq!(rig.helper.starts(), 2);
    rig.send(Command::CloseVideo);
    let (again, _, start) = rig.helper.loaded();
    assert_eq!((again, start), (load, 8_000));
}

#[test]
fn a_helper_waits_for_a_sign_in_that_is_still_in_use() {
    let rig = Rig::new();
    let songs = songs(1);
    rig.listener.sign_in(ANNA);
    let loan: Loan = rig.listener.login().lend().unwrap();
    rig.provider.plays_officially_as_account(&songs[0]);
    rig.play(&songs);
    rig.until_state(PlayState::Loading);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(rig.helper.starts(), 0);
    drop(loan);
    let ToHelper::UseAccount {
        cookies: sent,
        auth_user,
        page_id,
    } = rig.introduced()
    else {
        panic!("the helper has to be told who it is first");
    };
    assert_eq!(
        (sent, auth_user, page_id),
        (cookies("first"), 1, Some("108".to_owned()))
    );
}

#[test]
fn another_account_frees_the_songs_that_needed_one() {
    let mut rig = Rig::new();
    let songs = songs(2);
    rig.playable(&songs);
    rig.provider
        .always_fails(&songs[0], ResolveError::NeedsAccount(Reason::Age));
    rig.play(&songs);
    let message = rig.message();
    assert!(matches!(message, Message::CannotPlay { .. }), "{message:?}");
    rig.until("the song is grey", |view| {
        let first = view.queue.entries().next().unwrap();
        first.blocked == Some(Reason::Age)
    });
    rig.listener.sign_in(BEN);
    rig.send(Command::ChangeListener);
    rig.until("the song is free", |view| {
        view.queue.entries().all(|entry| entry.blocked.is_none())
    });
}
