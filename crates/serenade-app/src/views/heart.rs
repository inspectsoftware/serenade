use gpui_kit::{App, ElementId};
use serenade_core::{account::Opinion, catalogue::Song};

use crate::{
    household, texts,
    ui::{Icon, IconButton},
};

pub fn heart(id: impl Into<ElementId>, song: &Song, cx: &App) -> (IconButton, bool) {
    let is_liked = household::of(cx).opinion(&song.id) == Opinion::Liked;
    let picture = if is_liked { Icon::Liked } else { Icon::Like };
    let song = song.clone();
    let button = IconButton::new(id, picture, texts::like())
        .told_as(texts::like_it(song.title.clone()))
        .on(is_liked)
        .press(move |_, _, cx| {
            household::with(cx, |household, cx| household.toggle_like(&song, cx));
        });
    (button, is_liked)
}
