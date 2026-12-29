use std::collections::BTreeMap;

use gpui_kit::{ElementId, Pixels, SharedString};

use super::*;
use crate::{
    frame::{Frame, SMALLEST_WINDOW},
    texts,
    theme::{LARGEST_SCALE, SMALLEST_SCALE},
};

const ROUNDING: Pixels = px(1.0);
const WIDTHS: [f32; 7] = [
    SMALLEST_WINDOW[0],
    900.0,
    1059.0,
    1096.0,
    1360.0,
    1920.0,
    3840.0,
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

fn troubles(elements: &[ElementSnapshot], side_covers_page: bool) -> Vec<String> {
    let controls: Vec<_> = elements
        .iter()
        .filter(|element| element.visible() && is_control(element))
        .map(|element| Seen::of(element, elements))
        .filter(|seen| !(side_covers_page && seen.is_in("main")))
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

async fn look_everywhere(route: Route, side: Option<&str>, cx: &mut TestAppContext) {
    let mut found: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for width in WIDTHS {
        let stand = Stand::sized([width, 700.0], cx).await;
        stand.clerk.sign_in_someone();
        stand.queue(&["aaaaaaaaaaa", "bbbbbbbbbbb"], cx);
        stand.play_officially(cx);
        stand.open(route.clone(), cx).await;
        if let Some(side) = side {
            stand.press(&[side], cx);
        }
        for percent in PERCENTS {
            cx.update(|cx| {
                Look::change(cx, |wishes| wishes.windows.text_scale = percent / 100.0);
            });
            cx.run_until_parked();
            let (elements, side_covers_page) = stand.act(cx, |window, cx| {
                let has_side = Desk::of(cx).arrangement.read(cx).side().is_some();
                let covers = has_side && Frame::of(window, cx).side_panel_covers;
                (window.elements(), covers)
            });
            for trouble in troubles(&elements, side_covers_page) {
                let sizes = found.entry(trouble).or_default();
                sizes.push(format!("{width} at {percent} %"));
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
    look_everywhere(Route::Home, None, cx).await;
}

#[gpui_kit::test]
async fn nothing_overlaps_beside_the_queue(cx: &mut TestAppContext) {
    look_everywhere(Route::Page(page_link(ALBUM)), Some("q"), cx).await;
}

#[gpui_kit::test]
async fn nothing_overlaps_on_the_page_of_an_artist(cx: &mut TestAppContext) {
    look_everywhere(Route::Page(page_link(ARTIST)), None, cx).await;
}

#[gpui_kit::test]
async fn nothing_overlaps_in_found_music(cx: &mut TestAppContext) {
    let text = "queen".to_owned();
    look_everywhere(Route::Search { text, filter: None }, Some("y"), cx).await;
}

#[gpui_kit::test]
async fn nothing_overlaps_in_a_long_playlist(cx: &mut TestAppContext) {
    look_everywhere(Route::Page(page_link(LONG_PLAYLIST)), Some("q"), cx).await;
}

#[gpui_kit::test]
async fn nothing_overlaps_in_the_large_view(cx: &mut TestAppContext) {
    look_everywhere(Route::Explore, Some("f"), cx).await;
}

#[gpui_kit::test]
async fn nothing_overlaps_in_the_settings(cx: &mut TestAppContext) {
    look_everywhere(Route::Settings, Some("e"), cx).await;
}

#[gpui_kit::test]
async fn nothing_overlaps_in_a_language_with_long_words(cx: &mut TestAppContext) {
    texts::use_long_test_language();
    look_everywhere(Route::Settings, None, cx).await;
}

#[gpui_kit::test]
async fn nothing_overlaps_on_a_page_with_long_words(cx: &mut TestAppContext) {
    texts::use_long_test_language();
    look_everywhere(Route::Page(page_link(ALBUM)), Some("q"), cx).await;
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
