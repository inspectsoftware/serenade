use super::*;

const TALL: [f32; 2] = [1200.0, 3000.0];
const VIDEOS: [&str; 2] = ["yyyyyyyyyyy", "zzzzzzzzzzz"];

fn search(text: &str, filter: Option<SearchFilter>) -> Route {
    Route::Search {
        text: text.to_owned(),
        filter,
    }
}

impl Stand {
    fn youtube_has(&self, videos: &[&str]) {
        let video = |id: &&str| Song {
            kind: SongKind::Video,
            ..song(id)
        };
        *self.catalogue.youtube.lock().unwrap() = videos.iter().map(video).collect();
    }

    fn leads_to_youtube(&self, cx: &mut TestAppContext) -> bool {
        let label = texts::show_all_of(texts::more_from_youtube().to_string());
        let elements = self.act(cx, |window, _| window.elements());
        elements
            .iter()
            .any(|element| element.label().is_some_and(|it| *it == *label))
    }
}

#[gpui_kit::test]
async fn videos_of_youtube_join_a_search_when_they_come(cx: &mut TestAppContext) {
    let stand = Stand::sized(TALL, cx).await;
    stand.youtube_has(&VIDEOS);
    let (youtube_answers, waits_for) = oneshot::channel();
    *stand.catalogue.youtube_waits_for.lock().unwrap() = Some(waits_for);
    stand.open(search("queen", None), cx).await;
    stand.see("best-0-0", cx).await;
    assert!(!stand.leads_to_youtube(cx));
    let first_row = |window: &mut Window, _: &mut App| window.find("row-1-0").bounds();
    let before = stand.act(cx, first_row);

    youtube_answers.send(()).unwrap();
    cx.run_until_parked();
    assert!(stand.leads_to_youtube(cx));
    assert_eq!(stand.act(cx, first_row), before);
}

#[gpui_kit::test]
async fn a_search_works_when_youtube_does_not(cx: &mut TestAppContext) {
    let stand = Stand::sized(TALL, cx).await;
    stand.youtube_has(&VIDEOS);
    stand.catalogue.is_youtube_down.store(true, Relaxed);
    stand.open(search("queen", None), cx).await;
    stand.see("best-0-0", cx).await;
    assert!(!stand.leads_to_youtube(cx));

    let only_youtube = search("queen", Some(SearchFilter::YouTube));
    stand.open(only_youtube, cx).await;
    stand.see("retry", cx).await;
    stand.catalogue.is_youtube_down.store(false, Relaxed);
    stand.act(cx, |window, cx| window.click("retry", cx));
    stand.see("row-0-1", cx).await;
}

#[gpui_kit::test]
async fn pages_of_youtube_end_when_nothing_new_comes(cx: &mut TestAppContext) {
    let stand = Stand::sized(TALL, cx).await;
    stand.youtube_has(&VIDEOS);
    let only_youtube = search("queen", Some(SearchFilter::YouTube));
    stand.open(only_youtube, cx).await;
    stand.see("row-0-2", cx).await;
    for _ in 0..5 {
        stand.act(cx, |_, _| ());
    }
    let asked = stand.catalogue.asked_youtube_for_more.load(Relaxed);
    assert!((1..=2).contains(&asked), "{asked}");
    stand.act(cx, |window, cx| window.double_click("row-0-1", cx));
    let sent = stand.sent();
    let played = sent.iter().find_map(first_song);
    assert_eq!(played.map(|song| song.id.as_str()), Some(VIDEOS[1]));
}

#[gpui_kit::test]
async fn any_words_lead_to_all_videos_of_youtube(cx: &mut TestAppContext) {
    let stand = Stand::sized(TALL, cx).await;
    stand.youtube_has(&VIDEOS);
    for text in ["🌸 夜", "مرحبا", &"long ".repeat(100)] {
        stand.open(search(text, None), cx).await;
        stand.see("best-0-0", cx).await;
        assert!(stand.leads_to_youtube(cx), "{text}");
        let route = search(text, Some(SearchFilter::YouTube));
        stand.open(route.clone(), cx).await;
        stand.see("row-0-0", cx).await;
        let shown = cx.update(|cx| Desk::of(cx).router.read(cx).route().cloned());
        assert_eq!(shown, Some(route));
    }
}

#[gpui_kit::test]
async fn songs_that_only_youtube_has_are_found(cx: &mut TestAppContext) {
    let stand = Stand::sized(TALL, cx).await;
    stand.youtube_has(&VIDEOS);
    stand.open(search("nothing", None), cx).await;
    stand.see("row-0-0", cx).await;
    assert!(stand.leads_to_youtube(cx));
}

#[gpui_kit::test]
async fn escape_closes_a_menu_that_opened_while_the_search_had_the_keyboard(
    cx: &mut TestAppContext,
) {
    let stand = Stand::sized(TALL, cx).await;
    stand.open(search("queen", None), cx).await;
    stand.press(&["ctrl-k"], cx);
    stand.right_click("row-1-1", cx);
    let menu =
        |cx: &mut TestAppContext| cx.update(|cx| Desk::of(cx).menu.read(cx).shown().is_some());
    assert!(menu(cx));
    stand.press(&["escape"], cx);
    assert!(!menu(cx));
}
