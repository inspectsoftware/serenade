use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use serenade_core::{
    Cookie,
    helper::{Consent, FromHelper, PROTOCOL, ToHelper, VideoNews, VideoPlace},
    stream::LoadId,
};
use tao::{
    event::WindowEvent,
    event_loop::{ControlFlow, EventLoopProxy, EventLoopWindowTarget},
    window::WindowId,
};

use crate::{
    News,
    environment::OpenError,
    player::{BackupPlayer, Wish},
    room::{Guest, Member},
    say,
    sign_in::{Progress, SignInWindow},
    video::{Film, VideoWindow},
};

const CHECK_SIGN_IN_EVERY: Duration = Duration::from_millis(500);
const READ_COOKIES_EVERY: Duration = Duration::from_secs(30);
const LAST_COOKIES_TAKE: Duration = Duration::from_secs(2);

pub struct Windows {
    data: PathBuf,
    news: EventLoopProxy<News>,
    guest: Guest,
    sign_in: Option<SignInWindow>,
    player: Option<BackupPlayer>,
    video: Option<VideoWindow>,
    account: Option<Account>,
}

struct Account {
    member: Member,
    told: Vec<Cookie>,
    next_reading: Instant,
    ends_at: Option<Instant>,
}

impl Windows {
    pub fn new(data: PathBuf, news: EventLoopProxy<News>) -> Self {
        Self {
            guest: Guest::new(&data),
            data,
            news,
            sign_in: None,
            player: None,
            video: None,
            account: None,
        }
    }

    pub fn take(
        &mut self,
        news: News,
        target: &EventLoopWindowTarget<News>,
    ) -> Result<ControlFlow, String> {
        match news {
            News::Message(message) => return self.obey(message, target),
            News::ParentGone => return Ok(ControlFlow::Exit),
            News::Cookies(cookies) => {
                let window = self.sign_in.as_mut();
                if let Some(cookies) = window.and_then(|window| window.finish(cookies)) {
                    say(&FromHelper::SignedIn { cookies });
                    self.sign_in = None;
                }
            }
            News::AccountCookies(cookies) => {
                if let Some(account) = &mut self.account {
                    if !cookies.is_empty() && account.told != cookies {
                        say(&FromHelper::Cookies(cookies.clone()));
                        account.told = cookies;
                    }
                    if account.ends_at.is_some() {
                        return Ok(ControlFlow::Exit);
                    }
                }
            }
            News::PlayerPageLeft => self.with_player(BackupPlayer::page_left),
            News::PlayerPageAt(url) => {
                if let Some(player) = &mut self.player
                    && player.page_at(&url)
                {
                    say(&FromHelper::Consent(if player.is_asking() {
                        Consent::Asked
                    } else {
                        Consent::Answered
                    }));
                }
            }
            News::FromPlayerPage(message) => {
                let player = self.player.as_mut();
                if let Some(news) = player.and_then(|player| player.hear(message)) {
                    say(&FromHelper::Player(news));
                }
            }
            News::FromVideoPage(message) => {
                if let Some(window) = &mut self.video
                    && let Some(news) = window.hear(message)
                {
                    let load = window.load();
                    say(&FromHelper::Video { load, news });
                }
            }
            News::VideoFillsScreen(is_full) => {
                self.with_video(|window| window.fill_screen(is_full));
            }
            News::PlaceVideo(newest) => {
                if let Some((load, place)) = newest.take() {
                    self.place_video(load, place);
                }
            }
            News::OpenLink(url) => say(&FromHelper::OpenLink(url)),
        }
        Ok(ControlFlow::Wait)
    }

    pub fn window_event(&mut self, id: WindowId, event: &WindowEvent) {
        if !matches!(event, WindowEvent::CloseRequested) {
            return;
        }
        if self
            .sign_in
            .as_ref()
            .is_some_and(|open| open.window() == id)
        {
            self.sign_in = None;
            say(&FromHelper::SignInClosed);
        }
        if let Some(player) = self.player.as_mut().filter(|open| open.window() == id) {
            player.stop();
            say(&FromHelper::Consent(Consent::Closed));
        }
        if let Some(window) = self.video.take_if(|open| open.window() == id) {
            let load = window.load();
            say(&FromHelper::Video {
                load,
                news: VideoNews::Closed,
            });
        }
    }

    pub fn look(&mut self) -> ControlFlow {
        let news = &self.news;
        let progress = self.sign_in.as_mut().and_then(|window| window.check(news));
        if let Some(Progress::Refused) = progress {
            say(&FromHelper::SignInRefused);
        }
        let now = Instant::now();
        if let Some(account) = &mut self.account {
            if account.ends_at.is_some_and(|at| now >= at) {
                return ControlFlow::Exit;
            }
            if now >= account.next_reading {
                account.next_reading = now + READ_COOKIES_EVERY;
                self.read_cookies();
            }
        }
        ControlFlow::Wait
    }

    fn read_cookies(&self) -> bool {
        let player = self.player.as_ref();
        player.is_some_and(|player| player.read_cookies(&self.news))
    }

    fn quit(&mut self) -> ControlFlow {
        if self.account.is_none() || !self.read_cookies() {
            return ControlFlow::Exit;
        }
        self.with_player(BackupPlayer::stop);
        if let Some(account) = &mut self.account {
            account.ends_at = Some(Instant::now() + LAST_COOKIES_TAKE);
        }
        ControlFlow::Wait
    }

    pub fn next_look(&self) -> ControlFlow {
        let sign_in = self.sign_in.as_ref();
        let check = sign_in.map(|_| Instant::now() + CHECK_SIGN_IN_EVERY);
        let account = self.account.as_ref();
        let reading = account.map(|account| account.ends_at.unwrap_or(account.next_reading));
        match check.into_iter().chain(reading).min() {
            Some(at) => ControlFlow::WaitUntil(at),
            None => ControlFlow::Wait,
        }
    }

    fn obey(
        &mut self,
        message: ToHelper,
        target: &EventLoopWindowTarget<News>,
    ) -> Result<ControlFlow, String> {
        match message {
            ToHelper::Hello(PROTOCOL) => {}
            ToHelper::Hello(other) => {
                return Err(format!(
                    "the app speaks version {other} of the helper messages, not {PROTOCOL}"
                ));
            }
            ToHelper::BePrivate => self.guest.be_private(),
            ToHelper::UseAccount {
                cookies,
                auth_user,
                page_id,
            } => {
                let member = Member::open(&self.data, cookies.clone(), auth_user, page_id);
                self.account = usable(member)?.map(|member| Account {
                    member,
                    told: cookies,
                    next_reading: Instant::now() + READ_COOKIES_EVERY,
                    ends_at: None,
                });
            }
            ToHelper::SignIn { title } => {
                if self.sign_in.is_none() {
                    let opened = SignInWindow::open(target, &self.data, title);
                    self.sign_in = usable(opened)?;
                }
            }
            ToHelper::Load {
                load,
                song,
                start_ms,
                plays,
                volume,
                consent_title,
            } => {
                let wish = Wish {
                    load,
                    song,
                    start_ms,
                    plays,
                    volume,
                    consent_title,
                };
                if let Some(player) = &mut self.player {
                    player.load(wish);
                } else {
                    let room = match &self.account {
                        Some(account) => Ok(account.member.room()),
                        None => self.guest.room(target),
                    };
                    let news = &self.news;
                    let opened = room.and_then(|room| BackupPlayer::open(target, news, room, wish));
                    self.player = usable(opened)?;
                }
            }
            ToHelper::Play => self.with_player(BackupPlayer::play),
            ToHelper::Pause => self.with_player(BackupPlayer::pause),
            ToHelper::Seek { to_ms } => self.with_player(|player| player.seek(to_ms)),
            ToHelper::Volume(volume) => self.with_player(|player| player.set_volume(volume)),
            ToHelper::Stop => self.with_player(BackupPlayer::stop),
            ToHelper::OpenVideo {
                load,
                video,
                start_ms,
                title,
                volume,
                place,
            } => {
                let film = Film {
                    load,
                    video,
                    start_ms,
                    title,
                    volume,
                    place,
                };
                if let Some(window) = &mut self.video {
                    window.show(film);
                } else {
                    let news = &self.news;
                    let room = self.guest.room(target);
                    let opened = room.and_then(|room| VideoWindow::open(target, news, room, film));
                    self.video = usable(opened)?;
                }
            }
            ToHelper::PlaceVideo { load, place } => self.place_video(load, place),
            ToHelper::PlayVideo => self.with_video(VideoWindow::play),
            ToHelper::PauseVideo => self.with_video(VideoWindow::pause),
            ToHelper::SeekVideo { to_ms } => self.with_video(|window| window.seek(to_ms)),
            ToHelper::VideoVolume(volume) => self.with_video(|window| window.set_volume(volume)),
            ToHelper::LeaveVideoKeyboard => self.with_video(|window| window.leave_keyboard()),
            ToHelper::CloseVideo => {
                self.with_video(|window| window.leave_keyboard());
                self.video = None;
            }
            ToHelper::Ping(number) => say(&FromHelper::Pong(number)),
            ToHelper::Quit => return Ok(self.quit()),
        }
        Ok(ControlFlow::Wait)
    }

    fn with_player(&mut self, act: impl FnOnce(&mut BackupPlayer)) {
        if let Some(player) = &mut self.player {
            act(player);
        }
    }

    fn place_video(&mut self, load: LoadId, place: VideoPlace) {
        self.with_video(|window| {
            if window.load() == load {
                window.place(place);
            }
        });
    }

    fn with_video(&mut self, act: impl FnOnce(&mut VideoWindow)) {
        if let Some(window) = &mut self.video {
            act(window);
        }
    }
}

fn usable<W>(opened: Result<W, OpenError>) -> Result<Option<W>, String> {
    match opened {
        Ok(window) => Ok(Some(window)),
        Err(OpenError::MissingWebview) => {
            say(&FromHelper::MissingWebview);
            Ok(None)
        }
        Err(error) => Err(format!("a window did not open: {error}")),
    }
}
