use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use gpui_kit::{App, Context, SharedString, Task};
use serenade_core::{
    PlaylistId, VideoId,
    catalogue::{Collection, CollectionKind, PageLink, Song},
};
use serenade_player::{Order, Pause, Saver, SavingView, SongMark};
use serenade_store::{Pin, PinKind, SavedList};
use tokio::sync::watch;

use crate::{
    desk::Desk,
    notices::Notice,
    router::{self, Route},
    texts,
};

const BYTES_IN_MB: u64 = 1024 * 1024;
const MB_IN_GB: u64 = 1024;
const MINUTES_SHOWN_ALONE: u64 = 90;

#[derive(Default)]
pub struct Downloads {
    saver: Option<Box<dyn Fn(Order)>>,
    unsent: Vec<Order>,
    view: SavingView,
    listening: Option<Task<()>>,
}

pub struct SaverLine {
    pub send: Box<dyn Fn(Order)>,
    pub view: watch::Receiver<SavingView>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub here: usize,
    pub all: usize,
}

impl SaverLine {
    pub fn to(saver: &Saver) -> Self {
        Self {
            send: Box::new(saver.sender()),
            view: saver.view(),
        }
    }
}

impl Progress {
    pub fn is_done(self) -> bool {
        self.all > 0 && self.here == self.all
    }

    pub fn label(self) -> SharedString {
        match self {
            Self { all: 0, .. } => texts::reading_list(),
            it if it.is_done() => texts::songs(it.all),
            Self { here, all } => texts::part_of_songs(all, here),
        }
    }
}

pub fn of(cx: &App) -> &Downloads {
    Desk::of(cx).downloads.read(cx)
}

pub fn order(order: Order, cx: &mut App) {
    let downloads = Desk::of(cx).downloads.clone();
    downloads.update(cx, |downloads, _| downloads.send(order));
}

pub fn download(what: Order, title: String, cx: &mut App) {
    order(what, cx);
    Notice::news(texts::will_be_downloaded(title))
        .leading(texts::show_downloads(), |_, cx| {
            router::open(Route::Downloads, cx);
        })
        .show(cx);
}

pub fn remove(pin: &Pin, cx: &mut App) {
    let Some(list) = of(cx).view.list(pin).cloned() else {
        return;
    };
    let title = title_of(&list);
    let again = match about(&list) {
        Some(about) => Some(Order::SaveList(about)),
        None => list.songs.first().cloned().map(Order::SaveSong),
    };
    order(Order::Remove(vec![pin.clone()]), cx);
    let notice = Notice::news(texts::download_removed(title));
    match again {
        Some(again) => notice.button(texts::undo(), move |_, cx| order(again.clone(), cx)),
        None => notice,
    }
    .show(cx);
}

impl Downloads {
    pub fn connect(&mut self, line: SaverLine, cx: &mut Context<Self>) {
        let SaverLine { send, mut view } = line;
        for order in self.unsent.drain(..) {
            send(order);
        }
        self.saver = Some(send);
        let first = view.borrow_and_update().clone();
        self.show(first, cx);
        self.listening = Some(cx.spawn(async move |downloads, cx| {
            while view.changed().await.is_ok() {
                let now = view.borrow_and_update().clone();
                let shown = downloads.update(cx, |downloads, cx| downloads.show(now, cx));
                if shown.is_err() {
                    return;
                }
            }
        }));
    }

    pub fn send(&mut self, order: Order) {
        match &self.saver {
            Some(send) => send(order),
            None => self.unsent.push(order),
        }
    }

    fn show(&mut self, view: SavingView, cx: &mut Context<Self>) {
        let is_newly_full =
            view.pause == Some(Pause::DiskFull) && self.view.pause != Some(Pause::DiskFull);
        self.view = view;
        cx.notify();
        if is_newly_full {
            cx.defer(|cx| Notice::problem(texts::downloads_wait_disk()).show(cx));
        }
    }

    pub fn view(&self) -> &SavingView {
        &self.view
    }

    pub fn is_empty(&self) -> bool {
        self.view.lists.is_empty()
    }

    pub fn has(&self, pin: &Pin) -> bool {
        self.view.list(pin).is_some()
    }

    pub fn mark(&self, song: &VideoId) -> Option<SongMark> {
        self.view.mark(song)
    }

    pub fn is_here(&self, song: &VideoId) -> bool {
        self.mark(song) == Some(SongMark::Here)
    }

    pub fn is_loading(&self, song: &VideoId) -> bool {
        let loading = self.view.loading.as_ref();
        loading.is_some_and(|(loading, _)| loading == song)
    }

    pub fn progress(&self, list: &SavedList) -> Progress {
        let songs: HashSet<_> = list.songs.iter().map(|song| &song.id).collect();
        Progress {
            all: songs.len(),
            here: songs.into_iter().filter(|song| self.is_here(song)).count(),
        }
    }

    pub fn of_page(&self, page: &PageLink) -> Option<&SavedList> {
        let mut lists = self.view.lists.iter();
        lists.find(|list| list.pin.page().is_some_and(|own| own.id == page.id))
    }

    pub fn of_account(&self, channel: &str) -> Vec<Pin> {
        let lists = self.view.lists.iter();
        let own = lists.filter(|list| list.pin.account.as_deref() == Some(channel));
        own.map(|list| list.pin.clone()).collect()
    }

    pub fn songs_of(&self, list: &PlaylistId) -> Vec<Song> {
        let is_it = |saved: &&SavedList| {
            let plays = saved.about.as_ref().and_then(|about| about.plays.as_ref());
            plays == Some(list)
                || (saved.pin.kind == PinKind::Playlist && saved.pin.id == list.as_str())
        };
        let saved = self.view.lists.iter().find(is_it);
        let songs = saved.into_iter().flat_map(|saved| &saved.songs);
        songs
            .filter(|song| self.is_here(&song.id))
            .map(|song| Song::clone(song))
            .collect()
    }

    pub fn songs_here(&self) -> Vec<Arc<Song>> {
        let mut known = HashSet::new();
        self.all_songs()
            .filter(|song| self.is_here(&song.id) && known.insert(song.id.clone()))
            .cloned()
            .collect()
    }

    pub fn songs_missing(&self) -> Vec<Arc<Song>> {
        let mut known = HashSet::new();
        let is_missing = |song: &VideoId| matches!(self.mark(song), Some(SongMark::Missing(_)));
        self.all_songs()
            .filter(|song| is_missing(&song.id) && known.insert(song.id.clone()))
            .cloned()
            .collect()
    }

    fn all_songs(&self) -> impl Iterator<Item = &Arc<Song>> {
        self.view.lists.iter().flat_map(|list| &list.songs)
    }

    pub fn size(&self) -> SharedString {
        let here = self.view.marks.values();
        let count = here.filter(|mark| **mark == SongMark::Here).count();
        let songs = texts::songs(count).to_string();
        texts::songs_and_size(size_label(self.view.bytes).to_string(), songs)
    }
}

pub fn about(list: &SavedList) -> Option<Collection> {
    if let Some(about) = &list.about {
        return Some(about.clone());
    }
    let (kind, title) = match list.pin.kind {
        PinKind::Album => (CollectionKind::Album, texts::kind_album()),
        PinKind::Playlist => (CollectionKind::Playlist, texts::kind_playlist()),
        PinKind::Song | PinKind::Episode => return None,
    };
    Some(Collection {
        kind,
        link: list.pin.page()?,
        title: title.into(),
        note: None,
        cover: list.songs.first().and_then(|song| song.cover.clone()),
        explicit: false,
        plays: None,
        tie: None,
    })
}

pub fn is_unread(list: &SavedList) -> bool {
    list.songs.is_empty() && list.checked_at == UNIX_EPOCH
}

fn title_of(list: &SavedList) -> String {
    let of_song = || list.songs.first().map(|song| song.title.clone());
    let about = about(list).map(|about| about.title);
    about.or_else(of_song).unwrap_or_default()
}

pub fn size_label(bytes: u64) -> SharedString {
    let mb = bytes.div_ceil(BYTES_IN_MB);
    if mb < MB_IN_GB {
        return texts::megabytes(mb);
    }
    let tenths = mb * 10 / MB_IN_GB;
    texts::gigabytes(format!("{}.{}", tenths / 10, tenths % 10))
}

pub fn about_time(time: Duration) -> SharedString {
    let minutes = time.as_secs().div_ceil(60).max(1);
    if minutes < MINUTES_SHOWN_ALONE {
        return texts::about_minutes(minutes);
    }
    let halves = (minutes + 15) / 30;
    let half = if halves % 2 == 1 { "½" } else { "" };
    texts::about_hours(format!("{}{half}", halves / 2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_round_and_sizes_short() {
        let time = |minutes| about_time(Duration::from_mins(minutes));
        assert_eq!(time(0), "about one minute");
        assert_eq!(time(33), "about 33 minutes");
        assert_eq!(time(100), "about 1½ hours");
        assert_eq!(time(333), "about 5½ hours");
        assert_eq!(time(350), "about 6 hours");
        assert_eq!(size_label(0), "0 MB");
        assert_eq!(size_label(1), "1 MB");
        assert_eq!(size_label(1023 * BYTES_IN_MB), "1023 MB");
        assert_eq!(size_label(1536 * BYTES_IN_MB), "1.5 GB");
    }
}
