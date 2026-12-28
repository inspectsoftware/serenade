use std::{rc::Rc, time::Duration};

use gpui_kit::{App, Context, SharedString, Task, Window};
use serenade_core::provider::{Reason, ResolveError, Tried};
use serenade_player::{Command, Message};

use crate::{desk::Desk, texts};

const SHOWN_FOR: Duration = Duration::from_secs(6);
const SHOWN_WITH_BUTTON_FOR: Duration = Duration::from_secs(12);

const WEBVIEW_DOWNLOAD: &str = "https://developer.microsoft.com/microsoft-edge/webview2/consumer/";

type Act = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone)]
pub struct Notice {
    pub text: SharedString,
    pub is_problem: bool,
    pub button: Option<(SharedString, Act)>,
}

#[derive(Default)]
pub struct Notices {
    shown: Option<Notice>,
    leaving: Option<Task<()>>,
}

impl Notice {
    pub fn news(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            is_problem: false,
            button: None,
        }
    }

    pub fn problem(text: impl Into<SharedString>) -> Self {
        Self {
            is_problem: true,
            ..Self::news(text)
        }
    }

    pub fn button(
        mut self,
        label: SharedString,
        act: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.button = Some((label, Rc::new(act)));
        self
    }

    pub fn show(self, cx: &mut App) {
        let notices = Desk::of(cx).notices.clone();
        notices.update(cx, |notices, cx| notices.show(self, cx));
    }
}

impl Notices {
    pub fn shown(&self) -> Option<&Notice> {
        self.shown.as_ref()
    }

    pub fn show(&mut self, notice: Notice, cx: &mut Context<Self>) {
        let time = if notice.button.is_some() {
            SHOWN_WITH_BUTTON_FOR
        } else {
            SHOWN_FOR
        };
        self.shown = Some(notice);
        self.leaving = Some(cx.spawn(async move |notices, cx| {
            cx.background_executor().timer(time).await;
            let _ = notices.update(cx, |notices, cx| notices.close(cx));
        }));
        cx.notify();
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.shown = None;
        cx.notify();
    }

    pub fn hear(&mut self, message: &Message, cx: &mut Context<Self>) {
        if let Some(notice) = notice_for(message) {
            self.show(notice, cx);
        }
    }
}

fn notice_for(message: &Message) -> Option<Notice> {
    let play_again = |text| {
        Notice::problem(text).button(texts::try_again(), |_, cx| Desk::play(cx, Command::Play))
    };
    Some(match message {
        Message::CannotPlay { song, why } => {
            let text = texts::cannot_play(song.title.clone(), why_not(why).to_string());
            let notice = Notice::problem(text);
            if *why == ResolveError::Unavailable(Reason::Live) {
                let song = song.clone();
                notice.button(texts::open_live(), move |_, cx| Desk::watch(&song, cx))
            } else {
                notice
            }
        }
        Message::SavedSongDamaged(song) => {
            Notice::news(texts::saved_song_damaged(song.title.clone()))
        }
        Message::StoppedAfterFailures => play_again(texts::stopped_after_failures()),
        Message::NothingLeftToPlay => Notice::problem(texts::nothing_left_to_play()),
        Message::Offline => play_again(texts::offline_while_playing()),
        Message::TooManySongs { retry_in } => {
            Notice::problem(texts::too_many_songs(texts::clock(*retry_in).to_string()))
        }
        Message::CannotKeepSongs => Notice::problem(texts::cannot_keep_songs()),
        Message::NothingSimilar(why) => {
            Notice::problem(texts::nothing_similar(why_not(why).to_string()))
        }
        Message::NeedsWebview => Notice::problem(texts::needs_webview())
            .button(texts::get_webview(), |_, cx| cx.open_url(WEBVIEW_DOWNLOAD)),
        Message::AsksConsent => Notice::news(texts::asks_consent()),
        Message::NoConsent(song) => Notice::problem(texts::no_consent(song.title.clone())),
        Message::CannotOpenVideo => Notice::problem(texts::cannot_open_video()),
        Message::NewRules(_) | Message::OpenLink(_) => return None,
    })
}

pub fn why_not(why: &ResolveError) -> SharedString {
    match why {
        ResolveError::Offline | ResolveError::TimedOut => texts::why_offline(),
        ResolveError::Unavailable(reason) | ResolveError::NeedsAccount(reason) => blocked(*reason),
        ResolveError::Refused => texts::why_refused(),
        ResolveError::Changed(_) => texts::why_changed(),
        ResolveError::RateLimited { retry_after: wait }
        | ResolveError::TooManySongs { retry_in: wait } => {
            texts::why_slow_down(texts::clock(*wait).to_string())
        }
    }
}

pub fn why_official(tried: &Tried) -> SharedString {
    match tried.last() {
        Some((_, ResolveError::Changed(_))) => texts::official_after_change(),
        Some((_, ResolveError::TimedOut)) => texts::official_after_waiting(),
        _ => texts::official_after_refusal(),
    }
}

pub fn blocked(reason: Reason) -> SharedString {
    match reason {
        Reason::Gone => texts::blocked_gone(),
        Reason::NotOffered => texts::blocked_not_offered(),
        Reason::Age => texts::blocked_age(),
        Reason::Live => texts::blocked_live(),
    }
}
