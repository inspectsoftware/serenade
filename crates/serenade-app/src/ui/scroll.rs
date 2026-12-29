use std::rc::Rc;

use gpui_kit::{
    App, Div, KeyDownEvent, Pixels, ScrollHandle, Stateful, Window,
    base::{A11yDisabledExt, Scrollbar, ScrollbarAxis},
    point,
    prelude::*,
    px,
};

const KEY_STEP: f32 = 48.0;
/// The part of a page that stays in sight after it was turned.
const KEPT_OF_PAGE: f32 = 48.0;

pub trait ControlExt: A11yDisabledExt + Sized {
    /// Lets the scroll areas around this control follow the keyboard to it.
    fn followed(self) -> Self::Output {
        self.a11y_disabled(false)
    }
}

impl<E: A11yDisabledExt> ControlExt for E {}

/// Lets an area scroll up and down, also with the keys and to the control that has the focus.
pub fn scrolling(
    area: Stateful<Div>,
    name: &'static str,
    window: &mut Window,
    cx: &mut App,
) -> Stateful<Div> {
    let handle = window.use_keyed_state(name, cx, |_, _| ScrollHandle::new());
    let handle = handle.read(cx).clone();
    let turned = handle.clone();
    let area = area.overflow_y_scroll().track_scroll(&handle).on_key_down(
        move |event: &KeyDownEvent, window, cx| {
            let Some(down) = way_of(event, turned.bounds().size.height) else {
                return;
            };
            let now = turned.offset();
            let next = (now.y - down).clamp(-turned.max_offset().y, px(0.0));
            if next != now.y {
                turned.set_offset(point(now.x, next));
                cx.stop_propagation();
                window.refresh();
            }
        },
    );
    Scrollbar::bind_scroll_parent(area, Rc::new(handle), ScrollbarAxis::Vertical)
}

pub fn scrolling_sideways(area: Stateful<Div>, handle: &ScrollHandle) -> Stateful<Div> {
    let area = area
        .overflow_x_scroll()
        .restrict_scroll_to_axis()
        .track_scroll(handle);
    Scrollbar::bind_scroll_parent(area, Rc::new(handle.clone()), ScrollbarAxis::Horizontal)
}

fn way_of(event: &KeyDownEvent, page: Pixels) -> Option<Pixels> {
    if event.keystroke.modifiers.modified() {
        return None;
    }
    let page = (page - px(KEPT_OF_PAGE)).max(px(KEY_STEP));
    match event.keystroke.key.as_str() {
        "down" => Some(px(KEY_STEP)),
        "up" => Some(px(-KEY_STEP)),
        "pagedown" => Some(page),
        "pageup" => Some(-page),
        "end" => Some(Pixels::MAX),
        "home" => Some(Pixels::MIN),
        _ => None,
    }
}
