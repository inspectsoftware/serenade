use gpui_kit::{
    Context, Entity, FontWeight, Render, Role, SharedString, TestSupportExt, Window, div,
    prelude::*, relative,
};
use serenade_core::catalogue::PageLink;

use super::{
    lyrics::{IN_FULL_WINDOW, LyricsView},
    page::names,
};
use crate::{
    desk::Desk,
    frame::FullWindow,
    router::{self, Route},
    texts,
    theme::Look,
    ui::{Space, TextSize, cover, heading, link_text, prose, u},
};

pub struct NowPlaying {
    lyrics: Entity<LyricsView>,
}

impl NowPlaying {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let playing = Desk::of(cx).playing.clone();
        cx.observe(&playing, |_, _, cx| cx.notify()).detach();
        Self {
            lyrics: cx.new(|cx| LyricsView::new(IN_FULL_WINDOW, cx)),
        }
    }
}

impl Render for NowPlaying {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let room = FullWindow::of(window, cx);
        self.lyrics.update(cx, |lyrics, _| {
            lyrics.fit(room.words - 2.0 * IN_FULL_WINDOW.edge)
        });
        let song = Desk::of(cx).playing.read(cx).song().cloned();
        let look = Look::of(cx);
        let (muted, corners) = (look.muted, look.corners(16.0));
        let picture = song.as_ref().and_then(|song| song.cover.clone());
        let picture = cover(picture.as_ref(), room.cover, corners, window, cx);
        let about = song.map(|song| {
            let album = song.album.clone().map(|album| {
                let name: SharedString = album.name.into();
                match album.page {
                    Some(id) => link_text(
                        "full-album",
                        name,
                        move |_, _, cx| {
                            let link = PageLink {
                                id: id.clone(),
                                params: None,
                            };
                            router::open(Route::from(link), cx);
                        },
                        cx,
                    ),
                    None => div().truncate().child(prose(name)).into_any_element(),
                }
            });
            div()
                .mt(Space::Block)
                .child(
                    div()
                        .text_size(room.title)
                        .line_height(relative(1.12))
                        .font_weight(FontWeight::BOLD)
                        .line_clamp(room.title_lines)
                        .text_ellipsis()
                        .child(heading(song.title.clone())),
                )
                .child(
                    div()
                        .mt(Space::Close)
                        .text_size(TextSize::Strong)
                        .text_color(muted)
                        .child(names("full-artist", &song.artists))
                        .children(album),
                )
        });
        div()
            .id("now-playing")
            .role(Role::Main)
            .aria_label(texts::now_playing_title())
            .test_support()
            .size_full()
            .flex()
            .child(
                div()
                    .flex_none()
                    .w(u(room.column))
                    .pl(u(room.edge))
                    .h_full()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .child(
                        div()
                            .w(u(room.cover))
                            .child(
                                div()
                                    .id("large-cover")
                                    .test_support()
                                    .size(u(room.cover))
                                    .rounded(u(corners))
                                    .shadow_xl()
                                    .child(picture),
                            )
                            .children(about),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .pr(u(room.edge * 0.5))
                    .child(self.lyrics.clone()),
            )
    }
}
