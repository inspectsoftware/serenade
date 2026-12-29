use gpui_kit::{
    App, Context, FocusHandle, FontWeight, KeyDownEvent, Render, Role, TestSupportExt, Window, div,
    prelude::*,
};
use serenade_core::{brand, settings::WhenClosed};

use crate::{
    desk::Desk,
    main_window, texts,
    theme::Look,
    ui::{Button, u},
};

/// Asks once what closing the window means for the music.
pub struct CloseQuestion {
    focus: FocusHandle,
}

impl CloseQuestion {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
        }
    }

    pub fn take_focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus, cx);
    }
}

pub fn is_open(cx: &App) -> bool {
    Desk::of(cx).arrangement.read(cx).asks_about_closing
}

pub fn leave(window: &mut Window, cx: &mut App) {
    Desk::arrange(cx, |arrangement| arrangement.asks_about_closing = false);
    Desk::rest_focus(window, cx);
}

fn answer(when_closed: WhenClosed, window: &mut Window, cx: &mut App) {
    leave(window, cx);
    Desk::change_settings(cx, |settings| settings.when_closed = Some(when_closed));
    if main_window::may_close(window, cx) {
        window.remove_window();
    }
}

impl Render for CloseQuestion {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = Look::of(cx);
        let (panel, base, muted) = (look.raised, look.base, look.muted);
        let (line, corners) = (look.text.opacity(0.12), look.corners(14.0));
        let card = div()
            .id("close-question")
            .role(Role::Dialog)
            .aria_label(texts::keep_playing_title())
            .aria_description(texts::keep_playing_text(brand::NAME))
            .on_key_down(|event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "enter" {
                    answer(WhenClosed::Tray, window, cx);
                }
            })
            .w(u(440.0))
            .max_w_full()
            .p(u(22.0))
            .flex()
            .flex_col()
            .gap(u(12.0))
            .rounded(u(corners))
            .bg(panel)
            .border_1()
            .border_color(line)
            .shadow_lg()
            .child(
                div()
                    .text_size(u(19.0))
                    .font_weight(FontWeight::BOLD)
                    .child(texts::keep_playing_title()),
            )
            .child(div().child(texts::keep_playing_text(brand::NAME)))
            .child(
                div()
                    .text_size(u(13.0))
                    .text_color(muted)
                    .child(texts::keep_playing_later()),
            )
            .child(
                div()
                    .mt(u(6.0))
                    .flex()
                    .flex_wrap()
                    .gap(u(8.0))
                    .child(
                        Button::new("keep-playing", texts::keep_playing())
                            .main()
                            .press(|_, window, cx| answer(WhenClosed::Tray, window, cx)),
                    )
                    .child(
                        Button::new("quit-instead", texts::quit_instead())
                            .press(|_, window, cx| answer(WhenClosed::Quit, window, cx)),
                    ),
            )
            .test_support()
            .track_focus(&self.focus);
        div()
            .absolute()
            .inset_0()
            .occlude()
            .p(u(24.0))
            .flex()
            .items_center()
            .justify_center()
            .bg(base.opacity(0.7))
            .child(card)
    }
}
