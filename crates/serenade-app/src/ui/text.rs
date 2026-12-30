use gpui_kit::{
    AnyElement, App, ClickEvent, Div, ElementId, Role, SharedString, Stateful, TestSupportExt,
    Text, Toggled, Window, div, prelude::*,
};

use super::{ControlExt, EdgeExt, PressExt, Space, TextSize, focus_ring, u};
use crate::theme::Look;

/// Text that a screen reader can find, which plain strings are not.
pub fn prose(text: impl Into<SharedString>) -> Text {
    let text = text.into();
    Text::new(ElementId::Name(text.clone()), text)
}

pub fn heading(text: impl Into<SharedString>) -> Stateful<Div> {
    let text = text.into();
    div()
        .id(ElementId::Name(text.clone()))
        .role(Role::Heading)
        .aria_label(text.clone())
        .child(text)
}

pub fn link_text(
    id: impl Into<ElementId>,
    text: SharedString,
    act: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    pressable_text(Role::Link, id, text.clone(), text, act, cx)
}

/// A link whose text does not say by itself where it leads.
pub fn link_told_as(
    told: SharedString,
    id: impl Into<ElementId>,
    text: SharedString,
    act: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    pressable_text(Role::Link, id, text, told, act, cx)
}

/// Looks like a link, but does something here instead of leading to a page.
pub fn text_button(
    told: SharedString,
    id: impl Into<ElementId>,
    text: SharedString,
    act: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    pressable_text(Role::Button, id, text, told, act, cx)
}

fn pressable_text(
    role: Role,
    id: impl Into<ElementId>,
    text: SharedString,
    told: SharedString,
    act: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let colour = Look::of(cx).text;
    div()
        .id(id)
        .role(role)
        .aria_label(told)
        .tab_index(0)
        .rounded(u(3.0))
        .cursor_pointer()
        .hover(move |link| link.text_color(colour).underline())
        .focus_visible(focus_ring(cx))
        .on_press(move |event, window, cx| {
            cx.stop_propagation();
            act(event, window, cx);
        })
        .child(div().truncate().child(text))
        .test_support()
        .followed()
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
        .px(Space::Part)
        .flex()
        .items_center()
        .rounded(u(look.corners(8.0)))
        .bg(ground)
        .when(!is_on, |chip| chip.edged(look))
        .text_color(colour)
        .text_size(TextSize::Note)
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(move |chip| chip.bg(ground.opacity(0.85)))
        .active(move |chip| chip.bg(ground.opacity(0.7)))
        .focus_visible(focus_ring(cx))
        .on_press(act)
        .child(label)
        .test_support()
        .followed()
        .into_any_element()
}
