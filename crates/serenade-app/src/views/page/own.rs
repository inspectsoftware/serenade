use gpui_kit::{App, Context, Point, ScrollStrategy, SharedString, Window};
use serenade_core::{
    PlaylistId,
    catalogue::{Item, Song},
};
use serenade_innertube::PlaylistEdit;

use super::{
    PageView, State,
    content::{Content, Layout, Section},
    items::as_song,
    library::plain_header,
    plan::At,
};
use crate::{
    from_youtube,
    household::{self, owned, tell_failure},
    menus,
    router::{Part, Route},
    texts,
    ui::Icon,
};

/// What taking a row away means on this page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Removal {
    FromPlaylist,
    FromHistory,
    SavedVideo,
}

#[derive(Clone, Copy)]
pub(super) struct DraggedRow(pub At);

impl Removal {
    fn label(self) -> SharedString {
        match self {
            Self::FromPlaylist => texts::remove_from_playlist(),
            Self::FromHistory => texts::remove_from_history(),
            Self::SavedVideo => texts::remove_from_saved_videos(),
        }
    }
}

impl PageView {
    pub(super) fn own_list(&self, cx: &App) -> Option<PlaylistId> {
        household::of(cx).active()?;
        let header = self.content()?.header.as_ref()?;
        owned(header.tie.as_ref()).cloned()
    }

    pub(super) fn can_arrange(&self, at: At, cx: &App) -> bool {
        let section = self.content().and_then(|it| it.sections.get(at.section));
        section.is_some_and(|section| section.layout == Layout::Rows && section.sorted.is_none())
            && self.entry_at(at).is_some()
            && self.own_list(cx).is_some()
    }

    pub(super) fn removal(&self, at: At, cx: &App) -> Option<Removal> {
        let song = as_song(self.item(at)?)?;
        if self.route == Route::SavedFromYouTube {
            return Some(Removal::SavedVideo);
        }
        if self.route == Route::Library(Part::History) {
            song.marks.history_entry.as_ref()?;
            return Some(Removal::FromHistory);
        }
        song.marks.playlist_entry.as_ref()?;
        self.own_list(cx).map(|_| Removal::FromPlaylist)
    }

    pub(super) fn open_song_menu(
        &mut self,
        at: At,
        song: &Song,
        place: Point<gpui_kit::Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let removal = self.removal(at, cx);
        let page = cx.entity();
        let told = texts::more_about(song.title.clone());
        menus::show(told, place, window, cx, |menu, window, cx| {
            let menu = match removal {
                Some(removal) => {
                    let (id, marks) = (song.id.clone(), song.marks.clone());
                    let remove = move |_: &mut Window, cx: &mut App| {
                        page.update(cx, |page, cx| {
                            let now = page.item(at).and_then(as_song);
                            if now.is_some_and(|now| now.id == id && now.marks == marks) {
                                page.remove_row(at, cx);
                            }
                        });
                    };
                    menu.item(menus::entry(Icon::Close, removal.label(), remove))
                }
                None => menu,
            };
            self.with_hiding(menus::for_song(menu, song, window, cx), at)
        });
    }

    fn entry_at(&self, at: At) -> Option<&String> {
        as_song(self.item(at)?)?.marks.playlist_entry.as_ref()
    }

    pub(super) fn shift_row(&mut self, step: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.cursor.filter(|at| self.can_arrange(*at, cx)) else {
            return;
        };
        let gap = match step {
            ..0 => at.item.checked_sub(1),
            _ => Some(at.item + 2),
        };
        let Some(gap) = gap else {
            return;
        };
        self.move_row(at, gap, cx);
        window.focus(&self.cursor_focus, cx);
        if let (Some(at), Some(content)) = (self.cursor, self.content())
            && let Some(line) = self.plan.line_of(at, content)
        {
            self.scroll.scroll_to_item(line, ScrollStrategy::Nearest);
        }
    }

    /// Moves a row to the gap above the row with that number. What is not loaded yet stays
    /// behind everything that is.
    pub(super) fn move_row(&mut self, from: At, gap: usize, cx: &mut Context<Self>) {
        let Some(list) = self.own_list(cx).filter(|_| self.can_arrange(from, cx)) else {
            return;
        };
        let Some(section) = self.section_mut(from.section) else {
            return;
        };
        let last_gap = section.items.len() - usize::from(section.next.is_some());
        let gap = gap.min(last_gap);
        let place = gap - usize::from(gap > from.item);
        if place == from.item {
            return;
        }
        let item = section.items.remove(from.item);
        let entry = entry_of(&item);
        section.items.insert(place, item);
        let before = section.items.get(place + 1).and_then(entry_of);
        self.cursor = Some(At {
            item: place,
            ..from
        });
        self.planned_for = None;
        if let Some(entry) = entry {
            let edit = PlaylistEdit::Move { entry, before };
            household::with(cx, |household, cx| household.arrange(&list, edit, cx));
        }
        cx.notify();
    }

    pub(super) fn remove_row(&mut self, at: At, cx: &mut Context<Self>) {
        let Some(removal) = self.removal(at, cx) else {
            return;
        };
        let list = self.own_list(cx);
        let Some(section) = self.section_mut(at.section) else {
            return;
        };
        let Some(Item::Song(song)) = section.remove(at.item) else {
            return;
        };
        let is_used_up = section.items.is_empty() && section.next.is_none();
        let last = section.items.len().checked_sub(1);
        self.cursor = last.map(|last| At {
            item: at.item.min(last),
            ..at
        });
        if is_used_up && let State::Ready(content) = &mut self.state {
            content.sections.remove(at.section);
        }
        self.planned_for = None;
        match removal {
            Removal::SavedVideo => from_youtube::remove(&song.id, cx),
            Removal::FromHistory => self.forget_play(song, cx),
            Removal::FromPlaylist => {
                if let (Some(list), Some(entry)) = (list, song.marks.playlist_entry) {
                    let edit = PlaylistEdit::Remove {
                        song: song.id,
                        entry,
                    };
                    household::with(cx, |household, cx| household.arrange(&list, edit, cx));
                }
            }
        }
        cx.notify();
    }

    pub(super) fn show_saved_videos(&mut self, cx: &mut Context<Self>) {
        let songs = from_youtube::of(cx).songs().cloned();
        let songs: Vec<_> = songs.map(Item::Song).collect();
        let mut sections = Vec::new();
        if !songs.is_empty() {
            let mut section = Section::untitled(songs);
            let before = self.content().and_then(|content| content.sections.first());
            let sorted = before.and_then(|before| before.sorted.as_ref());
            section.sort(sorted.map(|sorted| sorted.sort));
            sections.push(section);
        }
        self.state = State::Ready(Box::new(Content {
            header: Some(plain_header(self.own_title(cx))),
            sections,
            ..Content::default()
        }));
        self.planned_for = None;
    }

    fn forget_play(&self, song: Song, cx: &mut Context<Self>) {
        let Some(entry) = song.marks.history_entry else {
            return;
        };
        let household = household::of(cx);
        let registry = household.registry.clone();
        if household.signed_in().is_some() {
            let answer = registry.forget_play(&entry);
            tell_failure(answer, texts::cannot_forget_play, cx);
        } else if let Ok(play) = entry.parse() {
            registry.forget_local_play(play);
        }
    }

    fn section_mut(&mut self, number: usize) -> Option<&mut Section> {
        match &mut self.state {
            State::Ready(content) => content.sections.get_mut(number),
            _ => None,
        }
    }
}

fn entry_of(item: &Item) -> Option<String> {
    as_song(item)?.marks.playlist_entry.clone()
}
