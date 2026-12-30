use std::sync::Arc;

use gpui_kit::{
    AnyElement, App, ClickEvent, Context, FontWeight, Role, SharedString, TestSupportExt, div,
    prelude::*,
};
use serenade_core::catalogue::{Collection, Header, Item, Song};
use serenade_player::{Order, Pause, SongMark};
use serenade_store::{Pin, PinKind, SavedList};

use super::{
    PageView, State,
    content::{Content, Layout, Section},
    library::plain_header,
    plan::At,
};
use crate::{
    desk::Desk,
    downloads::{self, Downloads, about_time, is_unread},
    household, menus,
    notices::blocked,
    router::Route,
    texts,
    theme::Look,
    ui::{Button, EdgeExt, Icon, IconButton, Space, TextSize, icon, prose, tip, u},
};

const MARK: f32 = 13.0;

impl Content {
    fn of_downloads(downloads: &Downloads) -> Self {
        let lists = &downloads.view().lists;
        let cards = lists.iter().filter_map(|list| {
            let note = Some(downloads.progress(list).label().to_string());
            let about = downloads::about(list)?;
            Some(Item::Collection(Collection { note, ..about }))
        });
        let singles = |kind| {
            let lists = lists.iter().filter(move |list| list.pin.kind == kind);
            items(lists.flat_map(|list| &list.songs))
        };
        let missing = downloads.songs_missing();
        let sections = [
            (texts::downloaded_lists(), cards.collect()),
            (texts::part_songs(), singles(PinKind::Song)),
            (texts::filter_episodes(), singles(PinKind::Episode)),
            (texts::cannot_be_downloaded(), items(&missing)),
        ];
        let sections = sections.into_iter().enumerate();
        let sections = sections.filter(|(_, (_, items))| !items.is_empty());
        let sections = sections.map(|(number, (title, items))| Section {
            title: Some(title.into()),
            layout: match number {
                0 => Layout::Cards { is_wide: false },
                _ => Layout::Rows,
            },
            can_retry: number == 3,
            ..Section::untitled(items)
        });
        Self {
            header: Some(plain_header(texts::downloads())),
            sections: sections.collect(),
            ..Self::default()
        }
    }

    fn of_saved(list: &SavedList) -> Option<Self> {
        let about = downloads::about(list).filter(|_| !list.songs.is_empty())?;
        let artists = &list.songs[0].artists;
        let is_of_one = list.songs.iter().all(|song| song.artists == *artists);
        let is_album = list.pin.kind == PinKind::Album;
        let header = Header {
            by: match is_of_one && is_album {
                true => artists.clone(),
                false => Vec::new(),
            },
            notes: vec![texts::songs(list.songs.len()).into()],
            cover: about.cover,
            explicit: about.explicit,
            plays: about.plays,
            tie: about.tie,
            ..plain_header(about.title.into())
        };
        Some(Self {
            header: Some(header),
            sections: vec![Section::untitled(items(&list.songs))],
            ..Self::default()
        })
    }
}

fn items<'a>(songs: impl IntoIterator<Item = &'a Arc<Song>>) -> Vec<Item> {
    let songs = songs.into_iter();
    songs.map(|song| Item::Song(Song::clone(song))).collect()
}

impl PageView {
    pub(super) fn follow_downloads(&mut self, cx: &mut Context<Self>) {
        if self.route == Route::Downloads {
            self.show_downloads(cx);
        }
        cx.notify();
    }

    pub(super) fn show_downloads(&mut self, cx: &mut Context<Self>) {
        let mut content = Content::of_downloads(downloads::of(cx));
        let before = self.content().map_or(&[][..], |before| &before.sections);
        for section in &mut content.sections {
            let same = before.iter().find(|before| before.title == section.title);
            let sorted = same.and_then(|same| same.sorted.as_ref());
            section.sort(sorted.map(|sorted| sorted.sort));
        }
        if self.content() != Some(&content) {
            self.state = State::Ready(content.into());
            self.planned_for = None;
        }
    }

    pub(super) fn remove_download(&self, at: At, cx: &mut Context<Self>) {
        let pin = match self.item(at) {
            Some(Item::Song(song)) => Some(Pin::of_song(song)),
            Some(Item::Collection(about)) => Pin::of_list(about),
            _ => None,
        };
        if let Some(pin) = pin {
            cx.defer(move |cx| downloads::remove(&pin, cx));
        }
    }

    pub(super) fn has_saved_copy(&self, cx: &App) -> bool {
        let page = self.route.link();
        page.is_some_and(|page| downloads::of(cx).of_page(&page).is_some())
    }

    pub(super) fn saved_copy(&self, cx: &App) -> Option<Content> {
        let mut copy = Content::of_saved(downloads::of(cx).of_page(&self.route.link()?)?)?;
        if self.route == Route::Liked {
            copy.header = Some(plain_header(texts::liked_songs()));
        }
        Some(copy)
    }

    fn plays_only_downloads(&self) -> bool {
        self.is_offline || self.route == Route::Downloads
    }

    pub(super) fn plays_along(&self, song: &Song, cx: &App) -> bool {
        !self.plays_only_downloads() || downloads::of(cx).is_here(&song.id)
    }

    pub(super) fn progress_note(&self, cx: &App) -> Option<SharedString> {
        let downloads = downloads::of(cx);
        let progress = downloads.progress(downloads.of_page(&self.route.link()?)?);
        Some(match progress.all {
            0 => texts::mark_waiting(),
            _ if progress.is_done() => texts::downloaded(),
            all => texts::part_downloaded(all, progress.here),
        })
    }

    pub(super) fn download_button(&self, header: &Header, cx: &App) -> Option<AnyElement> {
        let about = header.as_collection(&self.route.link()?);
        let pin = Pin::of_list(&about)?;
        if pin.is_liked_songs() && household::of(cx).signed_in().is_none() {
            return None;
        }
        let told = texts::more_about(header.title.to_string());
        let button = match self.progress_note(cx) {
            Some(progress) => {
                let is_done = progress == texts::downloaded();
                let picture = if is_done {
                    Icon::Downloaded
                } else {
                    Icon::Download
                };
                IconButton::new("download", picture, progress)
                    .on(true)
                    .press(move |event: &ClickEvent, window, cx| {
                        let pin = pin.clone();
                        menus::show(
                            told.clone(),
                            event.position(),
                            window,
                            cx,
                            move |menu, _, _| {
                                let label = texts::remove_download();
                                menu.item(menus::entry(Icon::Clear, label, move |_, cx| {
                                    downloads::remove(&pin, cx);
                                }))
                            },
                        );
                    })
            }
            None => IconButton::new("download", Icon::Download, texts::download())
                .on(false)
                .press(move |_, _, cx| {
                    let save = Order::SaveList(about.clone());
                    downloads::download(save, about.title.clone(), cx);
                }),
        };
        Some(button.into_any_element())
    }

    pub(super) fn mark(&self, song: &Song, cx: &App) -> Option<AnyElement> {
        let downloads = downloads::of(cx);
        let look = Look::of(cx);
        let (accent, muted) = (look.accent, look.muted);
        let (picture, colour, label) = match downloads.mark(&song.id)? {
            SongMark::Here => (Icon::Downloaded, accent, texts::mark_here()),
            SongMark::Waiting if downloads.is_loading(&song.id) => {
                (Icon::Download, accent, texts::mark_loading())
            }
            SongMark::Waiting => (Icon::Waiting, muted, texts::mark_waiting()),
            SongMark::Missing(reason) => {
                let is_signed_in = household::of(cx).signed_in().is_some();
                (Icon::Problem, muted, blocked(reason, is_signed_in))
            }
        };
        let mark = div()
            .id("mark")
            .role(Role::Image)
            .aria_label(label.clone())
            .flex_none()
            .tooltip(tip(label))
            .child(icon(picture, MARK).text_color(colour));
        Some(mark.into_any_element())
    }

    pub(super) fn why_missing(&self, song: &Song, cx: &App) -> Option<SharedString> {
        if self.route != Route::Downloads {
            return None;
        }
        match downloads::of(cx).mark(&song.id)? {
            SongMark::Missing(reason) => {
                let is_signed_in = household::of(cx).signed_in().is_some();
                Some(blocked(reason, is_signed_in))
            }
            _ => None,
        }
    }

    pub(super) fn has_download_state(&self, cx: &App) -> bool {
        let view = downloads::of(cx).view();
        let is_busy = view.left > 0 || view.pause.is_some() || view.lists.iter().any(is_unread);
        self.route == Route::Downloads && is_busy
    }

    pub(super) fn download_state(&self, cx: &App) -> AnyElement {
        let view = downloads::of(cx).view();
        let left = texts::songs_left(view.left);
        let look = Look::of(cx);
        let (title, hint) = match view.pause {
            Some(pause) => (why_waiting(pause), left),
            None if view.left == 0 => (texts::reading_list(), texts::downloads_pace()),
            None => {
                let time = about_time(view.time_left).to_string();
                let title = texts::songs_left_for(left.to_string(), time);
                (title, texts::downloads_pace())
            }
        };
        let picture = match view.pause {
            Some(_) => icon(Icon::Waiting, 22.0).text_color(look.muted),
            None => icon(Icon::Download, 22.0).text_color(look.accent),
        };
        let button = view.pause.and_then(|pause| match pause {
            Pause::Metered => {
                let button = Button::new("download-anyway", texts::download_anyway());
                Some(button.press(|_, _, cx| {
                    Desk::change_settings(cx, |settings| settings.save_on_metered = true)
                }))
            }
            Pause::Offline | Pause::DiskFull | Pause::Trouble => {
                let button = Button::new("retry-downloads", texts::try_again());
                Some(button.press(|_, _, cx| downloads::order(Order::TryAgain, cx)))
            }
            Pause::SlowDown | Pause::BestQuality => None,
        });
        div()
            .id("download-state")
            .role(Role::Status)
            .aria_label(title.clone())
            .test_support()
            .h(u(STATE))
            .px(Space::Block)
            .flex()
            .items_center()
            .gap(Space::Part)
            .rounded(u(look.corners(10.0)))
            .bg(look.raised.opacity(0.5))
            .edged(look)
            .child(picture)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(title),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(TextSize::Note)
                            .text_color(look.muted)
                            .child(prose(hint)),
                    ),
            )
            .children(button)
            .into_any_element()
    }
}

pub(super) const STATE: f32 = 64.0;

fn why_waiting(pause: Pause) -> SharedString {
    match pause {
        Pause::Offline => texts::downloads_wait_offline(),
        Pause::Metered => texts::downloads_wait_metered(),
        Pause::SlowDown => texts::downloads_wait_slow_down(),
        Pause::BestQuality => texts::downloads_wait_quality(),
        Pause::DiskFull => texts::downloads_wait_disk(),
        Pause::Trouble => texts::downloads_wait_trouble(),
    }
}
