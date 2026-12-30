use std::sync::atomic::Ordering::Relaxed;

use gpui_kit::{TestAppContext, test::TestWindowExt};
use serenade_core::{
    PlaylistId, VideoId,
    account::{AccountId, Opinion, Tie, Visibility, Wish},
    catalogue::{Collection, CollectionKind, Header, Item, Page, Shelf},
};
use serenade_innertube::{
    NewPlaylist, PlaylistEdit, SolverState,
    request::catalogue::{HISTORY, OWN_PLAYLISTS},
};
use serenade_player::Command;
use serenade_store::Play;
use serenade_testkit::song;

use super::{
    ALBUM, Stand,
    clerk::{Asked, NEW_LIST},
    first_song, page_link,
};
use crate::{
    desk::Desk,
    registry::SignInEnd,
    router::{LIKED, Part, Route},
};

pub(super) const OWN_LIST: &str = "PLmine";
const IDS: [&str; 4] = ["aaaaaaaaaaa", "bbbbbbbbbbb", "ccccccccccc", "ddddddddddd"];

pub(super) fn list(id: &str) -> PlaylistId {
    PlaylistId::parse(id).unwrap()
}

fn video(id: &str) -> VideoId {
    VideoId::parse(id).unwrap()
}

fn own_tie(id: &str) -> Tie {
    Tie::Owning {
        list: list(id),
        visibility: Some(Visibility::Private),
    }
}

pub(super) fn page_of(header: Option<Header>, items: Vec<Item>) -> Page {
    Page {
        header,
        chips: Vec::new(),
        countries: Vec::new(),
        shelves: vec![Shelf {
            title: None,
            more: None,
            items,
            next: None,
        }],
        next: None,
        skipped: Vec::new(),
    }
}

pub(super) fn own_playlists() -> Page {
    let playlist = Collection {
        kind: CollectionKind::Playlist,
        link: page_link(&format!("VL{OWN_LIST}")),
        title: "Evenings".to_owned(),
        note: None,
        cover: None,
        explicit: false,
        plays: Some(list(OWN_LIST)),
        tie: Some(own_tie(OWN_LIST)),
    };
    let liked = Collection {
        link: page_link(LIKED),
        title: "Liked Music".to_owned(),
        tie: None,
        ..playlist.clone()
    };
    page_of(
        None,
        vec![Item::Collection(liked), Item::Collection(playlist)],
    )
}

fn own_playlist() -> Page {
    let songs = IDS.into_iter().map(|id| {
        let mut song = song(id);
        song.marks.playlist_entry = Some(format!("entry-{id}"));
        Item::Song(song)
    });
    let header = Header {
        title: "Evenings".to_owned(),
        by: Vec::new(),
        notes: Vec::new(),
        description: Some("Slow songs".to_owned()),
        cover: "https://lh3.googleusercontent.com/abc=w60-h60"
            .parse()
            .ok()
            .map(serenade_core::catalogue::Cover::new),
        explicit: false,
        plays: Some(list(OWN_LIST)),
        radio: None,
        tie: Some(own_tie(OWN_LIST)),
    };
    page_of(Some(header), songs.collect())
}

fn own_route() -> Route {
    Route::Page(page_link(&format!("VL{OWN_LIST}")))
}

pub(super) async fn signed_in(cx: &mut TestAppContext) -> Stand {
    signed_in_with(own_playlists(), cx).await
}

pub(super) async fn signed_in_with(playlists: Page, cx: &mut TestAppContext) -> Stand {
    let stand = Stand::new(cx).await;
    {
        let mut pages = stand.catalogue.pages.lock().unwrap();
        pages.insert(OWN_PLAYLISTS.to_owned(), playlists);
        pages.insert(format!("VL{OWN_LIST}"), own_playlist());
    }
    stand.clerk.sign_in_someone();
    cx.run_until_parked();
    stand.sent();
    stand.clerk.asked();
    stand
}

pub(super) fn route(cx: &mut TestAppContext) -> Option<Route> {
    cx.update(|cx| Desk::of(cx).router.read(cx).route().cloned())
}

fn titles_in_sidebar(stand: &Stand, cx: &mut TestAppContext) -> Vec<String> {
    let labels = |number: usize| {
        stand.act(cx, |window, _| {
            let entry = window.try_find(("playlist", number))?;
            entry.label().map(str::to_owned)
        })
    };
    (0..5).map_while(labels).collect()
}

#[gpui_kit::test]
async fn without_an_account_likes_and_plays_stay_on_this_pc(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    *stand.clerk.likes.lock().unwrap() = vec![song(IDS[0]), song(IDS[1])];
    let play = |id: u64| Play {
        id,
        song: song(IDS[id as usize]),
        at: 1_700_000_000 + id,
    };
    *stand.clerk.plays.lock().unwrap() = vec![play(3), play(2), play(1)];

    stand.open(Route::Library(Part::Playlists), cx).await;
    stand.act(cx, |window, _| {
        window.find("sign-in");
        window.find("liked");
        assert!(window.try_find("new-playlist").is_none());
    });

    stand.open(Route::Liked, cx).await;
    stand.act(cx, |window, cx| window.click("row-0-1", cx));
    let sent = stand.sent();
    let played: Vec<_> = sent.iter().filter_map(first_song).collect();
    assert_eq!(played[0].id.as_str(), IDS[1]);
    assert!(matches!(&sent[0], Command::PlaySongs { songs, .. } if songs.len() == 2));

    stand.open(Route::Library(Part::History), cx).await;
    stand.press(&["down", "down", "delete"], cx);
    assert_eq!(stand.clerk.asked(), [Asked::ForgetLocalPlay(2)]);
    stand.press(&["delete", "delete"], cx);
    let forgotten = [Asked::ForgetLocalPlay(1), Asked::ForgetLocalPlay(3)];
    assert_eq!(stand.clerk.asked(), forgotten);
    stand.act(cx, |window, _| {
        assert!(window.try_find("row-0-0").is_none());
    });
}

#[gpui_kit::test]
async fn the_library_offers_the_accounts_that_are_there(cx: &mut TestAppContext) {
    let stand = signed_in(cx).await;
    stand.clerk.accounts.send_modify(|view| view.active = None);
    stand.open(Route::Library(Part::Playlists), cx).await;
    stand.act(cx, |window, cx| {
        assert!(window.try_find("sign-in").is_none());
        window.click(("use-account", 0usize), cx);
    });
    assert_eq!(stand.clerk.asked(), [Asked::Switch(Some(AccountId(1)))]);
    stand.act(cx, |window, _| window.find("new-playlist"));
}

#[gpui_kit::test]
async fn a_song_from_the_history_plays_alone(cx: &mut TestAppContext) {
    let stand = signed_in(cx).await;
    let page = page_of(None, IDS.map(|id| Item::Song(song(id))).to_vec());
    let pages = &stand.catalogue.pages;
    pages.lock().unwrap().insert(HISTORY.to_owned(), page);
    stand.open(Route::Library(Part::History), cx).await;
    stand.act(cx, |window, cx| window.click("row-0-2", cx));
    let sent = stand.sent();
    assert!(matches!(&sent[0], Command::PlaySongs { songs, .. } if songs.len() == 1));
}

#[gpui_kit::test]
async fn the_heart_and_its_key_like_the_playing_song(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.queue(&[IDS[0]], cx);
    stand.act(cx, |window, cx| window.click("like-playing", cx));
    let liked = Asked::Rate(video(IDS[0]), Opinion::Liked);
    assert_eq!(stand.clerk.asked(), [liked]);
    assert_eq!(stand.sent(), [Command::ReviewQueue]);
    stand.press(&["l"], cx);
    let neutral = Asked::Rate(video(IDS[0]), Opinion::Neutral);
    assert_eq!(stand.clerk.asked(), [neutral]);
    stand.press(&["ctrl-k", "l"], cx);
    assert_eq!(
        stand.clerk.asked(),
        [],
        "an l in the search box only writes"
    );
}

#[gpui_kit::test]
async fn a_refused_sign_in_leads_to_the_other_way(cx: &mut TestAppContext) {
    let stand = Stand::sized([1200.0, 1200.0], cx).await;
    stand.open(Route::Explore, cx).await;
    stand.open(Route::SignIn, cx).await;
    stand.act(cx, |window, cx| window.click("sign-in-google", cx));
    stand.act(cx, |window, cx| window.click("stop-sign-in", cx));
    stand.act(cx, |window, _| {
        assert!(window.try_find("use-pasted").is_none());
    });
    *stand.clerk.sign_in_end.lock().unwrap() = Some(SignInEnd::Refused);
    stand.act(cx, |window, cx| window.click("sign-in-google", cx));
    assert_eq!(stand.clerk.asked(), [Asked::SignIn, Asked::SignIn]);
    stand.act(cx, |window, _| window.find("sign-in-state"));
    stand.act(cx, |window, cx| window.click("use-pasted", cx));
    assert_eq!(stand.clerk.asked(), [], "an empty field asks nobody");
    stand.act(cx, |window, cx| window.input("cookie: a=b", cx));
    *stand.clerk.sign_in_end.lock().unwrap() = Some(SignInEnd::Done);
    stand.act(cx, |window, cx| window.click("use-pasted", cx));
    let pasted = Asked::SignInWith("cookie: a=b".to_owned());
    assert_eq!(stand.clerk.asked()[0], pasted);
    assert_eq!(route(cx), Some(Route::Explore));
    assert!(stand.sent().contains(&Command::ChangeListener));
    stand.see("notice", cx).await;
}

#[gpui_kit::test]
async fn an_account_brings_its_playlists_and_takes_them_along(cx: &mut TestAppContext) {
    let stand = signed_in(cx).await;
    assert_eq!(titles_in_sidebar(&stand, cx), ["Evenings"]);
    stand.act(cx, |window, cx| window.click(("playlist", 0usize), cx));
    assert_eq!(route(cx), Some(own_route()));
    stand
        .clerk
        .accounts
        .send_modify(|view| view.accounts[0].is_over = true);
    cx.run_until_parked();
    assert_eq!(stand.sent(), [Command::ChangeListener]);
    assert_eq!(titles_in_sidebar(&stand, cx), Vec::<String>::new());
    stand.act(cx, |window, cx| window.click("sign-in-again", cx));
    assert_eq!(route(cx), Some(Route::SignIn));
}

#[gpui_kit::test]
async fn rows_of_an_own_playlist_move_and_go(cx: &mut TestAppContext) {
    let stand = signed_in(cx).await;
    stand.open(own_route(), cx).await;
    stand.press(&["down", "alt-down", "alt-up", "delete"], cx);
    let entry = |id: &str| format!("entry-{id}");
    let change = |edit| Asked::Edit(list(OWN_LIST), vec![edit]);
    let expected = [
        change(PlaylistEdit::Move {
            entry: entry(IDS[0]),
            before: Some(entry(IDS[2])),
        }),
        change(PlaylistEdit::Move {
            entry: entry(IDS[0]),
            before: Some(entry(IDS[1])),
        }),
        change(PlaylistEdit::Remove {
            song: video(IDS[0]),
            entry: entry(IDS[0]),
        }),
    ];
    assert_eq!(stand.clerk.asked(), expected);
    stand.act(cx, |window, cx| {
        let [from, to] = ["row-0-0", "row-0-2"].map(|row| window.find(row).bounds());
        let below = to.center() + gpui_kit::point(gpui_kit::px(0.0), to.size.height * 0.3);
        window.drag(from.center(), below, cx);
    });
    let to_the_end = change(PlaylistEdit::Move {
        entry: entry(IDS[1]),
        before: None,
    });
    assert_eq!(stand.clerk.asked(), [to_the_end]);
    assert_eq!(stand.sent(), [], "a drag plays nothing");
}

#[gpui_kit::test]
async fn a_change_that_failed_shows_the_playlist_as_it_is(cx: &mut TestAppContext) {
    let stand = signed_in(cx).await;
    stand.open(own_route(), cx).await;
    stand.clerk.refuses.store(true, Relaxed);
    stand.catalogue.asked_pages.lock().unwrap().clear();
    stand.press(&["down", "delete"], cx);
    stand.see("notice", cx).await;
    let asked = stand.catalogue.asked_pages.lock().unwrap().clone();
    assert_eq!(asked, [format!("VL{OWN_LIST}")]);
    stand.see("row-0-3", cx).await;
}

#[gpui_kit::test]
async fn the_queue_becomes_a_playlist(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.queue(&IDS[..2], cx);
    stand.act(cx, |window, cx| window.click("save-queue", cx));
    stand.see("notice-button", cx).await;
    stand.clerk.sign_in_someone();
    cx.run_until_parked();
    stand.clerk.asked();
    stand.act(cx, |window, cx| window.click("save-queue", cx));
    stand.press(&["enter"], cx);
    assert_eq!(stand.clerk.asked(), [], "a playlist needs a name");
    stand.act(cx, |window, cx| window.input("Long drive", cx));
    stand.clerk.refuses.store(true, Relaxed);
    stand.press(&["enter"], cx);
    stand.act(cx, |window, _| window.find("playlist-form"));
    stand.clerk.refuses.store(false, Relaxed);
    stand.act(cx, |window, cx| window.click(("audience", 2usize), cx));
    stand.act(cx, |window, cx| window.click("save-form", cx));
    let new = |visibility| {
        Asked::Create(NewPlaylist {
            title: "Long drive".to_owned(),
            description: String::new(),
            visibility,
            songs: vec![video(IDS[0]), video(IDS[1])],
        })
    };
    let expected = [new(Visibility::Private), new(Visibility::Public)];
    assert_eq!(stand.clerk.asked(), expected);
    stand.act(cx, |window, _| {
        assert!(window.try_find("playlist-form").is_none());
    });
    assert_eq!(titles_in_sidebar(&stand, cx)[0], "Long drive");
    stand.act(cx, |window, cx| window.click(("playlist", 0usize), cx));
    let new_page = Route::Page(page_link(&format!("VL{NEW_LIST}")));
    assert_eq!(route(cx), Some(new_page));
}

#[gpui_kit::test]
async fn details_of_an_own_playlist_change(cx: &mut TestAppContext) {
    let stand = signed_in(cx).await;
    stand.open(own_route(), cx).await;
    stand.act(cx, |window, cx| window.click("edit", cx));
    stand.press(&["escape"], cx);
    stand.act(cx, |window, _| {
        assert!(window.try_find("playlist-form").is_none());
    });
    stand.act(cx, |window, cx| window.click("edit", cx));
    stand.press(&["end"], cx);
    stand.act(cx, |window, cx| window.input(" at home", cx));
    stand.press(&["enter"], cx);
    let renamed = PlaylistEdit::Rename("Evenings at home".to_owned());
    assert_eq!(
        stand.clerk.asked(),
        [Asked::Edit(list(OWN_LIST), vec![renamed])]
    );
    assert_eq!(titles_in_sidebar(&stand, cx), ["Evenings at home"]);
}

#[gpui_kit::test]
async fn a_song_is_added_twice_only_when_wanted(cx: &mut TestAppContext) {
    let stand = signed_in(cx).await;
    stand.clerk.has_songs_already.store(true, Relaxed);
    cx.update(|cx| {
        crate::household::with(cx, |household, cx| {
            let songs = vec![video(IDS[0])];
            household.add_to_playlist(list(OWN_LIST), "Evenings".into(), songs, false, cx);
        });
    });
    cx.run_until_parked();
    stand.act(cx, |window, cx| window.click("notice-button", cx));
    let add = |even_twice| Asked::Add(list(OWN_LIST), vec![video(IDS[0])], even_twice);
    assert_eq!(stand.clerk.asked(), [add(false), add(true)]);
}

#[gpui_kit::test]
async fn a_deleted_playlist_leaves_every_place(cx: &mut TestAppContext) {
    let stand = signed_in(cx).await;
    stand.open(own_route(), cx).await;
    cx.update(|cx| {
        crate::household::with(cx, |household, cx| {
            household.delete_playlist(list(OWN_LIST), "Evenings".into(), cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(stand.clerk.asked(), [Asked::Delete(list(OWN_LIST))]);
    assert_eq!(route(cx), Some(Route::Home));
    assert_eq!(titles_in_sidebar(&stand, cx), Vec::<String>::new());
}

#[gpui_kit::test]
async fn an_album_is_saved_with_one_press(cx: &mut TestAppContext) {
    let stand = signed_in(cx).await;
    let mut album = own_playlist();
    let tie = Tie::Saving {
        list: list("OLAK5uy_album"),
        is_saved: false,
    };
    album.header.as_mut().unwrap().tie = Some(tie);
    stand
        .catalogue
        .pages
        .lock()
        .unwrap()
        .insert(ALBUM.to_owned(), album);
    stand.open(Route::Page(page_link(ALBUM)), cx).await;
    stand.act(cx, |window, cx| window.click("save", cx));
    stand.act(cx, |window, cx| window.click("save", cx));
    let wish = |is_saved| {
        Asked::Wish(Wish::Save {
            list: list("OLAK5uy_album"),
            is_saved,
        })
    };
    assert_eq!(stand.clerk.asked(), [wish(true), wish(false)]);
}

#[gpui_kit::test]
async fn private_mode_shows_and_leaves_the_account_out(cx: &mut TestAppContext) {
    let stand = signed_in(cx).await;
    let search = Route::Search {
        text: "queen".to_owned(),
        filter: None,
    };
    stand.open(search, cx).await;
    let own_chip = ("chip", 9usize);
    stand.act(cx, |window, _| window.find(own_chip));
    cx.update(|cx| crate::views::account::set_private(true, cx));
    cx.run_until_parked();
    assert_eq!(stand.clerk.asked(), [Asked::BePrivate(true)]);
    stand.act(cx, |window, _| {
        assert!(window.try_find(own_chip).is_none());
    });
    stand.queue(&[IDS[0]], cx);
    assert_eq!(stand.clerk.asked(), [], "nobody is asked about the song");
    stand.act(cx, |window, cx| window.click("private", cx));
    stand.act(cx, |window, cx| window.click("notice-button", cx));
    assert_eq!(stand.clerk.asked(), [Asked::BePrivate(false)]);
    stand.act(cx, |window, _| {
        assert!(window.try_find("private").is_none());
    });
}

#[gpui_kit::test]
async fn accounts_are_chosen_and_removed(cx: &mut TestAppContext) {
    let stand = signed_in(cx).await;
    stand.act(cx, |window, cx| window.click("account", cx));
    stand.press(&["down", "enter"], cx);
    assert_eq!(stand.clerk.asked(), [Asked::Switch(None)]);
    assert_eq!(stand.sent(), [Command::ChangeListener]);
    stand.solver.send_replace(SolverState::Preparing);
    stand.open(Route::Settings, cx).await;
    stand.act(cx, |window, cx| {
        window.click(("remove-account", 1usize), cx)
    });
    stand.press(&["down", "enter"], cx);
    assert_eq!(stand.clerk.asked(), [Asked::Remove(AccountId(1))]);
}

#[gpui_kit::test]
async fn the_first_start_can_begin_with_an_account(cx: &mut TestAppContext) {
    let stand = Stand::with([760.0, 520.0], false, cx).await;
    stand.act(cx, |window, cx| window.click("welcome-sign-in", cx));
    assert_eq!(route(cx), Some(Route::SignIn));
    *stand.clerk.sign_in_end.lock().unwrap() = Some(SignInEnd::Done);
    stand.act(cx, |window, cx| window.click("sign-in-google", cx));
    assert_eq!(route(cx), Some(Route::Home));
}
