use std::{cell::RefCell, sync::Arc, time::Duration};

use gpui_kit::App;
use serenade_core::brand;
use serenade_player::{Sleep, SleepRule};
use tokio::sync::{mpsc::UnboundedSender, watch};
use tray_icon::{
    BadIcon, Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{CheckMenuItem, IsMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu},
};

use super::Request;
use crate::{
    desk::Desk,
    texts,
    views::{
        page::all_names,
        sound::{MINUTES_TO_SLEEP, sleep_label},
    },
};

const APP_ICON: u16 = 1;
const LONGEST_TIP: usize = 127;
const LONGEST_ENTRY: usize = 60;
const MINUTE: Duration = Duration::from_mins(1);

const TOGGLE: &str = "toggle";
const NEXT: &str = "next";
const PREVIOUS: &str = "previous";
const PRIVATE: &str = "private";
const SHOW: &str = "show";
const QUIT: &str = "quit";
const SLEEP_OFF: &str = "sleep-off";
const SLEEP_AFTER_SONG: &str = "sleep-after-song";
const SLEEP_AFTER_QUEUE: &str = "sleep-after-queue";
const SLEEP_IN: &str = "sleep-in-";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrayShown {
    pub song: Option<String>,
    pub is_playing: bool,
    pub is_private: bool,
    pub sleep: Option<Sleep>,
}

pub struct Tray {
    icon: TrayIcon,
    song: MenuItem,
    toggle: MenuItem,
    next: MenuItem,
    previous: MenuItem,
    private: CheckMenuItem,
    sleep: Submenu,
    sleep_off: CheckMenuItem,
    sleep_after_song: CheckMenuItem,
    sleep_after_queue: CheckMenuItem,
}

#[derive(Debug, thiserror::Error)]
pub enum NoTray {
    #[error("the app's icon is missing: {0}")]
    Icon(#[from] BadIcon),
    #[error(transparent)]
    Tray(#[from] tray_icon::Error),
    #[error(transparent)]
    Menu(#[from] tray_icon::menu::Error),
}

impl TrayShown {
    pub fn of(cx: &App) -> Self {
        let desk = Desk::of(cx);
        let playing = desk.playing.read(cx);
        let song = playing.song().map(|song| {
            let artists = all_names(&song.artists);
            if artists.is_empty() {
                song.title.clone()
            } else {
                format!("{} · {artists}", song.title)
            }
        });
        Self {
            song,
            is_playing: playing.is_playing(),
            is_private: desk.preferences.read(cx).settings().is_private,
            sleep: playing.now().sleep,
        }
    }

    // Explorer writes the tips of tray icons to the registry, so in private mode it names no song.
    fn tip(&self) -> String {
        let song = self.song.as_deref().filter(|_| !self.is_private);
        shortened(song.unwrap_or(brand::NAME), LONGEST_TIP)
    }

    fn entry(&self) -> String {
        match &self.song {
            Some(song) => shortened(song, LONGEST_ENTRY).replace('&', "&&"),
            None => texts::nothing_playing().to_string(),
        }
    }
}

impl Tray {
    pub fn open(tell: UnboundedSender<Request>) -> Result<Self, NoTray> {
        let entry = |id: &str, label: &str| MenuItem::with_id(id, label, true, None);
        let check = |id: &str, label: &str| CheckMenuItem::with_id(id, label, true, false, None);
        let song = MenuItem::new(texts::nothing_playing(), false, None);
        let toggle = entry(TOGGLE, &texts::play());
        let next = entry(NEXT, &texts::next());
        let previous = entry(PREVIOUS, &texts::previous());
        let private = check(PRIVATE, &texts::private_mode());
        let sleep_off = check(SLEEP_OFF, &texts::sleep_off());
        let sleep_after_song = check(SLEEP_AFTER_SONG, &texts::sleep_after_song());
        let sleep_after_queue = check(SLEEP_AFTER_QUEUE, &texts::sleep_after_queue());
        let line = PredefinedMenuItem::separator;
        let sleep = Submenu::new(texts::sleep_timer(), true);
        sleep.append_items(&[&sleep_off, &line()])?;
        for minutes in MINUTES_TO_SLEEP {
            let id = format!("{SLEEP_IN}{minutes}");
            sleep.append(&entry(&id, &texts::sleep_after(minutes)))?;
        }
        sleep.append_items(&[&line(), &sleep_after_song, &sleep_after_queue])?;
        let (show, quit) = (
            entry(SHOW, &texts::show_window(brand::NAME)),
            entry(QUIT, &texts::quit()),
        );
        let entries: [&dyn IsMenuItem; 12] = [
            &song,
            &line(),
            &toggle,
            &next,
            &previous,
            &line(),
            &private,
            &sleep,
            &line(),
            &show,
            &line(),
            &quit,
        ];
        let menu = Menu::with_items(&entries)?;
        let icon = TrayIconBuilder::new()
            .with_icon(Icon::from_resource(APP_ICON, None)?)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_tooltip(brand::NAME)
            .build()?;
        let choose = {
            let tell = tell.clone();
            move |event: MenuEvent| {
                if let Some(request) = chosen(event.id().as_ref()) {
                    let _ = tell.send(request);
                }
            }
        };
        MenuEvent::set_event_handler(Some(Arc::new(choose)));
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = tell.send(Request::Show);
            }
        }));
        Ok(Self {
            icon,
            song,
            toggle,
            next,
            previous,
            private,
            sleep,
            sleep_off,
            sleep_after_song,
            sleep_after_queue,
        })
    }

    fn show(&self, shown: &TrayShown) {
        if let Err(error) = self.icon.set_tooltip(Some(shown.tip())) {
            tracing::debug!(%error, "the tray does not take the song");
        }
        self.song.set_text(shown.entry());
        self.toggle.set_text(if shown.is_playing {
            texts::pause()
        } else {
            texts::play()
        });
        for item in [&self.toggle, &self.next, &self.previous] {
            item.set_enabled(shown.song.is_some());
        }
        self.private.set_checked(shown.is_private);
        self.sleep.set_text(match shown.sleep {
            None => texts::sleep_timer(),
            Some(sleep) => texts::sleep_timer_is(sleep_label(sleep).to_string()),
        });
        self.sleep_off.set_checked(shown.sleep.is_none());
        let is = |sleep| shown.sleep == Some(sleep);
        self.sleep_after_song.set_checked(is(Sleep::AfterSong));
        self.sleep_after_queue.set_checked(is(Sleep::AfterQueue));
    }
}

/// A click on an entry changes its check mark at once, so each notice of `shown` shows
/// everything again.
pub async fn keep(tray: &RefCell<Option<Tray>>, mut shown: watch::Receiver<TrayShown>) {
    loop {
        let now = shown.borrow_and_update().clone();
        if let Some(tray) = &*tray.borrow() {
            tray.show(&now);
        }
        if shown.changed().await.is_err() {
            return;
        }
    }
}

fn chosen(id: &str) -> Option<Request> {
    Some(match id {
        TOGGLE => Request::Toggle,
        NEXT => Request::Next,
        PREVIOUS => Request::Previous,
        PRIVATE => Request::TogglePrivate,
        SHOW => Request::Show,
        QUIT => Request::Quit,
        SLEEP_OFF => Request::Sleep(None),
        SLEEP_AFTER_SONG => Request::Sleep(Some(SleepRule::EndOfSong)),
        SLEEP_AFTER_QUEUE => Request::Sleep(Some(SleepRule::EndOfQueue)),
        other => {
            let minutes: u32 = other.strip_prefix(SLEEP_IN)?.parse().ok()?;
            Request::Sleep(Some(SleepRule::After(MINUTE * minutes)))
        }
    })
}

fn shortened(text: &str, longest: usize) -> String {
    if text.encode_utf16().count() <= longest {
        return text.to_owned();
    }
    let mut room = longest - 1;
    let mut short: String = text
        .chars()
        .take_while(|letter| {
            let fits = letter.len_utf16() <= room;
            room = room.saturating_sub(letter.len_utf16());
            fits
        })
        .collect();
    short.truncate(short.trim_end().len());
    short.push('…');
    short
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_names_fit_into_the_tip() {
        assert_eq!(shortened("Short", 5), "Short");
        assert_eq!(shortened("Longer", 5), "Long…");
        assert_eq!(shortened("Two words", 5), "Two…");
        assert_eq!(shortened("a🎵🎵🎵", 6), "a🎵🎵…");
        let shown = TrayShown {
            song: Some("🎵".repeat(100)),
            ..TrayShown::default()
        };
        assert!(shown.tip().encode_utf16().count() <= LONGEST_TIP);
    }

    #[test]
    fn the_tip_names_no_song_in_private_mode() {
        let mut shown = TrayShown {
            song: Some("A song".to_owned()),
            ..TrayShown::default()
        };
        assert_eq!(shown.tip(), "A song");
        shown.is_private = true;
        assert_eq!(shown.tip(), brand::NAME);
        assert_eq!(shown.entry(), "A song");
    }

    #[test]
    fn entries_name_what_they_ask_for() {
        let in_half_an_hour = SleepRule::After(MINUTE * 30);
        assert_eq!(
            chosen("sleep-in-30"),
            Some(Request::Sleep(Some(in_half_an_hour)))
        );
        assert_eq!(chosen("quit"), Some(Request::Quit));
        assert_eq!(chosen("something else"), None);
        let shown = TrayShown {
            song: Some("You & I".to_owned()),
            ..TrayShown::default()
        };
        assert_eq!(shown.entry(), "You && I");
    }
}
