use super::*;

const SINGLES: (&str, usize) = ("all", 2);
const FORWARD: (&str, usize) = ("forward", 2);

async fn stand_with_artist(singles: usize, cx: &mut TestAppContext) -> Stand {
    let stand = Stand::sized([1200.0, 4000.0], cx).await;
    let mut artist = recorded_page("artist", Some(page_link(ARTIST)));
    let shelf = &mut artist.shelves[SINGLES.1];
    let one = shelf.items[0].clone();
    shelf.items = vec![one; singles];
    shelf.more = None;
    let pages = &stand.catalogue.pages;
    pages.lock().unwrap().insert(ARTIST.to_owned(), artist);
    stand.open(Route::Page(page_link(ARTIST)), cx).await;
    stand
}

fn button(stand: &Stand, id: (&'static str, usize), cx: &mut TestAppContext) -> Option<String> {
    stand.act(cx, |window, _| {
        let button = window.try_find(id)?;
        button.label().map(ToString::to_string)
    })
}

#[gpui_kit::test]
async fn a_shelf_without_its_own_page_shows_all_of_it_in_place(cx: &mut TestAppContext) {
    let stand = stand_with_artist(20, cx).await;
    let all = texts::show_all_of("Singles & EPs".to_owned());
    let less = texts::show_less_of("Singles & EPs".to_owned());
    let bounds = |id: &'static str, cx: &mut TestAppContext| {
        stand.act(cx, |window, _| window.find(id).bounds())
    };
    let first = bounds("card-2-0", cx);
    assert_eq!(bounds("card-2-19", cx).top(), first.top());
    assert_eq!(button(&stand, SINGLES, cx).as_deref(), Some(&*all));
    assert!(button(&stand, FORWARD, cx).is_some());

    stand.act(cx, |window, cx| window.click(SINGLES, cx));
    assert_eq!(button(&stand, SINGLES, cx).as_deref(), Some(&*less));
    assert_eq!(button(&stand, FORWARD, cx), None);
    let last = bounds("card-2-19", cx);
    assert!(last.top() > first.bottom());
    assert!(last.right() <= px(1200.0));

    stand.act(cx, |window, cx| window.click(SINGLES, cx));
    assert_eq!(button(&stand, SINGLES, cx).as_deref(), Some(&*all));
    assert_eq!(bounds("card-2-19", cx).top(), first.top());
}

#[gpui_kit::test]
async fn a_shelf_that_fits_in_one_line_has_nothing_more_to_show(cx: &mut TestAppContext) {
    let stand = stand_with_artist(4, cx).await;
    assert_eq!(button(&stand, SINGLES, cx), None);
    assert_eq!(button(&stand, FORWARD, cx), None);
}
