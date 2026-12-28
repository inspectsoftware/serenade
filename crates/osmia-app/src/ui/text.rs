use gpui_kit::{
    AnyElement, App, ClickEvent, ElementId, Role, SharedString, TestSupportExt, Toggled, Window,
    div, prelude::*,
};

use super::{focus_ring, u};
use crate::theme::Look;

pub fn link_text(
    id: impl Into<ElementId>,
    text: SharedString,
    act: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let colour = Look::of(cx).text;
    div()
        .id(id)
        .role(Role::Link)
        .aria_label(text.clone())
        .tab_index(0)
        .rounded(u(3.0))
        .cursor_pointer()
        .hover(move |link| link.text_color(colour).underline())
        .focus_visible(focus_ring(cx))
        .on_click(move |event, window, cx| {
            cx.stop_propagation();
            act(event, window, cx);
        })
        .child(div().truncate().child(text))
        .test_support()
        .into_any_element()
}

pub fn chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    is_on: bool,
    act: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let look = Look::of(cx);
    let label = label.into();
    let (ground, colour) = if is_on {
        (look.accent, look.on_accent)
    } else {
        (look.raised, look.text)
    };
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .aria_toggled(if is_on { Toggled::True } else { Toggled::False })
        .tab_index(0)
        .flex_none()
        .h(u(32.0))
        .px(u(14.0))
        .flex()
        .items_center()
        .rounded(u(look.corners(8.0)))
        .bg(ground)
        .text_color(colour)
        .text_size(u(13.0))
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(move |chip| chip.bg(ground.opacity(0.85)))
        .active(move |chip| chip.bg(ground.opacity(0.7)))
        .focus_visible(focus_ring(cx))
        .on_click(act)
        .child(label)
        .test_support()
        .into_any_element()
}
