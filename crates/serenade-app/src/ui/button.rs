use std::rc::Rc;

use gpui_kit::{
    AnyElement, App, ClickEvent, Div, ElementId, Role, SharedString, Stateful, TestSupportExt,
    Toggled, Window, base::A11yDisabledExt, div, prelude::*,
};

use super::{ControlExt, EdgeExt, Icon, PressExt, Space, TextSize, focus_ring, icon, u};
use crate::theme::Look;

type Press = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub const FADED: f32 = 0.45;

#[derive(IntoElement)]
pub struct IconButton {
    id: ElementId,
    icon: Icon,
    label: SharedString,
    told: Option<SharedString>,
    size: f32,
    room: f32,
    is_on: Option<bool>,
    is_main: bool,
    is_tab_stop: bool,
    is_off_because: Option<SharedString>,
    press: Option<Press>,
}

#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    icon: Option<Icon>,
    label: SharedString,
    told: Option<SharedString>,
    is_main: bool,
    is_short: bool,
    is_off_because: Option<SharedString>,
    press: Option<Press>,
}

impl IconButton {
    pub fn new(id: impl Into<ElementId>, icon: Icon, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            icon,
            label: label.into(),
            told: None,
            size: 18.0,
            room: 32.0,
            is_on: None,
            is_main: false,
            is_tab_stop: true,
            is_off_because: None,
            press: None,
        }
    }

    pub fn size(mut self, icon: f32, room: f32) -> Self {
        (self.size, self.room) = (icon, room);
        self
    }

    pub fn main(mut self) -> Self {
        self.is_main = true;
        self
    }

    /// Names the button for somebody who does not see what it belongs to.
    pub fn told_as(mut self, told: SharedString) -> Self {
        self.told = Some(told);
        self
    }

    pub fn without_tab_stop(mut self) -> Self {
        self.is_tab_stop = false;
        self
    }

    pub fn on(mut self, is_on: bool) -> Self {
        self.is_on = Some(is_on);
        self
    }

    pub fn off_because(mut self, reason: Option<SharedString>) -> Self {
        self.is_off_because = reason;
        self
    }

    pub fn press(mut self, act: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.press = Some(Rc::new(act));
        self
    }
}

impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            icon: None,
            label: label.into(),
            told: None,
            is_main: false,
            is_short: false,
            is_off_because: None,
            press: None,
        }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Names the button for somebody who does not see what it belongs to.
    pub fn told_as(mut self, told: SharedString) -> Self {
        self.told = Some(told);
        self
    }

    pub fn main(mut self) -> Self {
        self.is_main = true;
        self
    }

    /// Leaves only the icon where there is no room for the words.
    pub fn short(mut self, is_short: bool) -> Self {
        self.is_short = is_short;
        self
    }

    pub fn off_because(mut self, reason: Option<SharedString>) -> Self {
        self.is_off_because = reason;
        self
    }

    pub fn press(mut self, act: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.press = Some(Rc::new(act));
        self
    }
}

impl RenderOnce for IconButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let look = Look::of(cx);
        let (raised, accent, on_accent) = (look.raised, look.accent, look.on_accent);
        let is_on = self.is_on.unwrap_or(false);
        let colour = match (self.is_main, is_on) {
            (true, _) => on_accent,
            (false, true) => accent,
            (false, false) => look.muted,
        };
        let text = look.text;
        let tip = self.is_off_because.clone().unwrap_or(self.label.clone());
        let label = self.told.unwrap_or(self.label);
        let button = div()
            .id(self.id)
            .size(u(self.room))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .text_color(colour)
            .when(self.is_main, |button| button.bg(accent))
            .when_some(self.is_on, |button, is_on| {
                button.aria_toggled(if is_on { Toggled::True } else { Toggled::False })
            })
            .when(
                self.is_tab_stop && self.is_off_because.is_none(),
                |button| button.tab_index(0),
            )
            .child(icon(self.icon, self.size).text_color(colour));
        let hover = move |button: Stateful<Div>| {
            if self.is_main {
                button
                    .hover(move |style| style.bg(accent.opacity(0.9)))
                    .active(move |style| style.bg(accent.opacity(0.8)))
            } else {
                button
                    .hover(move |style| style.bg(raised.opacity(0.6)).text_color(text))
                    .active(move |style| style.bg(raised.opacity(0.85)))
            }
        };
        let pressing = Pressing {
            label,
            tip,
            is_off: self.is_off_because.is_some(),
            press: self.press,
        };
        pressing.on(button, hover, window, cx)
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let look = Look::of(cx);
        let (raised, accent) = (look.raised, look.accent);
        let (ground, colour) = if self.is_main {
            (accent, look.on_accent)
        } else {
            (raised, look.text)
        };
        let is_short = self.is_short && self.icon.is_some();
        let tip = self.is_off_because.clone();
        let tip = tip.or_else(|| is_short.then(|| self.label.clone()));
        let button = div()
            .id(self.id)
            .h(u(36.0))
            .px(u(if is_short { 10.0 } else { 16.0 }))
            .max_w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap(Space::Near)
            .rounded_full()
            .bg(ground)
            .when(!self.is_main, |button| button.edged(look))
            .text_color(colour)
            .text_size(TextSize::Body)
            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
            .when_some(self.icon, |button, name| {
                button.child(icon(name, 16.0).text_color(colour))
            })
            .when(self.is_off_because.is_none(), |button| button.tab_index(0))
            .when(!is_short, |button| {
                button.child(div().min_w_0().truncate().child(self.label.clone()))
            });
        let hover = move |button: Stateful<Div>| {
            button
                .hover(move |style| style.bg(ground.opacity(0.85)))
                .active(move |style| style.bg(ground.opacity(0.7)))
        };
        let pressing = Pressing {
            label: self.told.unwrap_or(self.label),
            tip: tip.unwrap_or_default(),
            is_off: self.is_off_because.is_some(),
            press: self.press,
        };
        pressing.on(button, hover, window, cx)
    }
}

struct Pressing {
    label: SharedString,
    tip: SharedString,
    is_off: bool,
    press: Option<Press>,
}

impl Pressing {
    fn on(
        self,
        button: Stateful<Div>,
        hover: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
        window: &Window,
        cx: &App,
    ) -> AnyElement {
        let tip = self.tip;
        let button = button
            .role(Role::Button)
            .aria_label(self.label)
            .when(!tip.is_empty(), |button| {
                button.tooltip(super::tip(tip.clone()))
            });
        if self.is_off {
            return button
                .opacity(FADED)
                .aria_description(tip)
                .test_support()
                .a11y_disabled(true)
                .into_any_element();
        }
        hover(button)
            .cursor_pointer()
            .focus_visible(focus_ring(cx))
            .when_some(self.press, |button, press| {
                let press = move |event: &ClickEvent, window: &mut Window, cx: &mut App| {
                    cx.stop_propagation();
                    press(event, window, cx);
                };
                button.on_press_in_place(press, window)
            })
            .test_support()
            .followed()
            .into_any_element()
    }
}
