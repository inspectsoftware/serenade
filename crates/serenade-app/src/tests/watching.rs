use serenade_core::helper::VideoPlace;
use serenade_player::{Stands, Watched};

use super::*;
use crate::{
    arrangement::{Dialog, Side},
    menus,
    views::{dialog, over_video::LEAST_VIDEO},
};

const IDS: [&str; 2] = ["aaaaaaaaaaa", "bbbbbbbbbbb"];
const FILM: &str = "vvvvvvvvvvv";

impl Stand {
    pub fn show_video(&self, stands: Option<Stands>, cx: &mut TestAppContext) {
        let watched = stands.map(|stands| Watched {
            song: Arc::new(song(FILM)),
            stands,
        });
        self.view.send_modify(|view| view.now.watched = watched);
        cx.run_until_parked();
    }

    /// The last place that the video was given.
    fn place(&self, cx: &mut TestAppContext) -> Option<VideoPlace> {
        self.act(cx, |_, _| ());
        let sent = self.sent().into_iter().rev();
        let mut places = sent.filter_map(|command| match command {
            Command::PlaceVideo(place) => Some(place),
            _ => None,
        });
        places.next()
    }

    fn place_inside(&self, cx: &mut TestAppContext) -> ([i32; 4], Vec<[i32; 4]>) {
        match self.place(cx) {
            Some(VideoPlace::Inside { at, holes, .. }) => (at, holes),
            other => panic!("the video is not inside: {other:?}"),
        }
    }

    fn real(&self, id: &'static str, cx: &mut TestAppContext) -> [i32; 4] {
        self.act(cx, |window, _| {
            let bounds = window.find(id).bounds();
            let scale = window.scale_factor();
            let (start, end) = (bounds.origin, bounds.bottom_right());
            [start.x, start.y, end.x, end.y].map(|edge| (f32::from(edge) * scale).round() as i32)
        })
    }

    fn fills_window(cx: &mut TestAppContext) -> bool {
        cx.update(|cx| Desk::of(cx).arrangement.read(cx).fills_window())
    }
}

fn size([left, top, right, bottom]: [i32; 4]) -> [i32; 2] {
    [right - left, bottom - top]
}

#[gpui_kit::test]
async fn a_video_fills_the_window_and_shrinks_to_a_corner(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.queue(&IDS, cx);
    stand.show_video(Some(Stands::Inside), cx);
    let (large, holes) = stand.place_inside(cx);
    assert!(Stand::fills_window(cx) && holes.is_empty());
    assert_eq!(large, stand.real("video-room", cx));
    assert_eq!(
        stand.place(cx),
        None,
        "a place that did not change is not told"
    );

    stand.click_on("resize-video", cx);
    let (small, _) = stand.place_inside(cx);
    assert!(!Stand::fills_window(cx));
    assert!(size(small)[0] < size(large)[0]);
    let queue = stand.real("queue-panel", cx);
    assert!(small[0] == queue[0] && small[2] == queue[2] && small[3] < queue[1]);

    stand.act(cx, |window, cx| Desk::toggle_side(Side::Queue, window, cx));
    let (corner, _) = stand.place_inside(cx);
    let footer = stand.real("playing-cover", cx);
    assert!(corner[3] < footer[1], "{corner:?} lies over the footer");
    stand.act(cx, |window, cx| Desk::toggle_side(Side::Queue, window, cx));
    let (beside, _) = stand.place_inside(cx);
    assert_eq!(beside, small);

    stand.click_on("resize-video", cx);
    assert_eq!(stand.place_inside(cx).0, large);
    cx.update(|cx| router::open(Route::Library(Part::Songs), cx));
    cx.run_until_parked();
    assert_eq!(stand.place_inside(cx).0, beside);

    stand.click_on("free-video", cx);
    let sent = stand.sent();
    assert!(sent.contains(&Command::StandVideo(Stands::OwnWindow)));
    stand.show_video(Some(Stands::OwnWindow), cx);
    assert!(!stand.has("video-frame", cx));
    stand.click_on("video", cx);
    let back = [Command::StandVideo(Stands::Inside)];
    assert_eq!(stand.sent(), back);
    stand.show_video(Some(Stands::Inside), cx);
    assert_eq!(stand.place_inside(cx).0, large);

    stand.click_on("close-video", cx);
    let sent = stand.sent();
    assert_eq!(sent.last(), Some(&Command::CloseVideo));
    stand.show_video(None, cx);
    assert!(!Stand::fills_window(cx) && !stand.has("video-frame", cx));
}

#[gpui_kit::test]
async fn what_lies_over_the_video_stays_visible(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.queue(&IDS, cx);
    stand.show_video(Some(Stands::Inside), cx);
    stand.place_inside(cx);

    cx.update(|cx| Notice::news("A long time ago").show(cx));
    cx.run_until_parked();
    let (_, holes) = stand.place_inside(cx);
    assert_eq!(holes, [stand.real("notice", cx)]);
    stand.click_on("close-notice", cx);
    assert!(stand.place_inside(cx).1.is_empty());

    stand.act(cx, |window, cx| {
        let at = window.find("video-room").bounds().center();
        menus::show("Menu".into(), at, window, cx, |menu, window, cx| {
            menus::for_song(menu, &song(FILM), window, cx)
        });
    });
    let (room, holes) = stand.place_inside(cx);
    let [menu] = holes[..] else {
        panic!("one menu, but {holes:?}");
    };
    assert!(size(menu)[0] > 100 && size(menu)[1] > 100 && menu[0] >= room[0]);
    stand.act(cx, menus::close);
    assert!(stand.place_inside(cx).1.is_empty());

    stand.press(&["ctrl-k"], cx);
    stand.act(cx, |window, cx| window.input("mq", cx));
    stand.see("choices", cx).await;
    cx.update(|cx| Look::change(cx, |wishes| wishes.windows.text_scale = 1.5));
    cx.run_until_parked();
    let (_, holes) = stand.place_inside(cx);
    assert_eq!(holes, [stand.real("choices", cx)]);
}

#[gpui_kit::test]
async fn a_dialog_hides_and_pauses_the_video(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.queue(&IDS, cx);
    stand.show_video(Some(Stands::Inside), cx);
    let (at, _) = stand.place_inside(cx);
    cx.update(|cx| dialog::show(Dialog::CloseQuestion, cx));
    cx.run_until_parked();
    stand.act(cx, |_, _| ());
    let sent = stand.sent();
    assert!(sent.contains(&Command::Pause), "{sent:?}");
    let hidden = Command::PlaceVideo(VideoPlace::Hidden);
    assert_eq!(sent.last(), Some(&hidden), "{sent:?}");
    stand.act(cx, dialog::leave);
    assert_eq!(stand.place_inside(cx).0, at);
}

#[gpui_kit::test]
async fn a_video_is_never_smaller_than_youtube_allows(cx: &mut TestAppContext) {
    for percent in [80.0, 100.0, 150.0] {
        for width in [760.0, 1096.0, 1920.0] {
            let stand = Stand::sized([width, 520.0], cx).await;
            stand.queue(&IDS, cx);
            cx.update(|cx| {
                Look::change(cx, |wishes| wishes.windows.text_scale = percent / 100.0);
            });
            stand.show_video(Some(Stands::Inside), cx);
            for side in [None, Some(Side::Queue)] {
                stand.act(cx, |window, cx| {
                    Desk::arrange(cx, |arrangement| {
                        arrangement.fill_window(false);
                        if let Some(side) = side {
                            arrangement.open(side);
                        }
                    });
                    window.refresh();
                });
                stand.act(cx, |_, _| ());
                let (scale, ends) = stand.act(cx, |window, _| {
                    (window.scale_factor(), window.viewport_size())
                });
                let room = stand.real("video-room", cx);
                let least = (LEAST_VIDEO * scale) as i32 - 1;
                let [wide, high] = size(room);
                let what = format!("{width} at {percent} %, {side:?}: {room:?}");
                assert!(wide >= least && high >= least, "{what}");
                assert!(room[0] >= 0 && room[1] >= 0, "{what}");
                assert!(room[2] as f32 <= f32::from(ends.width) * scale, "{what}");
            }
            let sent = stand.sent();
            let moved_out = sent.contains(&Command::StandVideo(Stands::OwnWindow));
            assert!(!moved_out, "{width} at {percent} %");
            cx.update_window(stand.window, |_, window, _| window.remove_window())
                .unwrap();
        }
    }
}

#[gpui_kit::test]
async fn a_video_opens_where_the_listener_wants_it(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    let film = Song {
        kind: SongKind::Video,
        ..song(FILM)
    };
    let stands = |cx: &mut TestAppContext| {
        cx.update(|cx| Desk::watch(&film, cx));
        let sent = stand.sent();
        let opened = sent.into_iter().find_map(|command| match command {
            Command::OpenVideo { stands, of, .. } => Some((stands, of)),
            _ => None,
        });
        opened.unwrap()
    };
    assert_eq!(stands(cx), (Stands::Inside, film.id.clone()));
    cx.update(|cx| {
        Desk::change_settings(cx, |settings| settings.videos_in_own_window = true);
    });
    assert_eq!(stands(cx).0, Stands::OwnWindow);
}

#[gpui_kit::test]
async fn a_video_closes_before_its_window_goes(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.queue(&IDS, cx);
    stand.show_video(Some(Stands::Inside), cx);
    stand.sent();
    stand.act(cx, crate::main_window::hide);
    assert!(stand.sent().contains(&Command::CloseVideo));
}

#[gpui_kit::test]
async fn the_keyboard_comes_back_with_a_click_beside_the_video(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.queue(&IDS, cx);
    stand.show_video(Some(Stands::Inside), cx);
    stand.sent();
    stand.click_on("next", cx);
    let expected = [Command::LeaveVideoKeyboard, Command::Next];
    let sent = stand.sent();
    let sent: Vec<_> = sent
        .into_iter()
        .filter(|command| !matches!(command, Command::PlaceVideo(_)))
        .collect();
    assert_eq!(sent, expected);
}
