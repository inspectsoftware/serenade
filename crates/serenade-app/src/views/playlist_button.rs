use gpui_kit::ElementId;
use serenade_core::catalogue::Song;

use crate::{
    menus, texts,
    ui::{Icon, IconButton},
};

pub fn playlist_button(id: impl Into<ElementId>, song: &Song) -> IconButton {
    let told = texts::add_it_to_playlist(song.title.clone());
    let song = song.clone();
    IconButton::new(id, Icon::Playlist, texts::add_to_playlist())
        .told_as(told)
        .press(move |event, window, cx| menus::for_adding(&song, event.position(), window, cx))
}
