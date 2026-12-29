use std::time::Duration;

use gpui_kit::{
    Bounds, Pixels, TestAppContext, px,
    test::{ElementSnapshot, TestAppContextExt, TestQueryExt, TestWindowExt},
};
use serenade_core::catalogue::{Collection, Item, Page};

use super::{Stand, accounts, page_link};
use crate::{desk::Desk, router::Route};

const MOST_STOPS: usize = 20;
const PLAYLISTS: usize = 80;

fn is_on(stand: &Stand, label: &str, cx: &mut TestAppContext) -> bool {
    stand.act(cx, |window, _| {
        let all = window.elements();
        let on = |element: &&ElementSnapshot| element.try_focused() == Ok(Some(true));
        all.iter().rfind(on).and_then(ElementSnapshot::label) == Some(label)
    })
}

fn place_of(stand: &Stand, id: &'static str, cx: &mut TestAppContext) -> Bounds<Pixels> {
    stand.act(cx, |window, _| window.find(id).bounds())
}

#[gpui_kit::test]
async fn settings_turn_by_the_page(cx: &mut TestAppContext) {
    let stand = Stand::sized([900.0, 520.0], cx).await;
    stand.open(Route::Settings, cx).await;
    let before = place_of(&stand, "theme", cx).top();
    stand.press(&["pagedown"], cx);
    let after = place_of(&stand, "theme", cx).top();
    assert!(after < before - px(200.0), "{before:?} to {after:?}");
    stand.press(&["pageup"], cx);
    assert_eq!(place_of(&stand, "theme", cx).top(), before);
    stand.press(&["end", "home"], cx);
    assert_eq!(place_of(&stand, "theme", cx).top(), before);
}

#[gpui_kit::test]
async fn the_tab_key_leaves_the_field_for_a_copied_request(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.open(Route::SignIn, cx).await;
    stand.act(cx, |window, cx| window.click("other-way", cx));
    let written = |cx: &mut TestAppContext| {
        stand.act(cx, |window, _| {
            let all = window.elements().into_iter();
            let mut fields = all.filter(|element| element.label() == Some("The copied request"));
            fields.find_map(|field| field.value().map(str::to_owned))
        })
    };
    stand.press(&["tab"], cx);
    stand.act(cx, |window, cx| window.input("curl", cx));
    assert_eq!(written(cx).as_deref(), Some("curl"));
    stand.press(&["tab"], cx);
    stand.act(cx, |window, cx| window.input("more", cx));
    assert_eq!(written(cx).as_deref(), Some("curl"));
}

#[gpui_kit::test]
async fn arrow_keys_reach_every_playlist_in_the_sidebar(cx: &mut TestAppContext) {
    let stand = accounts::signed_in_with(many_playlists(), cx).await;
    let name = |number: usize| format!("Playlist {number}");
    stand.press(&["ctrl-k"], cx);
    for _ in 0..MOST_STOPS {
        if is_on(&stand, &name(0), cx) {
            break;
        }
        stand.press(&["tab"], cx);
    }
    for number in 1..PLAYLISTS {
        stand.press(&["down"], cx);
        assert!(is_on(&stand, &name(number), cx), "not on {number}");
    }
    stand.press(&["home"], cx);
    assert!(is_on(&stand, &name(0), cx));
    stand.press(&["tab", "enter"], cx);
    let route = cx.update(|cx| Desk::of(cx).router.read(cx).route().cloned());
    assert_eq!(route, Some(Route::Settings), "Tab leaves the playlists");
}

fn many_playlists() -> Page {
    let first = accounts::own_playlists();
    let Some(Item::Collection(sample)) = first.shelves.first().and_then(|all| all.items.last())
    else {
        panic!("there is a playlist");
    };
    let playlist = |number: usize| {
        Item::Collection(Collection {
            link: page_link(&format!("VLPL{number}")),
            title: format!("Playlist {number}"),
            ..sample.clone()
        })
    };
    accounts::page_of(None, (0..PLAYLISTS).map(playlist).collect())
}

#[gpui_kit::test]
async fn a_chosen_suggestion_is_told(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.press(&["ctrl-k"], cx);
    stand.act(cx, |window, cx| window.input("queen", cx));
    let patience = Duration::from_secs(5);
    cx.wait_for(stand.window, patience, |window, _| {
        window.try_find(("choice", 1_usize)).is_some()
    })
    .await;
    assert!(!stand.sees_id("told-choice", cx));
    stand.press(&["down", "down"], cx);
    let [told, chosen] = stand.act(cx, |window, _| {
        [window.find("told-choice"), window.find(("choice", 1_usize))]
            .map(|element| element.label().map(str::to_owned))
    });
    assert!(chosen.is_some());
    assert_eq!(told, chosen);
}

#[gpui_kit::test]
async fn escape_shows_all_settings_again(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.open(Route::Settings, cx).await;
    stand.press(&["tab"], cx);
    stand.act(cx, |window, cx| window.input("equalizer", cx));
    assert!(!stand.sees_id("theme", cx));
    stand.press(&["escape"], cx);
    assert!(stand.sees_id("theme", cx));
}
