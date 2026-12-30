use gpui_kit::{AnyElement, App, SharedString, div, prelude::*};
use serenade_core::catalogue::{PageLink, Song};

use crate::{
    router::{self, Route},
    ui::{link_text, prose},
};

/// The title of a song, which leads to its album if the song has one.
pub fn title_link(id: &'static str, song: &Song, cx: &App) -> AnyElement {
    let title: SharedString = song.title.clone().into();
    let album = song.album.as_ref().and_then(|album| album.page.clone());
    let Some(album) = album else {
        return div().truncate().child(prose(title)).into_any_element();
    };
    let open = move |_: &_, _: &mut _, cx: &mut App| {
        let link = PageLink {
            id: album.clone(),
            params: None,
        };
        router::open(Route::from(link), cx);
    };
    link_text(id, title, open, cx)
}
