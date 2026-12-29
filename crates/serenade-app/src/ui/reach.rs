use std::{cell::Cell, rc::Rc};

use gpui_kit::{
    AccessibleAction, AnyElement, App, Bounds, ClickEvent, IntoElement, KeyboardClickEvent, Pixels,
    RenderOnce, SharedString, Window, base::ElementExt, div, prelude::*,
};

use crate::menus;

type Place = Rc<Cell<Bounds<Pixels>>>;

/// Something that the mouse or a finger presses, and that a screen reader presses too when it is
/// scrolled out of sight. GPUI alone would then click on whatever is in its place. An open menu
/// closes, as it does when the mouse presses something outside of it.
pub trait PressExt: StatefulInteractiveElement + Sized {
    fn on_press(self, press: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        on_press_at(self, Place::default(), press)
    }

    /// Always tells where the element is, for menus that open there.
    fn on_press_in_place(
        self,
        press: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
        window: &Window,
    ) -> Self
    where
        Self: ElementExt,
    {
        let place = Place::default();
        let seen = place.clone();
        let element = if window.is_a11y_active() {
            self.on_prepaint(move |bounds, _, _| seen.set(bounds))
        } else {
            self
        };
        on_press_at(element, place, press)
    }
}

impl<E: StatefulInteractiveElement> PressExt for E {}

fn on_press_at<E: StatefulInteractiveElement>(
    element: E,
    place: Place,
    press: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> E {
    let press = Rc::new(press);
    let told = press.clone();
    element
        .on_click(move |event, window, cx| press(event, window, cx))
        .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
            let event = KeyboardClickEvent {
                bounds: place.get(),
                ..Default::default()
            };
            menus::close(window, cx);
            told(&ClickEvent::Keyboard(event), window, cx);
        })
}

#[derive(IntoElement)]
struct UnderTheMouse {
    group: SharedString,
    content: AnyElement,
}

/// Shows this while the mouse is over its group. A screen reader always reaches it.
pub fn under_the_mouse(
    group: impl Into<SharedString>,
    content: impl IntoElement,
) -> impl IntoElement {
    UnderTheMouse {
        group: group.into(),
        content: content.into_any_element(),
    }
}

impl RenderOnce for UnderTheMouse {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let frame = div().child(self.content);
        if window.is_a11y_active() {
            frame
                .opacity(0.0)
                .group_hover(self.group, |shown| shown.opacity(1.0))
        } else {
            frame
                .invisible()
                .group_hover(self.group, |shown| shown.visible())
        }
    }
}
