use std::time::Duration;

use gpui_kit::App;
use serenade_core::{Volume, link, settings::Shortcut};
use serenade_player::{Command, SleepRule};
use serenade_services::LocalCommand;
use serenade_win::{MediaButton, TaskbarButton};

use crate::{
    desk::Desk,
    main_window,
    views::{account, mini, search, transport},
};

/// What the listener asks for outside of the app's windows.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Toggle,
    Play,
    Pause,
    Next,
    Previous,
    SeekTo(Duration),
    SetVolume(Volume),
    Louder,
    Quieter,
    Like,
    SetLike(bool),
    Mini,
    Show,
    Open(String),
    TogglePrivate,
    Sleep(Option<SleepRule>),
    Quit,
}

impl Request {
    pub fn obey(self, cx: &mut App) {
        match self {
            Self::Toggle => Desk::play(cx, Command::Toggle),
            Self::Play => Desk::play(cx, Command::Play),
            Self::Pause => Desk::play(cx, Command::Pause),
            Self::Next => Desk::play(cx, Command::Next),
            Self::Previous => Desk::play(cx, Command::Previous),
            Self::SeekTo(to) => Desk::play(cx, Command::Seek(to)),
            Self::SetVolume(volume) => Desk::play(cx, Command::SetVolume(volume)),
            Self::Louder => transport::louder(cx),
            Self::Quieter => transport::quieter(cx),
            Self::Like => transport::toggle_like(cx),
            Self::SetLike(is_liked) => transport::set_like(is_liked, cx),
            Self::Mini => mini::toggle(cx),
            Self::Show => main_window::show(cx),
            Self::Open(address) => {
                main_window::show(cx);
                search::open_link(link::read(&address), cx);
            }
            Self::TogglePrivate => {
                let is_private = Desk::of(cx).preferences.read(cx).settings().is_private;
                account::set_private(!is_private, cx);
            }
            Self::Sleep(rule) => Desk::play(cx, Command::SetSleepTimer(rule)),
            Self::Quit => cx.quit(),
        }
    }
}

impl From<MediaButton> for Request {
    fn from(button: MediaButton) -> Self {
        match button {
            MediaButton::Play => Self::Play,
            MediaButton::Pause | MediaButton::Stop => Self::Pause,
            MediaButton::Next => Self::Next,
            MediaButton::Previous => Self::Previous,
            MediaButton::SeekTo(to) => Self::SeekTo(to),
        }
    }
}

impl From<TaskbarButton> for Request {
    fn from(button: TaskbarButton) -> Self {
        match button {
            TaskbarButton::Previous => Self::Previous,
            TaskbarButton::Toggle => Self::Toggle,
            TaskbarButton::Next => Self::Next,
        }
    }
}

impl From<LocalCommand> for Request {
    fn from(command: LocalCommand) -> Self {
        match command {
            LocalCommand::Play => Self::Play,
            LocalCommand::Pause => Self::Pause,
            LocalCommand::Toggle => Self::Toggle,
            LocalCommand::Next => Self::Next,
            LocalCommand::Previous => Self::Previous,
            LocalCommand::Seek(to) => Self::SeekTo(to),
            LocalCommand::SetVolume(volume) => Self::SetVolume(volume),
            LocalCommand::Like(None) => Self::Like,
            LocalCommand::Like(Some(is_liked)) => Self::SetLike(is_liked),
        }
    }
}

impl From<Shortcut> for Request {
    fn from(shortcut: Shortcut) -> Self {
        match shortcut {
            Shortcut::Toggle => Self::Toggle,
            Shortcut::Next => Self::Next,
            Shortcut::Previous => Self::Previous,
            Shortcut::Louder => Self::Louder,
            Shortcut::Quieter => Self::Quieter,
            Shortcut::Like => Self::Like,
            Shortcut::Mini => Self::Mini,
            Shortcut::Show => Self::Show,
        }
    }
}
