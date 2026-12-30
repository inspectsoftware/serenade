use gpui_kit::{
    AnyElement, App, ClickEvent, Context, FontWeight, SharedString, Window, div, prelude::*,
};
use jiff::{Timestamp, ZonedDateTime, civil::Date, tz::TimeZone};
use serenade_core::catalogue::{Header, Item, Page, Shelf, Song};
use serenade_services::Account;
use serenade_store::Play;

use super::{
    PageView,
    header::message,
    plan::{PLAIN_HEADER, UNDER_SECTION},
};
use crate::{
    desk::Desk,
    household,
    router::{self, Part, Route},
    texts,
    ui::{Button, Icon, Space, TextSize, chip, heading, u},
    views::playlist_form,
};

impl Part {
    fn label(self) -> SharedString {
        match self {
            Self::Playlists => texts::part_playlists(),
            Self::Songs => texts::part_songs(),
            Self::Albums => texts::part_albums(),
            Self::Artists => texts::part_artists(),
            Self::Following => texts::part_following(),
            Self::Podcasts => texts::part_podcasts(),
            Self::UploadedSongs => texts::part_uploaded_songs(),
            Self::UploadedAlbums => texts::part_uploaded_albums(),
            Self::UploadedArtists => texts::part_uploaded_artists(),
            Self::History => texts::part_history(),
        }
    }

    fn picture(self) -> Icon {
        match self {
            Self::Playlists => Icon::Playlist,
            Self::Songs | Self::UploadedSongs => Icon::Note,
            Self::Albums | Self::UploadedAlbums => Icon::Album,
            Self::Artists | Self::UploadedArtists => Icon::Artist,
            Self::Following => Icon::Followed,
            Self::Podcasts => Icon::Lyrics,
            Self::History => Icon::Past,
        }
    }

    fn when_empty(self, remembers_plays: bool) -> [SharedString; 2] {
        match self {
            Self::Playlists => [texts::no_playlists(), texts::no_playlists_hint()],
            Self::Songs => [texts::no_library_songs(), texts::no_library_songs_hint()],
            Self::Albums => [texts::no_albums(), texts::no_albums_hint()],
            Self::Artists => [texts::no_artists(), texts::no_artists_hint()],
            Self::Following => [texts::no_followed(), texts::no_followed_hint()],
            Self::Podcasts => [texts::no_podcasts(), texts::no_podcasts_hint()],
            Self::UploadedSongs | Self::UploadedAlbums | Self::UploadedArtists => {
                [texts::no_uploads(), texts::no_uploads_hint()]
            }
            Self::History if remembers_plays => [texts::no_history(), texts::no_history_hint()],
            Self::History => [texts::no_history(), texts::history_is_off_hint()],
        }
    }
}

impl PageView {
    pub(super) fn library_chips(&self, chosen: Part, cx: &Context<Self>) -> Vec<AnyElement> {
        let parts = Part::ALL.into_iter().enumerate();
        parts
            .map(|(number, part)| {
                let open = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    router::open(Route::Library(part), cx);
                };
                chip(("chip", number), part.label(), part == chosen, open, cx)
            })
            .collect()
    }

    pub(super) fn has_library_chips(&self, cx: &Context<Self>) -> bool {
        matches!(self.route, Route::Library(_)) && household::of(cx).active().is_some()
    }

    pub(super) fn own_title(&self, cx: &Context<Self>) -> SharedString {
        match self.route {
            Route::Liked => texts::liked_songs(),
            Route::Downloads => texts::downloads(),
            Route::SavedFromYouTube => texts::saved_from_youtube(),
            Route::Library(Part::History) if !self.has_library_chips(cx) => texts::part_history(),
            _ => texts::library(),
        }
    }

    pub(super) fn own_top(&mut self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(u(UNDER_SECTION))
            .child(
                div()
                    .h(u(PLAIN_HEADER))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(TextSize::Page)
                            .line_height(u(36.0))
                            .font_weight(FontWeight::BOLD)
                            .child(heading(self.own_title(cx))),
                    )
                    .children(self.new_playlist_button(cx)),
            )
            .when(self.has_library_chips(cx), |top| top.child(self.chips(cx)))
            .into_any_element()
    }

    pub(super) fn new_playlist_button(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let can_make =
            self.route == Route::Library(Part::Playlists) && household::of(cx).active().is_some();
        can_make.then(|| {
            Button::new("new-playlist", texts::new_playlist())
                .icon(Icon::Plus)
                .press(|event, window, cx| {
                    playlist_form::create(event.position(), Vec::new(), window, cx);
                })
                .into_any_element()
        })
    }

    pub(super) fn empty_library(&mut self, part: Part, cx: &mut Context<Self>) -> AnyElement {
        let settings = Desk::of(cx).preferences.read(cx).settings();
        let [title, hint] = part.when_empty(settings.may_record_plays());
        div()
            .size_full()
            .flex()
            .flex_col()
            .pt(Space::Wide)
            .px(Space::Wide)
            .child(self.own_top(cx))
            .child(message(part.picture(), title, hint, cx))
            .into_any_element()
    }

    pub(super) fn asks_for_account(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let is_library = matches!(self.route, Route::Library(_));
        let (picture, title, hint) = if is_library {
            let title = match household::of(cx).accounts() {
                [] => texts::library_needs_account(),
                _ => texts::library_needs_choice(),
            };
            (Icon::Library, title, texts::library_needs_account_hint())
        } else {
            let hint = texts::why_needs_account();
            (Icon::Account, texts::page_needs_account(), hint)
        };
        let liked = Button::new("liked", texts::liked_songs())
            .icon(Icon::Like)
            .press(|_, _, cx| router::open(Route::Liked, cx));
        let history = Button::new("history", texts::part_history())
            .icon(Icon::Past)
            .press(|_, _, cx| router::open(Route::Library(Part::History), cx));
        let buttons = div()
            .flex()
            .flex_wrap()
            .justify_center()
            .gap(Space::Near)
            .children(ways_to_sign_in(cx))
            .when(is_library, |buttons| buttons.child(liked).child(history));
        div()
            .size_full()
            .flex()
            .flex_col()
            .pt(Space::Wide)
            .px(Space::Wide)
            .when(is_library, |page| page.child(self.own_top(cx)))
            .child(message(picture, title, hint, cx).child(buttons))
            .into_any_element()
    }
}

fn ways_to_sign_in(cx: &App) -> Vec<Button> {
    let accounts = household::of(cx).accounts();
    if accounts.is_empty() {
        let sign_in = Button::new("sign-in", texts::sign_in())
            .icon(Icon::SignIn)
            .main()
            .press(|_, _, cx| router::open(Route::SignIn, cx));
        return vec![sign_in];
    }
    let choose = |(number, account): (usize, &Account)| {
        let id = account.id;
        let name = account.channel.name.clone();
        let button = Button::new(("use-account", number), texts::use_account(name));
        let button = button.icon(Icon::Account).press(move |_, _, cx| {
            household::with(cx, |household, cx| household.switch(Some(id), cx));
        });
        if number == 0 { button.main() } else { button }
    };
    accounts.iter().enumerate().map(choose).collect()
}

pub(super) fn plain_header(title: SharedString) -> Header {
    Header {
        title: title.into(),
        by: Vec::new(),
        notes: Vec::new(),
        description: None,
        cover: None,
        explicit: false,
        plays: None,
        radio: None,
        tie: None,
    }
}

pub(super) fn own_page(shelves: Vec<Shelf>) -> Page {
    Page {
        header: None,
        chips: Vec::new(),
        countries: Vec::new(),
        shelves,
        next: None,
        skipped: Vec::new(),
    }
}

pub(super) fn shelf_of(title: Option<String>, songs: Vec<Song>) -> Shelf {
    Shelf {
        title,
        more: None,
        items: songs.into_iter().map(Item::Song).collect(),
        next: None,
    }
}

/// One shelf for every day, the newest first. A song's mark says which play it stands for.
pub(super) fn days_of(plays: Vec<Play>, now: &ZonedDateTime) -> Vec<Shelf> {
    let mut days: Vec<(Date, Vec<Song>)> = Vec::new();
    for play in plays {
        let day = day_of(play.at, now.time_zone());
        let mut song = play.song;
        song.marks.history_entry = Some(play.id.to_string());
        match days.last_mut() {
            Some((known, songs)) if *known == day => songs.push(song),
            _ => days.push((day, vec![song])),
        }
    }
    let shelves = days.into_iter().map(|(day, songs)| {
        let title = title_of(day, now.date());
        shelf_of(Some(title), songs)
    });
    shelves.collect()
}

fn day_of(seconds: u64, zone: &TimeZone) -> Date {
    let seconds = i64::try_from(seconds).unwrap_or(i64::MAX);
    let at = Timestamp::from_second(seconds).unwrap_or(Timestamp::MAX);
    at.to_zoned_datetime(zone.clone()).date()
}

fn title_of(day: Date, today: Date) -> String {
    if day == today {
        texts::today().into()
    } else if today.yesterday().is_ok_and(|yesterday| yesterday == day) {
        texts::yesterday().into()
    } else {
        day.strftime("%A, %-d %B %Y").to_string()
    }
}

#[cfg(test)]
mod tests {
    use serenade_testkit::song;

    use super::*;

    #[test]
    fn plays_are_grouped_by_the_days_of_this_place() {
        let now: ZonedDateTime = "2026-12-28T00:30:00+01:00[Europe/Berlin]".parse().unwrap();
        let hours_ago = |id: u64, hours: i64| Play {
            id,
            song: song("aaaaaaaaaaa"),
            at: (now.timestamp().as_second() - hours * 3600) as u64,
        };
        let plays = vec![
            hours_ago(4, 0),
            hours_ago(3, 1),
            hours_ago(2, 2),
            hours_ago(1, 60),
        ];
        let days = days_of(plays, &now);
        let titles: Vec<_> = days.iter().map(|day| day.title.clone().unwrap()).collect();
        assert_eq!(titles, ["Today", "Yesterday", "Friday, 25 December 2026"]);
        let entries = |day: &Shelf| -> Vec<_> {
            let songs = day.items.iter().filter_map(|item| match item {
                Item::Song(song) => song.marks.history_entry.clone(),
                _ => None,
            });
            songs.collect()
        };
        assert_eq!(entries(&days[0]), ["4"]);
        assert_eq!(entries(&days[1]), ["3", "2"]);
    }
}
