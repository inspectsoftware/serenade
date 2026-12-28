use std::{
    sync::{Arc, atomic::Ordering::Relaxed},
    time::{Duration, UNIX_EPOCH},
};

use gpui_kit::{TestAppContext, test::TestWindowExt};
use serenade_core::{
    PlaylistId,
    catalogue::{Collection, CollectionKind, Named, Song},
    provider::Reason,
};
use serenade_player::{Command, Order, Pause, SavingView, SongMark};
use serenade_store::{Pin, SavedList};
use serenade_testkit::song;

use super::{ALBUM, Stand, clerk::Asked, first_song, page_link};
use crate::{
    desk::Desk,
    menus,
    playing::How,
    router::{self, Route},
};

const IDS: [&str; 4] = ["aaaaaaaaaaa", "bbbbbbbbbbb", "ccccccccccc", "ddddddddddd"];
const ALBUM_LIST: &str = "OLAK5uy_album";

fn album() -> Collection {
    Collection {
        kind: CollectionKind::Album,
        link: page_link(ALBUM),
        title: "Waves".to_owned(),
        note: None,
        cover: None,
        explicit: false,
        plays: PlaylistId::parse(ALBUM_LIST),
        tie: None,
    }
}

fn saved(about: Option<Collection>, ids: &[&str]) -> SavedList {
    let songs: Vec<_> = ids.iter().map(|id| Arc::new(song(id))).collect();
    let pin = match &about {
        Some(about) => Pin::of_list(about).unwrap(),
        None => Pin::of_song(&songs[0]),
    };
    SavedList {
        pin,
        about,
        songs,
        hidden: 0,
        checked_at: UNIX_EPOCH + Duration::from_hours(1),
    }
}

fn some_downloads() -> SavingView {
    let marks = [
        SongMark::Here,
        SongMark::Waiting,
        SongMark::Missing(Reason::Age),
        SongMark::Here,
    ];
    let marks = IDS.iter().zip(marks);
    SavingView {
        lists: Arc::new(vec![
            saved(Some(album()), &IDS[..3]),
            saved(None, &IDS[3..]),
        ]),
        marks: Arc::new(marks.map(|(id, mark)| (song(id).id, mark)).collect()),
        loading: None,
        left: 1,
        time_left: Duration::from_secs(20),
        pause: None,
        bytes: 9 << 20,
    }
}

impl Stand {
    fn show_downloads(&self, view: SavingView, cx: &mut TestAppContext) {
        self.saver.send_replace(view);
        cx.run_until_parked();
    }

    fn label_of(&self, id: &'static str, cx: &mut TestAppContext) -> Option<String> {
        self.act(cx, |window, _| {
            window.try_find(id)?.label().map(str::to_owned)
        })
    }

    fn played(&self) -> Vec<Vec<Song>> {
        let sent = self.sent().into_iter();
        let played = sent.filter_map(|command| match command {
            Command::PlaySongs { songs, .. } => Some(songs),
            _ => None,
        });
        played.collect()
    }
}

fn go_offline(stand: &Stand) {
    stand.catalogue.is_offline.store(true, Relaxed);
}

#[gpui_kit::test]
async fn an_album_is_downloaded_and_removed_on_its_page(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.open(Route::Page(page_link(ALBUM)), cx).await;
    stand.orders();
    stand.act(cx, |window, cx| window.click("download", cx));
    let orders = stand.orders();
    assert!(
        matches!(&orders[..], [Order::SaveList(about)] if about.link == page_link(ALBUM)),
        "{orders:?}"
    );
    stand.show_downloads(some_downloads(), cx);
    let label = stand.label_of("download", cx);
    assert_eq!(label.as_deref(), Some("1 of 3 downloaded"));
    stand.act(cx, |window, cx| window.click("download", cx));
    stand.press(&["down", "enter"], cx);
    let pin = Pin::of_list(&album()).unwrap();
    assert_eq!(stand.orders(), [Order::Remove(vec![pin])]);
    stand.act(cx, |window, cx| window.click("notice-button", cx));
    assert_eq!(stand.orders(), [Order::SaveList(album())]);
}

#[gpui_kit::test]
async fn a_downloaded_album_opens_and_plays_without_internet(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.show_downloads(some_downloads(), cx);
    go_offline(&stand);
    stand.open(Route::Page(page_link(ALBUM)), cx).await;
    let notice = stand.act(cx, |window, _| window.try_find("notice").is_some());
    assert!(!notice, "a downloaded page needs no excuse");
    stand.act(cx, |window, cx| window.click("play", cx));
    let here = [vec![song(IDS[0])]];
    assert_eq!(stand.played(), here);
    stand.act(cx, |window, cx| window.click("row-0-0", cx));
    assert_eq!(stand.played(), here);

    let list = PlaylistId::parse(ALBUM_LIST).unwrap();
    let origin = Named {
        name: "Waves".to_owned(),
        page: None,
    };
    cx.update(|cx| menus::play_list(&list, origin, How::InOrder, cx));
    cx.run_until_parked();
    assert_eq!(stand.played(), here);

    stand.catalogue.is_offline.store(false, Relaxed);
    stand.open(Route::Home, cx).await;
    stand.open(Route::Page(page_link(ALBUM)), cx).await;
    cx.run_until_parked();
    stand.act(cx, |window, cx| window.click("play", cx));
    assert!(stand.played()[0].len() > 3, "the whole album plays again");
}

#[gpui_kit::test]
async fn a_start_without_internet_offers_the_downloads(cx: &mut TestAppContext) {
    let stand = Stand::with([1200.0, 800.0], false, cx).await;
    go_offline(&stand);
    stand.act(cx, |window, cx| window.click("welcome-done", cx));
    stand.see("retry", cx).await;
    let offers = |cx: &mut TestAppContext| {
        stand.act(cx, |window, _| window.try_find("show-downloads").is_some())
    };
    assert!(!offers(cx));
    stand.show_downloads(some_downloads(), cx);
    assert!(offers(cx));
    stand.act(cx, |window, cx| window.click("show-downloads", cx));
    let route = cx.update(|cx| Desk::of(cx).router.read(cx).route().cloned());
    assert_eq!(route, Some(Route::Downloads));
    stand.act(cx, |window, cx| window.click("play", cx));
    assert_eq!(stand.played(), [vec![song(IDS[0]), song(IDS[3])]]);
}

#[gpui_kit::test]
async fn the_downloads_page_names_what_is_missing_and_why(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.show_downloads(some_downloads(), cx);
    stand.open(Route::Downloads, cx).await;
    stand.orders();
    stand.act(cx, |window, _| {
        assert!(window.find("card-0-0").label().unwrap().contains("1 of 3"));
        window.find("row-1-0");
        window.find("row-2-0");
    });
    let state = stand.label_of("download-state", cx).unwrap();
    assert_eq!(state, "One song left, about one minute");
    stand.act(cx, |window, cx| window.click("retry-missing", cx));
    assert_eq!(stand.orders(), [Order::TryAgain]);

    stand.act(cx, |window, cx| window.click("row-1-0", cx));
    stand.press(&["delete"], cx);
    let single = Pin::of_song(&song(IDS[3]));
    assert_eq!(stand.orders(), [Order::Remove(vec![single])]);

    stand.show_downloads(SavingView::default(), cx);
    let has_state = stand.label_of("download-state", cx).is_some();
    assert!(!has_state);
    let left = stand.act(cx, |window, _| window.try_find("row-1-0").is_some());
    assert!(!left);
}

#[gpui_kit::test]
async fn downloads_that_wait_say_why_and_what_helps(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.open(Route::Downloads, cx).await;
    let mut texts = Vec::new();
    for (pause, button) in [
        (Pause::Offline, Some("retry-downloads")),
        (Pause::Metered, Some("download-anyway")),
        (Pause::SlowDown, None),
        (Pause::BestQuality, None),
        (Pause::DiskFull, Some("retry-downloads")),
        (Pause::Trouble, Some("retry-downloads")),
    ] {
        let view = SavingView {
            pause: Some(pause),
            ..some_downloads()
        };
        stand.show_downloads(view, cx);
        texts.push(stand.label_of("download-state", cx).unwrap());
        for name in ["retry-downloads", "download-anyway"] {
            let is_there = stand.act(cx, |window, _| window.try_find(name).is_some());
            assert_eq!(is_there, button == Some(name), "{pause:?}: {name}");
        }
        let has_notice = stand.act(cx, |window, _| window.try_find("notice").is_some());
        if pause == Pause::DiskFull {
            assert!(has_notice, "a full disk is told on every page");
        }
    }
    texts.dedup();
    assert_eq!(texts.len(), 6);
    let metered = SavingView {
        pause: Some(Pause::Metered),
        ..some_downloads()
    };
    stand.show_downloads(metered, cx);
    stand.orders();
    stand.act(cx, |window, cx| window.click("download-anyway", cx));
    let orders = stand.orders();
    assert!(
        matches!(&orders[..], [Order::UseSettings(settings)] if settings.save_on_metered),
        "{orders:?}"
    );
}

#[gpui_kit::test]
async fn an_account_leaves_with_its_downloads_or_without(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    let mut own = saved(Some(album()), &IDS[..1]);
    own.pin.account = Some("key-1".to_owned());
    let pin = own.pin.clone();
    let view = SavingView {
        lists: Arc::new(vec![own, saved(None, &IDS[3..])]),
        ..some_downloads()
    };
    stand.show_downloads(view, cx);
    for (keys, orders) in [
        (vec!["down", "enter"], vec![]),
        (
            vec!["down", "down", "enter"],
            vec![Order::Remove(vec![pin])],
        ),
    ] {
        stand.clerk.sign_in_someone();
        cx.run_until_parked();
        stand.open(Route::Settings, cx).await;
        stand.orders();
        stand.clerk.asked();
        stand.act(cx, |window, cx| {
            window.click(("remove-account", 1usize), cx)
        });
        stand.press(&keys, cx);
        assert!(matches!(stand.clerk.asked()[..], [Asked::Remove(_)]));
        let mut sent = stand.orders();
        sent.retain(|order| *order != Order::ChangeListener);
        assert_eq!(sent, orders);
    }
}

#[gpui_kit::test]
async fn a_song_from_a_search_plays_alone_without_internet(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.show_downloads(some_downloads(), cx);
    stand.open(Route::Downloads, cx).await;
    stand.act(cx, |window, cx| window.click("row-2-0", cx));
    let sent = stand.sent();
    let first = sent.iter().find_map(first_song).unwrap();
    assert_eq!(first.id, song(IDS[2]).id, "a missing song may still play");
    cx.update(|cx| router::open(Route::Home, cx));
}
