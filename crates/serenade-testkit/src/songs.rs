use serenade_core::{
    VideoId,
    account::Marks,
    catalogue::{Song, SongKind},
};

pub fn song(id: &str) -> Song {
    Song {
        id: VideoId::parse(id).expect("a test id has eleven characters"),
        title: format!("Song {id}"),
        artists: Vec::new(),
        album: None,
        duration: None,
        cover: None,
        kind: SongKind::Song,
        explicit: false,
        playable: true,
        note: None,
        counterpart: None,
        marks: Marks::default(),
    }
}
