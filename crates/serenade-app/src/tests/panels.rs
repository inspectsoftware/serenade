use serenade_core::account::Opinion;

use super::*;
use crate::{arrangement::Side, household, router::Route};

const PLAYLIST: (&str, usize) = ("playlist", 0);

fn shown_route(cx: &mut TestAppContext) -> Option<Route> {
    cx.update(|cx| Desk::of(cx).router.read(cx).route().cloned())
}

#[gpui_kit::test]
async fn the_song_stands_above_the_queue(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    assert!(stand.has("queue-panel", cx) && !stand.has("panel-cover", cx));
    stand.queue(&["aaaaaaaaaaa"], cx);
    stand.act(cx, |window, cx| window.click("like-in-panel", cx));
    let is_liked = cx.update(|cx| {
        let song = Desk::of(cx).playing.read(cx).song().cloned().unwrap();
        household::of(cx).opinion(&song.id) == Opinion::Liked
    });
    assert!(is_liked);
    stand.act(cx, |window, cx| window.click("panel-cover", cx));
    assert!(stand.has("now-playing", cx) && !stand.has("queue-panel", cx));
    stand.press(&["escape"], cx);
    assert!(stand.has("queue-panel", cx));
}

#[gpui_kit::test]
async fn a_panel_covers_the_page_only_when_it_is_asked_for(cx: &mut TestAppContext) {
    let stand = Stand::sized([1000.0, 800.0], cx).await;
    assert!(!stand.has("queue-panel", cx));
    stand.press(&["y"], cx);
    assert!(stand.has("lyrics-panel", cx));
    stand.press(&["escape"], cx);
    assert!(!stand.has("lyrics-panel", cx));
    cx.simulate_window_resize(stand.window, gpui_kit::size(px(1360.0), px(800.0)));
    cx.run_until_parked();
    let side = cx.update(|cx| Desk::of(cx).arrangement.read(cx).side());
    assert_eq!(side, Some(Side::Queue));
    assert!(stand.has("queue-panel", cx));
}

#[gpui_kit::test]
async fn half_a_screen_still_leads_to_the_mini_player(cx: &mut TestAppContext) {
    let stand = Stand::sized([960.0, 1040.0], cx).await;
    stand.queue(&["aaaaaaaaaaa"], cx);
    assert!(stand.has("mini-player", cx) && stand.has("video", cx));
    stand.act(cx, |window, cx| window.click("fill-window", cx));
    assert!(stand.has("now-playing", cx));
}

#[gpui_kit::test]
async fn the_library_makes_playlists_and_folds(cx: &mut TestAppContext) {
    let stand = accounts::signed_in_with(accounts::own_playlists(), cx).await;
    stand.act(cx, |window, cx| window.click("add-playlist", cx));
    assert!(stand.has("playlist-form", cx));
    stand.press(&["escape"], cx);
    assert!(!stand.has("playlist-form", cx));

    cx.simulate_window_resize(stand.window, gpui_kit::size(px(800.0), px(800.0)));
    cx.run_until_parked();
    assert!(!stand.has("add-playlist", cx));
    stand.act(cx, |window, cx| window.click(PLAYLIST, cx));
    assert!(matches!(shown_route(cx), Some(Route::Page(_))));
}

#[gpui_kit::test]
async fn without_an_account_the_library_offers_to_sign_in(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.act(cx, |window, cx| window.click("sign-in-beside", cx));
    assert_eq!(shown_route(cx), Some(Route::SignIn));
}
