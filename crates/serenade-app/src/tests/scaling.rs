use std::collections::BTreeMap;

use gpui_kit::{ElementId, Pixels, SharedString};
use serenade_innertube::request::catalogue::OWN_PLAYLISTS;
use serenade_player::Stands;

use super::*;
use crate::{
    arrangement::Side,
    frame::{Frame, SMALLEST_WINDOW},
    texts,
    theme::{LARGEST_SCALE, SMALLEST_SCALE},
};

const ROUNDING: Pixels = px(1.0);
const NO_ROOM_BESIDE_BOTH: f32 = 560.0;
const SIZES: [[f32; 2]; 10] = [
    SMALLEST_WINDOW,
    [959.0, 700.0],
    [1024.0, 700.0],
    [1096.0, 690.0],
    [1179.0, 700.0],
    [1180.0, 700.0],
    [1360.0, 850.0],
    [1920.0, 1040.0],
    [2560.0, 700.0],
    [3840.0, 2160.0],
];
const PERCENTS: [f32; 5] = [80.0, 100.0, 125.0, 140.0, 150.0];

struct Seen<'a> {
    element: &'a ElementSnapshot,
    shown: Bounds<Pixels>,
}

impl<'a> Seen<'a> {
    fn of(element: &'a ElementSnapshot, elements: &[ElementSnapshot]) -> Self {
        let around = elements.iter().filter(|other| holds(other, element));
        let shown = around.fold(element.bounds(), |shown, other| {
            shown.intersect(&other.bounds())
        });
        Self { element, shown }
    }

    fn covers(&self, other: &Self) -> bool {
        let shared = self.shown.intersect(&other.shown).size;
        shared.width > ROUNDING
            && shared.height > ROUNDING
            && !holds(self.element, other.element)
            && !holds(other.element, self.element)
    }

    fn is_cut(&self) -> bool {
        self.shown.size.width + ROUNDING < self.element.bounds().size.width
    }

    fn is_in(&self, id: &str) -> bool {
        let id = ElementId::from(SharedString::from(id.to_owned()));
        self.element.path().contains(&id)
    }

    fn scrolls_sideways(&self) -> bool {
        let strip = SharedString::from("strip");
        let is_strip =
            |id: &ElementId| matches!(id, ElementId::NamedInteger(name, _) if *name == strip);
        self.is_in("chips") || self.element.path().iter().any(is_strip)
    }

    fn name(&self) -> String {
        let named = self.element.path().iter();
        let named = named.filter(|id| !matches!(id, ElementId::View(_)));
        named.skip(5).map(|id| format!("/{id}")).collect()
    }
}

fn holds(outer: &ElementSnapshot, inner: &ElementSnapshot) -> bool {
    outer.path().len() < inner.path().len() && inner.path().starts_with(outer.path())
}

fn troubles(elements: &[ElementSnapshot], covered: &[&str]) -> Vec<String> {
    let controls: Vec<_> = elements
        .iter()
        .filter(|element| element.visible() && is_control(element))
        .map(|element| Seen::of(element, elements))
        .filter(|seen| !covered.iter().any(|part| seen.is_in(part)))
        .collect();
    assert!(controls.len() > 10);
    let mut found = Vec::new();
    for (number, one) in controls.iter().enumerate() {
        let others = controls[number + 1..].iter();
        let covered = others.filter(|other| one.covers(other));
        found.extend(covered.map(|other| format!("{} covers {}", one.name(), other.name())));
        if one.is_cut() && !one.scrolls_sideways() {
            found.push(format!("{} is cut", one.name()));
        }
    }
    found
}

#[derive(Clone, Copy, PartialEq)]
enum Film {
    Closed,
    Large,
    Corner,
}

#[derive(Clone, Copy)]
enum Beside {
    Nothing,
    Panel(Side),
    LargeView,
}

async fn look_everywhere(route: Route, beside: Beside, cx: &mut TestAppContext) {
    look_with_video(Film::Closed, route, beside, cx).await;
}

async fn look_with_video(film: Film, route: Route, beside: Beside, cx: &mut TestAppContext) {
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for size in SIZES {
        let stand = Stand::sized(size, cx).await;
        let playlists = keyboard::many_playlists();
        {
            let mut pages = stand.catalogue.pages.lock().unwrap();
            pages.insert(OWN_PLAYLISTS.to_owned(), playlists);
        }
        stand.clerk.sign_in_someone();
        stand.queue(&["aaaaaaaaaaa", "bbbbbbbbbbb"], cx);
        stand.play_officially(cx);
        stand.open(route.clone(), cx).await;
        if film != Film::Closed {
            stand.show_video(Some(Stands::Inside), cx);
            cx.update(|cx| {
                Desk::arrange(cx, |arrangement| {
                    arrangement.fill_window(film == Film::Large);
                });
            });
        }
        cx.update(|cx| {
            Desk::arrange(cx, |arrangement| match beside {
                Beside::Nothing => arrangement.close_side(),
                Beside::Panel(side) => arrangement.open(side),
                Beside::LargeView => arrangement.fill_window(true),
            });
        });
        for percent in PERCENTS {
            cx.update(|cx| {
                Look::change(cx, |wishes| wishes.windows.text_scale = percent / 100.0);
            });
            cx.run_until_parked();
            let (elements, side_covers, width) = stand.act(cx, |window, cx| {
                let has_side = Desk::of(cx).arrangement.read(cx).side().is_some();
                let frame = Frame::of(window, cx);
                let covers = has_side && frame.side_panel_covers;
                (window.elements(), covers, frame.width)
            });
            let is_corner = film == Film::Corner;
            let covered: &[&str] = match (side_covers, is_corner) {
                (true, true) if width < NO_ROOM_BESIDE_BOTH => &["main", "sidebar"],
                (false, false) => &[],
                _ => &["main"],
            };
            for trouble in troubles(&elements, covered) {
                let sizes = found.entry(trouble).or_default();
                sizes.push(format!("{size:?} at {percent} %"));
            }
        }
        cx.update_window(stand.window, |_, window, _| window.remove_window())
            .unwrap();
        cx.run_until_parked();
    }
    assert!(found.is_empty(), "{found:#?}");
}

#[gpui_kit::test]
async fn nothing_overlaps_at_home(cx: &mut TestAppContext) {
    look_everywhere(Route::Home, Beside::Nothing, cx).await;
}

#[gpui_kit::test]
async fn nothing_overlaps_beside_the_queue(cx: &mut TestAppContext) {
    look_everywhere(
        Route::Page(page_link(ALBUM)),
        Beside::Panel(Side::Queue),
        cx,
    )
    .await;
}

#[gpui_kit::test]
async fn nothing_overlaps_on_the_page_of_an_artist(cx: &mut TestAppContext) {
    look_everywhere(Route::Page(page_link(ARTIST)), Beside::Nothing, cx).await;
}

#[gpui_kit::test]
async fn nothing_overlaps_in_found_music(cx: &mut TestAppContext) {
    let text = "queen".to_owned();
    look_everywhere(
        Route::Search { text, filter: None },
        Beside::Panel(Side::Lyrics),
        cx,
    )
    .await;
}

#[gpui_kit::test]
async fn nothing_overlaps_in_a_long_playlist(cx: &mut TestAppContext) {
    look_everywhere(
        Route::Page(page_link(LONG_PLAYLIST)),
        Beside::Panel(Side::Queue),
        cx,
    )
    .await;
}

#[gpui_kit::test]
async fn nothing_overlaps_in_the_large_view(cx: &mut TestAppContext) {
    look_everywhere(Route::Explore, Beside::LargeView, cx).await;
}

#[gpui_kit::test]
async fn nothing_overlaps_around_a_large_video(cx: &mut TestAppContext) {
    look_with_video(Film::Large, Route::Home, Beside::Nothing, cx).await;
}

#[gpui_kit::test]
async fn nothing_overlaps_around_a_video_in_the_corner(cx: &mut TestAppContext) {
    look_with_video(Film::Corner, Route::Home, Beside::Nothing, cx).await;
}

#[gpui_kit::test]
async fn nothing_overlaps_around_a_video_beside_the_queue(cx: &mut TestAppContext) {
    look_with_video(Film::Corner, Route::Home, Beside::Panel(Side::Queue), cx).await;
}

#[gpui_kit::test]
async fn nothing_overlaps_in_the_settings(cx: &mut TestAppContext) {
    look_everywhere(Route::Settings, Beside::Panel(Side::Sound), cx).await;
}

#[gpui_kit::test]
async fn nothing_overlaps_in_a_language_with_long_words(cx: &mut TestAppContext) {
    texts::use_long_test_language();
    look_everywhere(Route::Settings, Beside::Nothing, cx).await;
}

#[gpui_kit::test]
async fn nothing_overlaps_on_a_page_with_long_words(cx: &mut TestAppContext) {
    texts::use_long_test_language();
    look_everywhere(
        Route::Page(page_link(ALBUM)),
        Beside::Panel(Side::Queue),
        cx,
    )
    .await;
}

#[gpui_kit::test]
async fn nothing_overlaps_with_long_words_in_a_playlist(cx: &mut TestAppContext) {
    texts::use_long_test_language();
    let route = Route::Page(page_link(LONG_PLAYLIST));
    look_everywhere(route, Beside::Panel(Side::Sound), cx).await;
}

#[gpui_kit::test]
async fn the_play_button_stands_in_the_middle_of_every_window(cx: &mut TestAppContext) {
    for size in SIZES {
        let stand = Stand::sized(size, cx).await;
        stand.queue(&["aaaaaaaaaaa"], cx);
        for percent in PERCENTS {
            cx.update(|cx| {
                Look::change(cx, |wishes| wishes.windows.text_scale = percent / 100.0);
            });
            cx.run_until_parked();
            let (button, middle) = stand.act(cx, |window, _| {
                let button = window.find("toggle-play").bounds().center().x;
                (button, window.viewport_size().width / 2.0)
            });
            let away = (button - middle).abs();
            assert!(away <= ROUNDING, "{size:?} at {percent} %: {away}");
        }
        cx.update_window(stand.window, |_, window, _| window.remove_window())
            .unwrap();
    }
}

#[gpui_kit::test]
async fn a_large_window_grows_the_chosen_size_but_never_a_narrow_one(cx: &mut TestAppContext) {
    let scale = |cx: &mut TestAppContext| cx.update(|cx| Look::of(cx).scale);
    let stand = Stand::sized([1920.0, 1040.0], cx).await;
    assert_eq!(scale(cx), 1.2);
    stand.press(&["ctrl-="; 9], cx);
    assert_eq!(scale(cx), LARGEST_SCALE * 1.2);
    for (size, growth) in [
        ([2560.0, 700.0], 1.0),
        ([3840.0, 2160.0], 1.3),
        (SMALLEST_WINDOW, 1.0),
    ] {
        cx.simulate_window_resize(stand.window, gpui_kit::size(px(size[0]), px(size[1])));
        cx.run_until_parked();
        assert_eq!(scale(cx), LARGEST_SCALE * growth, "{size:?}");
    }
}

#[gpui_kit::test]
async fn the_interface_size_is_chosen_with_the_keyboard(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    let scale = |cx: &mut TestAppContext| cx.update(|cx| Look::of(cx).scale);
    stand.press(&["ctrl-="], cx);
    assert_eq!(scale(cx), 1.1);
    stand.press(&["ctrl-="; 9], cx);
    assert_eq!(scale(cx), LARGEST_SCALE);
    stand.press(&["ctrl--"; 9], cx);
    assert_eq!(scale(cx), SMALLEST_SCALE);
    stand.press(&["ctrl-0"], cx);
    assert_eq!(scale(cx), 1.0);
    stand.see("notice", cx).await;
}
