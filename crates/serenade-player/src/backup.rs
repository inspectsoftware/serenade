use std::{
    collections::VecDeque,
    future::pending,
    time::{Duration, Instant},
};

use serenade_audio::{Event, PlayState};
use serenade_core::{
    VideoId, Volume,
    helper::{Consent, Doing, FromHelper, PlayerNews, PlayerReport, ToHelper, VideoNews},
    provider::ResolveError,
    stream::LoadId,
};
use tokio::time::sleep_until;
use url::Url;

use crate::helper::{Link, StartHelper};

const NEAR_END: Duration = Duration::from_secs(30);
const RESTARTS: usize = 1;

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
    link: Option<Link>,
    song: Option<OnAir>,
    video: Option<Video>,
    volume: u8,
    unused_since: Instant,
    untold: VecDeque<BackupNews>,
}

struct OnAir {
    load: LoadId,
    song: VideoId,
    plays: bool,
    at: Duration,
    length: Option<Duration>,
    ad: Option<Duration>,
    state: PlayState,
    has_sounded: bool,
    is_near_end: bool,
    is_asking: bool,
    restarts: usize,
    moved_at: Instant,
}

struct Video {
    load: LoadId,
    is_playing: bool,
    must_pause: bool,
}

impl Backup {
    pub fn new(start_helper: StartHelper, consent_title: String, patience: Patience) -> Self {
        Self {
            start_helper,
            patience,
            consent_title,
            link: None,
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

    pub fn load(&mut self, load: LoadId, song: &VideoId, start: Duration, plays: bool) {
        self.song = Some(OnAir {
            load,
            song: song.clone(),
            plays,
            at: start,
            length: None,
            ad: None,
            state: PlayState::Loading,
            has_sounded: false,
            is_near_end: false,
            is_asking: false,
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
        if self.link.is_some() {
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
        if !self.connect() {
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
            let Some(link) = &mut self.link else {
                return pending().await;
            };
            tokio::select! {
                message = link.news.recv() => match message {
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
            Some(song) if song.is_asking => None,
            Some(song) if song.plays => Some(song.moved_at + patience.without_progress),
            _ if self.video.is_some() => None,
            Some(song) => Some(song.moved_at + patience.while_paused),
            None => Some(self.unused_since + patience.while_unused),
        }
    }

    fn lose_patience(&mut self) {
        if self.song.as_ref().is_some_and(|song| song.plays) {
            tracing::warn!("the backup player does not move");
            self.start_again();
        } else {
            self.link = None;
        }
    }

    fn start_again(&mut self) {
        self.link = None;
        self.video = None;
        let Some(song) = &mut self.song else {
            return;
        };
        let load = song.load;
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

    fn connect(&mut self) -> bool {
        if self.link.is_none() {
            match (self.start_helper)() {
                Ok(link) => self.link = Some(link),
                Err(error) => tracing::error!(%error, "the helper process cannot start"),
            }
        }
        self.link.is_some()
    }

    fn send_song(&mut self) {
        let is_connected = self.connect();
        let Some(song) = &mut self.song else {
            return;
        };
        if !is_connected {
            let load = song.load;
            return self.break_down(load);
        }
        song.moved_at = Instant::now();
        song.is_asking = false;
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
        if let Some(link) = &self.link {
            let _ = link.orders.send(order);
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
                    tell(Event::Position { load, at });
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

fn loudness(volume: Volume) -> u8 {
    let percent = (volume.gain() * 100.0).round() as u8;
    percent.max(u8::from(volume.percent() > 0))
}

fn milliseconds(time: Duration) -> u64 {
    u64::try_from(time.as_millis()).unwrap_or(u64::MAX)
}
