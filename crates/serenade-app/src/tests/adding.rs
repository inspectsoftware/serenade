use serenade_core::account::{AccountId, Visibility};
use serenade_innertube::NewPlaylist;
use serenade_store::SavedVideo;

use super::{
    accounts::{OWN_LIST, list, page_of, route, signed_in, signed_in_with},
    clerk::Asked,
    tweaks::change,
    *,
};

const IDS: [&str; 3] = ["aaaaaaaaaaa", "bbbbbbbbbbb", "ccccccccccc"];

fn id(id: &str) -> VideoId {
    VideoId::parse(id).unwrap()
}

fn video(id: &str) -> Song {
    Song {
        kind: SongKind::Video,
        ..song(id)
    }
}

fn added(id: &str) -> Asked {
    Asked::Add(list(OWN_LIST), vec![self::id(id)], false)
}

impl Stand {
    fn changes(&self) -> Vec<Asked> {
        let mut asked = self.clerk.asked();
        asked.retain(|asked| !matches!(asked, Asked::Opinion(_)));
        asked
    }

    fn click(&self, id: &'static str, cx: &mut TestAppContext) {
        self.act(cx, |window, cx| window.click(id, cx));
    }

    fn has_menu(cx: &mut TestAppContext) -> bool {
        cx.update(|cx| Desk::of(cx).menu.read(cx).shown().is_some())
    }

    fn add_playing_to_own_list(&self, cx: &mut TestAppContext) {
        self.click("playlist-playing", cx);
        self.pick(&["Evenings"], cx);
    }

    fn saved_videos(&self, cx: &mut TestAppContext) -> Vec<String> {
        cx.update(|cx| {
            let songs = crate::from_youtube::of(cx).songs();
            songs.map(|song| song.id.as_str().to_owned()).collect()
        })
    }
}

#[gpui_kit::test]
async fn songs_go_to_a_playlist_with_one_button(cx: &mut TestAppContext) {
    let stand = signed_in(cx).await;
    assert!(!stand.sees_id("playlist-playing", cx));
    stand.queue(&[IDS[0]], cx);
    stand.add_playing_to_own_list(cx);
    assert_eq!(stand.changes(), [added(IDS[0])]);

    let cannot_play = Song {
        playable: false,
        ..song(IDS[1])
    };
    let page = page_of(
        None,
        vec![Item::Song(song(IDS[2])), Item::Song(cannot_play)],
    );
    let pages = &stand.catalogue.pages;
    pages.lock().unwrap().insert(EXPLORE.to_owned(), page);
    stand.open(Route::Explore, cx).await;
    for (button, song) in [("playlist-0-0", IDS[2]), ("playlist-0-1", IDS[1])] {
        stand.act(cx, |window, cx| window.double_click(button, cx));
        stand.pick(&["Evenings"], cx);
        assert_eq!(stand.changes(), [added(song)]);
        assert!(!Stand::has_menu(cx));
    }

    stand.clerk.refuses.store(true, Relaxed);
    stand.add_playing_to_own_list(cx);
    stand.see("notice", cx).await;
}

#[gpui_kit::test]
async fn the_first_playlist_begins_with_the_song(cx: &mut TestAppContext) {
    let stand = signed_in_with(page_of(None, Vec::new()), cx).await;
    stand.queue(&[IDS[0]], cx);
    stand.click("playlist-playing", cx);
    let entries = stand.labels(Role::MenuItem, cx);
    assert_eq!(entries, [texts::new_playlist().to_string()]);
    stand.pick(&[&texts::new_playlist()], cx);
    stand.act(cx, |window, cx| window.input("Long drive", cx));
    stand.press(&["enter"], cx);
    let new = NewPlaylist {
        title: "Long drive".to_owned(),
        description: String::new(),
        visibility: Visibility::Private,
        songs: vec![id(IDS[0])],
    };
    assert_eq!(stand.changes(), [Asked::Create(new)]);
}

#[gpui_kit::test]
async fn a_video_goes_where_it_can_be_seen(cx: &mut TestAppContext) {
    let stand = signed_in(cx).await;
    stand.queue_songs(vec![video(IDS[0])], cx);
    for (is_music, expected) in [
        (Some(true), added(IDS[0])),
        (None, added(IDS[0])),
        (Some(false), Asked::SaveVideo(id(IDS[0]))),
    ] {
        *stand.catalogue.is_music.lock().unwrap() = is_music;
        stand.add_playing_to_own_list(cx);
        assert_eq!(stand.changes(), [expected], "{is_music:?}");
    }
    stand.click("playlist-playing", cx);
    stand.pick(&[&texts::new_playlist()], cx);
    assert_eq!(stand.changes(), [Asked::SaveVideo(id(IDS[0]))]);
    assert!(!stand.sees_id("playlist-form", cx));
}

#[gpui_kit::test]
async fn a_video_is_not_added_for_somebody_else(cx: &mut TestAppContext) {
    let stand = signed_in(cx).await;
    stand.queue_songs(vec![video(IDS[0])], cx);
    let (answers, waits_for) = oneshot::channel();
    *stand.catalogue.is_music.lock().unwrap() = Some(true);
    *stand.catalogue.music_waits_for.lock().unwrap() = Some(waits_for);
    stand.add_playing_to_own_list(cx);
    stand.clerk.accounts.send_modify(|view| {
        view.accounts.push(clerk::account(2, "Another"));
        view.active = Some(AccountId(2));
    });
    cx.run_until_parked();
    answers.send(()).unwrap();
    cx.run_until_parked();
    assert_eq!(stand.changes(), []);
    stand.see("notice", cx).await;
}

#[gpui_kit::test]
async fn videos_saved_here_have_a_page(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    assert!(!stand.sees_id("videos", cx));
    let save = |id: &str, cx: &mut TestAppContext| {
        let song = video(id);
        cx.update(|cx| crate::from_youtube::save(&song, cx));
        cx.run_until_parked();
    };
    for id in [IDS[0], IDS[1], IDS[2], IDS[0]] {
        save(id, cx);
    }
    let all = [IDS[0], IDS[2], IDS[1]];
    assert_eq!(stand.saved_videos(cx), all);
    stand.click("videos", cx);
    assert_eq!(route(cx), Some(Route::SavedFromYouTube));

    stand.act(cx, |window, cx| window.double_click("row-0-1", cx));
    let sent = stand.sent();
    let played = sent.iter().find_map(first_song).map(|song| &song.id);
    assert_eq!(played, Some(&id(IDS[2])));
    stand.changes();
    stand.press(&["delete"], cx);
    assert_eq!(stand.changes(), [Asked::ForgetVideo(id(IDS[2]))]);
    assert_eq!(stand.saved_videos(cx), [IDS[0], IDS[1]]);
    assert_eq!(stand.sent(), [], "the music plays on");
    stand.click("notice-button", cx);
    assert_eq!(stand.saved_videos(cx), all);

    change(cx, |settings| settings.is_private = true);
    save("ddddddddddd", cx);
    assert_eq!(stand.saved_videos(cx), all);
    stand.see("notice", cx).await;
    change(cx, |settings| settings.is_private = false);

    stand.changes();
    for _ in all {
        stand.press(&["home", "delete"], cx);
    }
    assert_eq!(stand.saved_videos(cx), [""; 0]);
    assert!(!stand.sees_id("videos", cx));
    assert!(!stand.sees_id("row-0-0", cx));
}

#[gpui_kit::test]
async fn saved_videos_are_there_after_a_start(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    let known = |id: &str, at| SavedVideo {
        song: video(id),
        at,
    };
    *stand.clerk.videos.lock().unwrap() = vec![known(IDS[1], u64::MAX - 1), known(IDS[0], 5)];
    let clerk = stand.clerk.clone();
    let videos = cx.update(|cx| cx.new(|cx| crate::from_youtube::FromYouTube::new(clerk, cx)));
    cx.run_until_parked();
    let songs = cx.update(|cx| videos.read(cx).songs().cloned().collect::<Vec<_>>());
    assert_eq!(songs, [video(IDS[1]), video(IDS[0])]);
}

#[gpui_kit::test]
async fn adding_without_an_account_offers_to_sign_in(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.queue(&[IDS[0]], cx);
    stand.click("playlist-playing", cx);
    assert!(!Stand::has_menu(cx));
    stand.click("notice-button", cx);
    assert_eq!(route(cx), Some(Route::SignIn));
    stand.clerk.sign_in_someone();
    cx.run_until_parked();
    assert_eq!(stand.changes(), []);
    stand.click("playlist-playing", cx);
    assert!(Stand::has_menu(cx));
    stand.press(&["escape"], cx);
    stand.clerk.accounts.send_modify(|view| view.active = None);
    cx.run_until_parked();

    stand.queue_songs(vec![video(IDS[1])], cx);
    stand.click("playlist-playing", cx);
    stand.pick(&[&texts::saved_from_youtube()], cx);
    assert_eq!(stand.changes(), [Asked::SaveVideo(id(IDS[1]))]);
}
