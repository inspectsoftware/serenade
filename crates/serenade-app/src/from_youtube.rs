use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use gpui_kit::{App, Context, SharedString, Task};
use serenade_core::{VideoId, catalogue::Song};
use serenade_store::SavedVideo;

use crate::{
    desk::Desk,
    notices::Notice,
    registry::Registry,
    router::{self, Route},
    texts,
};

/// Videos that are kept on this PC because no playlist of YouTube Music can hold them.
pub struct FromYouTube {
    registry: Arc<dyn Registry>,
    videos: Vec<SavedVideo>,
    _loading: Task<()>,
}

pub fn of(cx: &App) -> &FromYouTube {
    Desk::of(cx).from_youtube.read(cx)
}

pub fn save(song: &Song, cx: &mut App) {
    keep(song, texts::saved_here(song.title.clone()), cx);
}

/// For a video that the listener wanted in a playlist of YouTube Music.
pub fn save_instead(song: &Song, cx: &mut App) {
    keep(song, texts::saved_here_instead(song.title.clone()), cx);
}

fn keep(song: &Song, news: SharedString, cx: &mut App) {
    if Desk::of(cx).preferences.read(cx).settings().is_private {
        Notice::problem(texts::private_saves_nothing()).show(cx);
        return;
    }
    let videos = Desk::of(cx).from_youtube.clone();
    videos.update(cx, |videos, cx| videos.save(song, cx));
    Notice::news(news)
        .leading(texts::open_page(), |_, cx| {
            router::open(Route::SavedFromYouTube, cx);
        })
        .show(cx);
}

pub fn remove(video: &VideoId, cx: &mut App) {
    let videos = Desk::of(cx).from_youtube.clone();
    let Some(removed) = videos.update(cx, |videos, cx| videos.remove(video, cx)) else {
        return;
    };
    Notice::news(texts::not_saved_any_more(removed.song.title.clone()))
        .button(texts::undo(), move |_, cx| {
            let video = removed.clone();
            videos.update(cx, |videos, cx| videos.put(video, cx));
        })
        .show(cx);
}

impl FromYouTube {
    pub fn new(registry: Arc<dyn Registry>, cx: &mut Context<Self>) -> Self {
        let known = registry.saved_from_youtube();
        let loading = cx.spawn(async move |videos, cx| {
            let known = known.await.unwrap_or_default();
            let _ = videos.update(cx, |videos, cx| {
                let known = known.into_iter();
                let known = known.filter(|known| !videos.has(&known.song.id));
                let known: Vec<_> = known.collect();
                videos.videos.extend(known);
                cx.notify();
            });
        });
        Self {
            registry,
            videos: Vec::new(),
            _loading: loading,
        }
    }

    pub fn songs(&self) -> impl ExactSizeIterator<Item = &Song> {
        self.videos.iter().map(|video| &video.song)
    }

    fn has(&self, video: &VideoId) -> bool {
        self.songs().any(|song| song.id == *video)
    }

    fn save(&mut self, song: &Song, cx: &mut Context<Self>) {
        let newest = self.videos.first().map_or(0, |video| video.at);
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.map_or(0, |now| now.as_secs());
        let video = SavedVideo {
            song: song.clone(),
            at: now.max(newest + 1),
        };
        self.put(video, cx);
    }

    fn put(&mut self, video: SavedVideo, cx: &mut Context<Self>) {
        self.videos.retain(|known| known.song.id != video.song.id);
        let place = self.videos.partition_point(|known| known.at > video.at);
        self.videos.insert(place, video.clone());
        self.registry.save_from_youtube(video);
        cx.notify();
    }

    fn remove(&mut self, video: &VideoId, cx: &mut Context<Self>) -> Option<SavedVideo> {
        let place = self.videos.iter().position(|it| it.song.id == *video)?;
        self.registry.forget_from_youtube(video);
        cx.notify();
        Some(self.videos.remove(place))
    }
}
