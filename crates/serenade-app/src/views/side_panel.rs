use gpui_kit::{
    AnyElement, App, Context, Entity, FontWeight, Render, Role, SharedString, TestSupportExt,
    Window, div, prelude::*,
};

use super::{
    lyrics::{IN_SIDE_PANEL, LyricsView},
    queue::QueuePanel,
};
use crate::{
    arrangement::Side,
    desk::Desk,
    frame::SIDE_PANEL,
    texts,
    theme::Look,
    ui::{Icon, IconButton, focus_ring, u},
};

const ROOM_AT_THE_RIGHT: f32 = 18.0;

pub struct SidePanel {
    queue: Entity<QueuePanel>,
    lyrics: Entity<LyricsView>,
}

impl SidePanel {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let arrangement = Desk::of(cx).arrangement.clone();
        cx.observe(&arrangement, |_, _, cx| cx.notify()).detach();
        let lyrics = cx.new(|cx| LyricsView::new(IN_SIDE_PANEL, cx));
        lyrics.update(cx, |lyrics, _| {
            lyrics.fit(SIDE_PANEL - IN_SIDE_PANEL.edge - ROOM_AT_THE_RIGHT);
        });
        Self {
            queue: cx.new(QueuePanel::new),
            lyrics,
        }
    }
}

impl Render for SidePanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let is_queue = Desk::of(cx).arrangement.read(cx).side() != Some(Side::Lyrics);
        if is_queue {
            return self.queue.clone().into_any_element();
        }
        div()
            .id("lyrics-panel")
            .role(Role::Complementary)
            .aria_label(texts::lyrics())
            .size_full()
            .flex()
            .flex_col()
            .test_support()
            .child(head(Side::Lyrics, div().flex_1().into_any_element(), cx))
            .child(div().flex_1().min_h_0().child(self.lyrics.clone()))
            .into_any_element()
    }
}

pub fn head(shown: Side, between: AnyElement, cx: &App) -> impl IntoElement + use<> {
    let tabs = [
        (Side::Queue, "tab-queue", texts::queue_title()),
        (Side::Lyrics, "tab-lyrics", texts::lyrics()),
    ];
    let tabs = tabs.map(|(side, id, label)| tab(side, id, label, side == shown, cx));
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(u(44.0))
        .pl(u(16.0))
        .pr(u(12.0))
        .child(
            div()
                .id("side-tabs")
                .role(Role::TabList)
                .flex()
                .flex_none()
                .gap(u(4.0))
                .children(tabs),
        )
        .child(between)
        .child(
            IconButton::new("close-side", Icon::Close, texts::close())
                .press(move |_, window, cx| Desk::toggle_side(shown, window, cx)),
        )
}

fn tab(side: Side, id: &'static str, label: SharedString, is_shown: bool, cx: &App) -> AnyElement {
    let look = Look::of(cx);
    let (text, muted) = (look.text, look.muted);
    div()
        .id(id)
        .role(Role::Tab)
        .aria_label(label.clone())
        .aria_selected(is_shown)
        .tab_index(0)
        .px(u(6.0))
        .py(u(3.0))
        .rounded(u(look.corners(6.0)))
        .text_size(u(15.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(if is_shown { text } else { muted.opacity(0.85) })
        .cursor_pointer()
        .hover(move |tab| tab.text_color(text))
        .focus_visible(focus_ring(cx))
        .on_click(move |_, window, cx| {
            if !is_shown {
                Desk::toggle_side(side, window, cx);
            }
        })
        .child(label)
        .test_support()
        .into_any_element()
}
