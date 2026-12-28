use std::{
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use serenade_core::{
    VideoId,
    account::Marks,
    catalogue::{Song, SongKind},
    provider::Reason,
};
use serenade_store::{Pin, PinKind, SavedList, Store};

fn song(id: &str) -> Song {
    Song {
        id: VideoId::parse(id).unwrap(),
        title: format!("Song {id}"),
        artists: Vec::new(),
        album: None,
        duration: Some(Duration::from_secs(61)),
        cover: None,
        kind: SongKind::Song,
        explicit: false,
        playable: true,
        note: None,
        counterpart: None,
        marks: Marks::default(),
    }
}

fn list(id: &str, songs: &[&str]) -> SavedList {
    SavedList {
        pin: Pin {
            kind: PinKind::Playlist,
            id: id.to_owned(),
            account: None,
        },
        about: None,
        songs: songs.iter().map(|id| Arc::new(song(id))).collect(),
        hidden: songs.len(),
        checked_at: UNIX_EPOCH + Duration::from_secs(5),
    }
}

#[tokio::test]
async fn saved_lists_keep_their_order_and_leave_one_by_one() {
    let folder = tempfile::tempdir().unwrap();
    let (store, _) = Store::open(&folder.path().join("serenade.db")).unwrap();
    let (one, two) = ("aaaaaaaaaaa", "bbbbbbbbbbb");
    let lists = [
        list("first", &[two, one, two]),
        list("empty", &[]),
        list("second", &[one]),
    ];
    for list in &lists {
        store.keep_saved(list.clone());
    }
    assert_eq!(store.saved().await.unwrap().lists, lists);
    store.save_queue(Default::default());

    let changed = list("first", &[one]);
    store.keep_saved(changed.clone());
    store.forget_saved(vec![lists[1].pin.clone()]);
    let left = store.saved().await.unwrap().lists;
    assert_eq!(left, [changed, lists[2].clone()]);
}

#[tokio::test]
async fn a_song_that_cannot_be_saved_is_remembered_until_it_may_be_tried() {
    let folder = tempfile::tempdir().unwrap();
    let (store, _) = Store::open(&folder.path().join("serenade.db")).unwrap();
    let gone = Arc::new(song("aaaaaaaaaaa"));
    store.cannot_save(gone.clone(), Reason::Gone);
    store.save_queue(Default::default());
    let record = store.saved().await.unwrap();
    assert_eq!(record.unsavable, [(gone.id.clone(), Reason::Gone)]);
    store.may_save_again(vec![gone.id.clone()]);
    assert!(store.saved().await.unwrap().unsavable.is_empty());
}
