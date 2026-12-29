use std::{
    collections::VecDeque,
    future::pending,
    sync::Arc,
    time::{Duration, Instant},
};

use serenade_audio::{Event, PlayState};
use serenade_core::{
    VideoId, Volume,
    helper::{Consent, Doing, FromHelper, PlayerNews, PlayerReport, ToHelper, VideoNews},
    provider::ResolveError,
    stream::{Guise, LoadId},
};
use tokio::time::{sleep_until, timeout};
use url::Url;

use crate::{
    helper::{Link, StartHelper},
    listener::{Listener, Pass},
};

const NEAR_END: Duration = Duration::from_secs(30);
const RESTARTS: usize = 1;
const FAREWELL: Duration = Duration::from_secs(4);
const PASS_IS_BACK_WITHIN: Duration = Duration::from_secs(6);
const ASK_FOR_PASS_EVERY: Duration = Duration::from_millis(100);

#[derive(Clone, Copy, Debug)]
pub struct Patience {
    pub without_progress: Duration,
    pub while_paused: Duration,
    pub while_unused: Duration,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            without_progress: Duration::from_secs(20),
            while_paused: Duration::from_mins(5),
            while_unused: Duration::from_mins(1),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum BackupNews {
    Sound(Event),
    Changed,
    CannotPlay { load: LoadId, why: ResolveError },
    Broke(LoadId),
    MissingWebview(Option<LoadId>),
    AsksConsent,
    NoConsent(LoadId),
    VideoPlays,
    CannotOpenVideo,
    OpenLink(Url),
}

pub struct Backup {
    start_helper: StartHelper,
    patience: Patience,
    consent_title: String,
    listener: Arc<dyn Listener>,
    is_private: bool,
    run: Option<Run>,
    song: Option<OnAir>,
    video: Option<Video>,
    volume: u8,
    unused_since: Instant,
    untold: VecDeque<BackupNews>,
}

/// One life of the helper process. It is somebody from start to end.
struct Run {
    link: Link,
    visitor: Visitor,
}

enum Visitor {
    Guest,
    Private,
    Account(Pass),
}

struct OnAir {
    load: LoadId,
    song: VideoId,
    guise: Guise,
    plays: bool,
    at: Duration,
    length: Option<Duration>,
    ad: Option<Duration>,
    state: PlayState,
    has_sounded: bool,
    is_near_end: bool,
    is_asking: bool,
    is_loaded: bool,
    waits_for_pass_since: Option<Instant>,
    restarts: usize,
    moved_at: Instant,
}

enum Connection {
    Ready,
    /// The sign-in is lent to a helper that is still ending, or is just being renewed.
    NoPassYet,
    Impossible,
}

struct Video {
    load: LoadId,
    is_playing: bool,
    must_pause: bool,
}

impl Backup {
    pub fn new(
        start_helper: StartHelper,
        consent_title: String,
        listener: Arc<dyn Listener>,
        patience: Patience,
    ) -> Self {
        Self {
            start_helper,
            patience,
            consent_title,
            listener,
            is_private: false,
            run: None,
            song: None,
            video: None,
            volume: loudness(Volume::default()),
            unused_since: Instant::now(),
            untold: VecDeque::new(),
        }
    }

    pub fn is_on_air(&self) -> bool {
        self.song.is_some()
    }

    pub fn ad(&self) -> Option<Duration> {
        self.song.as_ref()?.ad
    }

    pub fn length(&self) -> Option<Duration> {
        self.song.as_ref()?.length
    }

    /// The next song or video opens in a browser that keeps nothing, or in the usual one.
    pub fn be_private(&mut self, is_private: bool) {
        self.is_private = is_private;
    }

    /// Whether the song plays on a page that adds it to the account's history itself.
    pub fn is_signed_in(&self) -> bool {
        let visitor = self.run.as_ref().map(|run| &run.visitor);
        self.song.is_some() && matches!(visitor, Some(Visitor::Account(_)))
    }

    /// Ends a signed-in run at once, and the song it plays.
    pub fn sign_out(&mut self) {
        let visitor = self.run.as_ref().map(|run| &run.visitor);
        if matches!(visitor, Some(Visitor::Account(_))) {
            self.song = None;
            self.unused_since = Instant::now();
            self.end_run();
        }
    }

    pub async fn close(self) {
        if let Some(run) = self.run {
            run.end().await;
        }
    }

    pub fn load(
        &mut self,
        load: LoadId,
        song: &VideoId,
        start: Duration,
        plays: bool,
        guise: Guise,
    ) {
        self.song = Some(OnAir {
            load,
            song: song.clone(),
            guise,
            plays,
            at: start,
            length: None,
            ad: None,
            state: PlayState::Loading,
            has_sounded: false,
            is_near_end: false,
            is_asking: false,
            is_loaded: false,
            waits_for_pass_since: None,
            restarts: 0,
            moved_at: Instant::now(),
        });
        self.untold
            .push_back(BackupNews::Sound(Event::State(PlayState::Loading)));
        self.send_song();
    }

    pub fn play(&mut self) {
        let Some(song) = &mut self.song else {
            return;
        };
        song.plays = true;
        song.moved_at = Instant::now();
        if song.is_loaded {
            self.order(ToHelper::Play);
        } else {
            self.send_song();
        }
    }

    pub fn pause(&mut self) {
        if let Some(song) = &mut self.song {
            song.plays = false;
            song.moved_at = Instant::now();
            self.order(ToHelper::Pause);
        }
    }

    pub fn seek(&mut self, to: Duration) {
        if let Some(song) = &mut self.song {
            song.at = to;
            song.moved_at = Instant::now();
            self.order(ToHelper::Seek {
                to_ms: milliseconds(to),
            });
        }
    }

    pub fn stop(&mut self) {
        if self.song.take().is_some() {
            self.unused_since = Instant::now();
            self.order(ToHelper::Stop);
        }
    }

    pub fn set_volume(&mut self, volume: Volume) {
        self.volume = loudness(volume);
        self.order(ToHelper::Volume(self.volume));
    }

    pub fn open_video(&mut self, load: LoadId, video: VideoId, start: Duration, title: String) {
        if !matches!(self.connect(None), Connection::Ready) {
            self.untold.push_back(BackupNews::CannotOpenVideo);
            return;
        }
        self.video = Some(Video {
            load,
            is_playing: false,
            must_pause: false,
        });
        self.order(ToHelper::OpenVideo {
            load,
            video,
            start_ms: milliseconds(start),
            title,
        });
    }

    pub fn pause_video(&mut self) {
        if let Some(video) = &mut self.video {
            video.must_pause = video.is_playing;
            self.order(ToHelper::PauseVideo);
        }
    }

    pub async fn next(&mut self) -> BackupNews {
        loop {
            if let Some(news) = self.untold.pop_front() {
                return news;
            }
            let deadline = self.deadline();
            let wait = async {
                match deadline {
                    Some(at) => sleep_until(at.into()).await,
                    None => pending().await,
                }
            };
            let message = async {
                match &mut self.run {
                    Some(run) => run.link.news.recv().await,
                    None => pending().await,
                }
            };
            tokio::select! {
                message = message => match message {
                    Some(message) => self.hear(message),
                    None => self.start_again(),
                },
                () = wait => self.lose_patience(),
            }
        }
    }

    fn deadline(&self) -> Option<Instant> {
        let patience = self.patience;
        match &self.song {
            Some(song) if song.waits_for_pass_since.is_some() => {
                Some(song.moved_at + ASK_FOR_PASS_EVERY)
            }
            _ if self.run.is_none() => None,
            Some(song) if song.is_asking => None,
            Some(song) if song.plays => Some(song.moved_at + patience.without_progress),
            _ if self.video.is_some() => None,
            Some(song) => Some(song.moved_at + patience.while_paused),
            None => Some(self.unused_since + patience.while_unused),
        }
    }

    fn lose_patience(&mut self) {
        let song = self.song.as_ref();
        if song.is_some_and(|song| song.waits_for_pass_since.is_some()) {
            self.send_song();
        } else if song.is_some_and(|song| song.plays) {
            tracing::warn!("the backup player does not move");
            self.start_again();
        } else {
            self.end_run();
        }
    }

    fn end_run(&mut self) {
        self.video = None;
        if let Some(song) = &mut self.song {
            song.is_loaded = false;
        }
        if let Some(run) = self.run.take() {
            tokio::spawn(run.end());
        }
    }

    fn start_again(&mut self) {
        self.run = None;
        self.video = None;
        let Some(song) = &mut self.song else {
            return;
        };
        let load = song.load;
        song.is_loaded = false;
        song.restarts += 1;
        if song.restarts > RESTARTS {
            self.break_down(load);
        } else if song.plays {
            self.send_song();
        }
    }

    fn break_down(&mut self, load: LoadId) {
        self.song = None;
        self.unused_since = Instant::now();
        self.untold.push_back(BackupNews::Broke(load));
    }

    fn connect(&mut self, guise: Option<Guise>) -> Connection {
        if self.run.as_ref().is_some_and(|run| self.fits(run, guise)) {
            return Connection::Ready;
        }
        self.end_run();
        let visitor = match guise {
            _ if self.is_private => Visitor::Private,
            Some(Guise::Account) => match self.listener.lend() {
                Some(pass) => Visitor::Account(pass),
                None if self.may_wait_for_a_pass() => return Connection::NoPassYet,
                None => Visitor::Guest,
            },
            _ => Visitor::Guest,
        };
        let link = match (self.start_helper)() {
            Ok(link) => link,
            Err(error) => {
                tracing::error!(%error, "the helper process cannot start");
                return Connection::Impossible;
            }
        };
        if let Some(introduction) = visitor.introduction() {
            let _ = link.orders.send(introduction);
        }
        self.run = Some(Run { link, visitor });
        Connection::Ready
    }

    fn may_wait_for_a_pass(&self) -> bool {
        let song = self.song.as_ref();
        let since = song.and_then(|song| song.waits_for_pass_since);
        self.listener.account().is_some()
            && since.is_none_or(|since| since.elapsed() < PASS_IS_BACK_WITHIN)
    }

    /// A video opens signed out in any helper; a song needs the right one.
    fn fits(&self, run: &Run, guise: Option<Guise>) -> bool {
        match (&run.visitor, guise) {
            (Visitor::Account(pass), Some(Guise::Account)) => {
                self.listener.account() == Some(pass.account)
            }
            (Visitor::Account(_), Some(Guise::Guest)) | (_, Some(Guise::Account)) => false,
            (Visitor::Account(_) | Visitor::Guest, _) => !self.is_private,
            (Visitor::Private, _) => self.is_private,
        }
    }

    fn send_song(&mut self) {
        let Some(guise) = self.song.as_ref().map(|song| song.guise) else {
            return;
        };
        let connection = self.connect(Some(guise));
        let Some(song) = &mut self.song else {
            return;
        };
        song.moved_at = Instant::now();
        song.is_asking = false;
        match connection {
            Connection::Ready => song.waits_for_pass_since = None,
            Connection::NoPassYet => {
                song.waits_for_pass_since.get_or_insert(song.moved_at);
                return;
            }
            Connection::Impossible => {
                let load = song.load;
                return self.break_down(load);
            }
        }
        song.is_loaded = true;
        let order = ToHelper::Load {
            load: song.load,
            song: song.song.clone(),
            start_ms: milliseconds(song.at),
            plays: song.plays,
            volume: self.volume,
            consent_title: self.consent_title.clone(),
        };
        self.order(order);
    }

    fn order(&self, order: ToHelper) {
        if let Some(run) = &self.run {
            let _ = run.link.orders.send(order);
        }
    }

    fn hear(&mut self, message: FromHelper) {
        match message {
            FromHelper::Player(news) => self.hear_player(news),
            FromHelper::Consent(news) => self.hear_consent(news),
            FromHelper::Video { load, news } => self.hear_video(load, news),
            FromHelper::MissingWebview => {
                let song = self.song.take().map(|song| song.load);
                self.video = None;
                self.unused_since = Instant::now();
                self.untold.push_back(BackupNews::MissingWebview(song));
            }
            FromHelper::Cookies(cookies) => {
                if let Some(Visitor::Account(pass)) = self.run.as_ref().map(|run| &run.visitor) {
                    pass.loan.give_back(cookies);
                }
            }
            FromHelper::OpenLink(url) => self.untold.push_back(BackupNews::OpenLink(url)),
            FromHelper::Hello(_)
            | FromHelper::SignedIn { .. }
            | FromHelper::SignInRefused
            | FromHelper::SignInClosed => {}
        }
    }

    fn hear_player(&mut self, PlayerNews { load, report }: PlayerNews) {
        let Some(song) = self.song.as_mut().filter(|song| song.load == load) else {
            return;
        };
        let mut tell = |event| self.untold.push_back(BackupNews::Sound(event));
        match report {
            PlayerReport::Sound {
                doing,
                at_ms,
                length_ms,
            } => {
                let state = match doing {
                    Doing::Loading => PlayState::Loading,
                    Doing::Playing => PlayState::Playing,
                    Doing::Paused => PlayState::Paused,
                };
                let at = Duration::from_millis(at_ms);
                if doing == Doing::Playing && at != song.at {
                    song.moved_at = Instant::now();
                }
                song.ad = None;
                song.length = Some(Duration::from_millis(length_ms)).filter(|it| !it.is_zero());
                if song.state != state {
                    song.state = state;
                    tell(Event::State(state));
                }
                if doing == Doing::Playing && !song.has_sounded {
                    song.has_sounded = true;
                    tell(Event::Started(load));
                }
                if doing != Doing::Loading {
                    song.at = at;
                    tell(Event::Position {
                        load,
                        at,
                        rate: 1.0,
                    });
                }
                let left = song.length.map(|length| length.saturating_sub(at));
                if song.has_sounded && !song.is_near_end && left.is_some_and(|it| it <= NEAR_END) {
                    song.is_near_end = true;
                    tell(Event::NearEnd(load));
                }
            }
            PlayerReport::Ad { left_ms } => {
                song.moved_at = Instant::now();
                song.ad = Some(Duration::from_millis(left_ms));
                let state = if song.plays {
                    PlayState::Playing
                } else {
                    PlayState::Paused
                };
                if song.state != state {
                    song.state = state;
                    tell(Event::State(state));
                }
                self.untold.push_back(BackupNews::Changed);
            }
            PlayerReport::PausedItself => {
                song.plays = false;
                song.state = PlayState::Paused;
                tell(Event::PausedItself);
                tell(Event::State(PlayState::Paused));
            }
            PlayerReport::Ended => {
                self.song = None;
                self.unused_since = Instant::now();
                self.untold
                    .push_back(BackupNews::Sound(Event::State(PlayState::Idle)));
                self.untold.push_back(BackupNews::Sound(Event::Ended(load)));
            }
            PlayerReport::Refused { status, reason } => {
                self.song = None;
                self.unused_since = Instant::now();
                let why = ResolveError::refusal(&status, &reason);
                self.untold.push_back(BackupNews::CannotPlay { load, why });
            }
        }
    }

    fn hear_consent(&mut self, news: Consent) {
        let Some(song) = &mut self.song else {
            return;
        };
        match news {
            Consent::Asked => {
                song.is_asking = true;
                self.untold.push_back(BackupNews::AsksConsent);
            }
            Consent::Answered => {
                song.is_asking = false;
                song.moved_at = Instant::now();
            }
            Consent::Closed => {
                let load = song.load;
                self.song = None;
                self.unused_since = Instant::now();
                self.untold.push_back(BackupNews::NoConsent(load));
            }
        }
    }

    fn hear_video(&mut self, load: LoadId, news: VideoNews) {
        let Some(video) = self.video.as_mut().filter(|video| video.load == load) else {
            return;
        };
        match news {
            VideoNews::Playing => {
                video.is_playing = true;
                if !video.must_pause {
                    self.untold.push_back(BackupNews::VideoPlays);
                }
            }
            VideoNews::Paused => {
                video.is_playing = false;
                video.must_pause = false;
            }
            VideoNews::Closed => {
                self.video = None;
                self.unused_since = Instant::now();
            }
        }
    }
}

impl Run {
    /// Lets the helper go, and waits for the last cookies of a sign-in.
    async fn end(mut self) {
        let _ = self.link.orders.send(ToHelper::Quit);
        let Visitor::Account(pass) = self.visitor else {
            return;
        };
        let last_words = async {
            while let Some(message) = self.link.news.recv().await {
                if let FromHelper::Cookies(cookies) = message {
                    pass.loan.give_back(cookies);
                }
            }
        };
        let _ = timeout(FAREWELL, last_words).await;
    }
}

impl Visitor {
    fn introduction(&self) -> Option<ToHelper> {
        match self {
            Self::Guest => None,
            Self::Private => Some(ToHelper::BePrivate),
            Self::Account(pass) => Some(ToHelper::UseAccount {
                cookies: pass.loan.cookies(),
                auth_user: pass.auth_user,
                page_id: pass.page_id.clone(),
            }),
        }
    }
}

fn loudness(volume: Volume) -> u8 {
    let percent = (volume.gain() * 100.0).round() as u8;
    percent.max(u8::from(volume.percent() > 0))
}

fn milliseconds(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}
