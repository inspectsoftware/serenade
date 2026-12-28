use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use serenade_core::helper::{Consent, FromHelper, PROTOCOL, ToHelper, VideoNews};
use tao::{
    event::WindowEvent,
    event_loop::{ControlFlow, EventLoopProxy, EventLoopWindowTarget},
    window::WindowId,
};

use crate::{
    News,
    environment::OpenError,
    guest::Guest,
    player::{BackupPlayer, Wish},
    say,
    sign_in::{Progress, SignInWindow},
    video::VideoWindow,
};

const CHECK_SIGN_IN_EVERY: Duration = Duration::from_millis(500);

pub struct Windows {
    data: PathBuf,
    news: EventLoopProxy<News>,
    guest: Guest,
    sign_in: Option<SignInWindow>,
    player: Option<BackupPlayer>,
    video: Option<VideoWindow>,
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
                if let Some(window) = &self.video {
                    window.fill_screen(is_full);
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

    pub fn look(&mut self) {
        let news = &self.news;
        let progress = self.sign_in.as_mut().and_then(|window| window.check(news));
        if let Some(Progress::Refused) = progress {
            say(&FromHelper::SignInRefused);
        }
    }

    pub fn next_look(&self) -> ControlFlow {
        match self.sign_in {
            Some(_) => ControlFlow::WaitUntil(Instant::now() + CHECK_SIGN_IN_EVERY),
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
                    let opened = BackupPlayer::open(target, &self.news, &mut self.guest, wish);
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
            } => {
                if let Some(window) = &mut self.video {
                    window.show(load, video, start_ms, &title);
                } else {
                    let (news, guest) = (&self.news, &mut self.guest);
                    let opened =
                        VideoWindow::open(target, news, guest, load, video, start_ms, &title);
                    self.video = usable(opened)?;
                }
            }
            ToHelper::PauseVideo => {
                if let Some(window) = &self.video {
                    window.pause();
                }
            }
            ToHelper::Quit => return Ok(ControlFlow::Exit),
        }
        Ok(ControlFlow::Wait)
    }

    fn with_player(&mut self, act: impl FnOnce(&mut BackupPlayer)) {
        if let Some(player) = &mut self.player {
            act(player);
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
