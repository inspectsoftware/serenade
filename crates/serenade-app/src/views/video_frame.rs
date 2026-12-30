use gpui_kit::{AnyElement, App, FontWeight, Role, TestSupportExt, canvas, div, prelude::*};
use serenade_core::brand;
use serenade_player::{Command, Stands, Watched};

use super::over_video;
use crate::{
    desk::Desk,
    frame::VIDEO_STRIP,
    texts,
    ui::{Icon, IconButton, Space, prose, u},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoSize {
    Large,
    Corner,
    /// Above the queue, where the title already stands below it.
    Panel,
}

/// The room for the video, which is a window of the helper, and the buttons below it.
pub fn video_frame(watched: &Watched, size: VideoSize) -> AnyElement {
    let title = watched.song.title.clone();
    let (resize, resize_label) = match size {
        VideoSize::Large => (Icon::Down, texts::shrink_video()),
        VideoSize::Corner | VideoSize::Panel => (Icon::Fill, texts::enlarge_video()),
    };
    let strip = div()
        .flex_none()
        .h(u(VIDEO_STRIP))
        .pl(Space::Part)
        .flex()
        .items_center()
        .gap(Space::Tight)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .when(size != VideoSize::Panel, |place| {
                    place.child(prose(title.clone()))
                }),
        )
        .child(
            IconButton::new("resize-video", resize, resize_label)
                .size(16.0, 30.0)
                .press(|_, window, cx| Desk::toggle_now_playing(window, cx)),
        )
        .child(
            IconButton::new("free-video", Icon::Mini, texts::video_in_own_window())
                .size(16.0, 30.0)
                .press(|_, _, cx| Desk::play(cx, Command::StandVideo(Stands::OwnWindow))),
        )
        .child(
            IconButton::new("close-video", Icon::Close, texts::close_video())
                .size(16.0, 30.0)
                .press(|_, _, cx| Desk::play(cx, Command::CloseVideo)),
        );
    let room = canvas(
        |bounds, _, _| bounds,
        |_, bounds, window, cx| over_video::give_room(bounds, window, cx),
    );
    div()
        .id("video-frame")
        .role(Role::Group)
        .aria_label(texts::video_shown(title))
        .test_support()
        .size_full()
        .flex()
        .flex_col()
        .child(
            div()
                .id("video-room")
                .test_support()
                .flex_1()
                .min_h_0()
                .bg(gpui_kit::black())
                .child(room.size_full()),
        )
        .child(strip)
        .into_any_element()
}

/// Opens the video of what plays. While one is open, closes it or brings it back.
pub fn video_button(cx: &App) -> Option<IconButton> {
    let playing = Desk::of(cx).playing.read(cx);
    let song = playing.song()?.clone();
    let stands = playing.now().watched.as_ref().map(|it| it.stands);
    let button = |label| IconButton::new("video", Icon::Video, label).on(stands.is_some());
    Some(match stands {
        None => button(texts::watch_video()).press(move |_, _, cx| Desk::watch(&song, cx)),
        Some(Stands::Inside) => {
            button(texts::close_video()).press(|_, _, cx| Desk::play(cx, Command::CloseVideo))
        }
        Some(Stands::OwnWindow) => button(texts::video_back_inside(brand::NAME))
            .press(|_, _, cx| Desk::play(cx, Command::StandVideo(Stands::Inside))),
    })
}

/// Closes a video that would go away together with the window it is in.
pub fn close_video_inside(cx: &mut App) {
    let watched = &Desk::of(cx).playing.read(cx).now().watched;
    if over_video::inside(watched.as_ref()).is_some() {
        Desk::play(cx, Command::CloseVideo);
    }
}
