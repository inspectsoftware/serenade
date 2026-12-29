use std::sync::Arc;

use gpui_kit::{Context, Entity, Task};
use serenade_core::catalogue::Cover;

use crate::{covers::Covers, playing::Playing};

const PIXELS: u32 = 300;

/// The cover of the song that plays as a small PNG file, for others than this app's window.
pub struct PlayingCover {
    covers: Entity<Covers>,
    of: Option<Cover>,
    file: Option<Arc<Vec<u8>>>,
    loading: Option<Task<()>>,
}

impl PlayingCover {
    pub fn new(playing: &Entity<Playing>, covers: Entity<Covers>, cx: &mut Context<Self>) -> Self {
        cx.observe(playing, |cover, playing, cx| {
            let song = playing.read(cx).song().cloned();
            cover.follow(song.and_then(|song| song.cover.clone()), cx);
        })
        .detach();
        Self {
            covers,
            of: None,
            file: None,
            loading: None,
        }
    }

    /// Nothing until it is loaded.
    pub fn file(&self, cover: Option<&Cover>) -> Option<Arc<Vec<u8>>> {
        self.file.clone().filter(|_| self.of.as_ref() == cover)
    }

    fn follow(&mut self, cover: Option<Cover>, cx: &mut Context<Self>) {
        if self.of == cover {
            return;
        }
        self.file = None;
        self.loading = cover.as_ref().map(|cover| {
            let file = self.covers.read(cx).file(cover, PIXELS, cx);
            cx.spawn(async move |cover, cx| {
                let file = file.await;
                let _ = cover.update(cx, |cover, cx| {
                    cover.file = file.map(Arc::new);
                    cx.notify();
                });
            })
        });
        self.of = cover;
        cx.notify();
    }
}
