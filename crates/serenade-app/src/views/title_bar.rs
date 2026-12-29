use gpui_kit::{
    App, Context, Div, Entity, FontWeight, MouseButton, Render, Window, component::TitleBar, div,
    prelude::*, transparent_black,
};
use serenade_core::brand;

use super::{
    account::{account_button, private_chip},
    search::SearchBox,
    window_buttons::window_buttons,
};
use crate::{
    desk::Desk,
    frame::{Frame, SIDEBAR, TITLE_BAR},
    texts,
    ui::{Icon, IconButton, u},
};

pub struct TopBar {
    pub search: Entity<SearchBox>,
}

impl TopBar {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let router = Desk::of(cx).router.clone();
        cx.observe(&router, |_, _, cx| cx.notify()).detach();
        let arrangement = Desk::of(cx).arrangement.clone();
        cx.observe(&arrangement, |_, _, cx| cx.notify()).detach();
        let household = Desk::of(cx).household.clone();
        cx.observe(&household, |_, _, cx| cx.notify()).detach();
        let preferences = Desk::of(cx).preferences.clone();
        cx.observe(&preferences, |_, _, cx| cx.notify()).detach();
        Self {
            search: cx.new(|cx| SearchBox::new(window, cx)),
        }
    }
}

impl Render for TopBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if Desk::of(cx).arrangement.read(cx).fills_window() {
            let back = IconButton::new("leave-now-playing", Icon::Down, texts::back_to_pages())
                .press(|_, window, cx| Desk::toggle_now_playing(window, cx));
            let back = div()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(back);
            return bar(back, window, cx);
        }
        let is_wide = Frame::of(window, cx).has_wide_sidebar;
        let router = Desk::of(cx).router.read(cx);
        let (can_go_back, can_go_forward) = (router.can_go_back(), router.can_go_forward());
        let start = div()
            .flex()
            .flex_none()
            .items_center()
            .when(is_wide, |start| start.w(u(SIDEBAR - 10.0)))
            .when(is_wide, |start| {
                start.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .pl(u(12.0))
                        .text_size(u(17.0))
                        .font_weight(FontWeight::BOLD)
                        .child(brand::NAME),
                )
            })
            .child(
                IconButton::new("back", Icon::Back, texts::back())
                    .off_because((!can_go_back).then(texts::nothing_before))
                    .press(|_, _, cx| {
                        let router = Desk::of(cx).router.clone();
                        router.update(cx, |router, cx| router.back(cx));
                    }),
            )
            .child(
                IconButton::new("forward", Icon::Forward, texts::forward())
                    .off_because((!can_go_forward).then(texts::nothing_after))
                    .press(|_, _, cx| {
                        let router = Desk::of(cx).router.clone();
                        router.update(cx, |router, cx| router.forward(cx));
                    }),
            );
        let end = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(u(10.0))
            .pr(u(10.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(private_chip(cx))
            .child(account_button(window, cx));
        bar(
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(u(10.0))
                .child(start.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()))
                .child(self.search.clone())
                .child(div().flex_1())
                .child(end),
            window,
            cx,
        )
    }
}

pub fn bar(content: impl IntoElement, window: &Window, cx: &App) -> Div {
    let moves_window = TitleBar::new()
        .window_controls(false)
        .h(u(TITLE_BAR))
        .pl(u(10.0))
        .border_b_0()
        .bg(transparent_black())
        .child(content);
    div()
        .flex_none()
        .flex()
        .h(u(TITLE_BAR))
        .child(div().flex_1().min_w_0().child(moves_window))
        .children(window_buttons(window, cx))
}
