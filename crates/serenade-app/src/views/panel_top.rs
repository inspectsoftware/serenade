use gpui_kit::{Context, FontWeight, Render, Role, TestSupportExt, Window, div, prelude::*};

use super::{
    heart::heart,
    over_video::{LEAST_VIDEO, inside},
    page::names,
    playlist_button::playlist_button,
    title_link::title_link,
    video_frame::{VideoSize, video_frame},
};
use crate::{
    desk::Desk,
    frame::{Frame, PANEL_EDGE, VIDEO_STRIP},
    texts,
    theme::Look,
    ui::{PressExt, Space, TextSize, cover, focus_ring, u},
};

/// The cover or the video of what plays, above the queue.
pub struct PanelTop;

impl PanelTop {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let desk = Desk::of(cx);
        let (playing, household) = (desk.playing.clone(), desk.household.clone());
        cx.observe(&playing, |_, _, cx| cx.notify()).detach();
        cx.observe(&household, |_, _, cx| cx.notify()).detach();
        Self
    }
}

impl Render for PanelTop {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame = Frame::of(window, cx);
        let playing = Desk::of(cx).playing.read(cx);
        let watched = inside(playing.now().watched.as_ref()).cloned();
        let Some(song) = playing.song().cloned() else {
            return div();
        };
        let look = Look::of(cx);
        let (muted, corners) = (look.muted, look.corners(10.0));
        let video = watched.and_then(|watched| {
            let height = frame.panel_video(LEAST_VIDEO / look.scale)?;
            Some(
                div()
                    .h(u(height + VIDEO_STRIP))
                    .child(video_frame(&watched, VideoSize::Panel))
                    .into_any_element(),
            )
        });
        let picture = match (video, frame.panel_cover()) {
            (Some(video), _) => video,
            (None, Some(size)) => div()
                .pt(u(PANEL_EDGE))
                .flex()
                .justify_center()
                .child(
                    div()
                        .id("panel-cover")
                        .role(Role::Button)
                        .aria_label(texts::open_now_playing())
                        .test_support()
                        .tab_index(0)
                        .size(u(size))
                        .rounded(u(corners))
                        .shadow_md()
                        .cursor_pointer()
                        .focus_visible(focus_ring(cx))
                        .on_press(|_, window, cx| Desk::toggle_now_playing(window, cx))
                        .child(cover(song.cover.as_ref(), size, corners, window, cx)),
                )
                .into_any_element(),
            (None, None) => return div(),
        };
        let title = title_link("panel-title", &song, cx);
        let (heart, _) = heart("like-in-panel", &song, cx);
        div().flex_none().child(picture).child(
            div()
                .px(u(PANEL_EDGE))
                .pt(Space::Part)
                .pb(Space::Near)
                .flex()
                .items_center()
                .gap(Space::Tight)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(TextSize::Head)
                                .font_weight(FontWeight::BOLD)
                                .child(title),
                        )
                        .child(names("panel-artist", &song.artists).text_color(muted)),
                )
                .child(heart.size(18.0, 32.0))
                .child(playlist_button("playlist-in-panel", &song).size(18.0, 32.0)),
        )
    }
}
