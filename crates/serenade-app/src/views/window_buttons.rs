use gpui_kit::{
    AccessibleAction, App, IntoElement, MouseButton, Pixels, Role, SharedString, TestSupportExt,
    Window, WindowControlArea,
    component::{ActiveTheme, Icon, IconName, Sizable},
    div,
    prelude::*,
    px,
};

use crate::{main_window, texts};

const WIDTH: Pixels = px(34.0);
/// The room that all three take, which does not follow the interface size.
pub const WINDOW_BUTTONS: Pixels = px(3.0 * 34.0);

type Act = fn(&mut Window, &mut App);

struct WindowButton {
    id: &'static str,
    name: SharedString,
    icon: IconName,
    area: WindowControlArea,
    act: Act,
}

/// Windows itself answers a click on these. Only a screen reader asks the app.
pub fn window_buttons(window: &Window, cx: &App) -> impl Iterator<Item = impl IntoElement> {
    let (name, icon) = if window.is_maximized() {
        (texts::restore(), IconName::WindowRestore)
    } else {
        (texts::maximize(), IconName::WindowMaximize)
    };
    let buttons = [
        WindowButton {
            id: "minimize",
            name: texts::minimize(),
            icon: IconName::WindowMinimize,
            area: WindowControlArea::Min,
            act: |window, _| window.minimize_window(),
        },
        WindowButton {
            id: "maximize",
            name,
            icon,
            area: WindowControlArea::Max,
            act: |window, _| window.zoom_window(),
        },
        WindowButton {
            id: "close",
            name: texts::close(),
            icon: IconName::WindowClose,
            area: WindowControlArea::Close,
            act: |window, cx| {
                if main_window::may_close(window, cx) {
                    window.remove_window();
                }
            },
        },
    ];
    buttons.map(|button| draw(button, cx)).into_iter()
}

fn draw(button: WindowButton, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let (colour, ground, pressed) = if button.area == WindowControlArea::Close {
        let colour = theme.danger_foreground;
        (colour, theme.danger, theme.danger_active)
    } else {
        let colour = theme.secondary_foreground;
        (colour, theme.secondary_hover, theme.secondary_active)
    };
    let act = button.act;
    div()
        .id(button.id)
        .role(Role::Button)
        .aria_label(button.name)
        .on_a11y_action(AccessibleAction::Click, move |_, window, cx| {
            act(window, cx)
        })
        .test_support()
        .flex_none()
        .flex()
        .w(WIDTH)
        .h_full()
        .items_center()
        .justify_center()
        .text_color(theme.foreground)
        .hover(move |style| style.bg(ground).text_color(colour))
        .active(move |style| style.bg(pressed).text_color(colour))
        .window_control_area(button.area)
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .child(Icon::new(button.icon).small())
}
