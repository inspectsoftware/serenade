use gpui_kit::{
    AnyElement, App, Context, FontWeight, Render, Role, SharedString, TestSupportExt, Window,
    component::tooltip::Tooltip, div, prelude::*,
};

use crate::{
    desk::Desk,
    frame::Frame,
    router::{self, Route},
    texts,
    theme::Look,
    ui::{Icon, focus_ring, icon, u},
};

pub struct Sidebar;

impl Sidebar {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let router = Desk::of(cx).router.clone();
        cx.observe(&router, |_, _, cx| cx.notify()).detach();
        Self
    }
}

impl Render for Sidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame = Frame::of(window, cx);
        let is_wide = frame.has_wide_sidebar;
        let now = Desk::of(cx).router.read(cx).route().cloned();
        let entry = |name, picture, label, route: Route, cx: &App| {
            let is_on = now.as_ref() == Some(&route);
            entry(name, picture, label, route, is_on, is_wide, cx)
        };
        div()
            .id("sidebar")
            .role(Role::Navigation)
            .aria_label(texts::sidebar())
            .w(u(frame.sidebar()))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(u(2.0))
            .px(u(10.0))
            .pt(u(6.0))
            .pb(u(10.0))
            .child(entry("home", Icon::Home, texts::home(), Route::Home, cx))
            .child(entry(
                "explore",
                Icon::Explore,
                texts::explore(),
                Route::Explore,
                cx,
            ))
            .child(entry(
                "charts",
                Icon::Charts,
                texts::charts(),
                Route::Charts,
                cx,
            ))
            .child(entry(
                "moods",
                Icon::Moods,
                texts::moods(),
                Route::Moods,
                cx,
            ))
            .child(entry(
                "new-releases",
                Icon::Album,
                texts::new_releases(),
                Route::NewReleases,
                cx,
            ))
            .child(div().flex_1())
            .child(entry(
                "settings",
                Icon::Settings,
                texts::settings(),
                Route::Settings,
                cx,
            ))
    }
}

fn entry(
    name: &'static str,
    picture: Icon,
    label: SharedString,
    route: Route,
    is_on: bool,
    is_wide: bool,
    cx: &App,
) -> AnyElement {
    let look = Look::of(cx);
    let (raised, accent, muted) = (look.raised, look.accent, look.muted);
    let picture = icon(picture, 19.0).text_color(if is_on { accent } else { muted });
    let tip = label.clone();
    div()
        .id(name)
        .role(Role::Link)
        .aria_label(label.clone())
        .aria_selected(is_on)
        .test_support()
        .tab_index(0)
        .h(u(37.0))
        .flex_none()
        .px(u(if is_wide { 12.0 } else { 10.0 }))
        .flex()
        .items_center()
        .gap(u(14.0))
        .rounded(u(look.corners(8.0)))
        .cursor_pointer()
        .when(is_on, |entry| {
            entry
                .bg(raised.opacity(0.75))
                .font_weight(FontWeight::SEMIBOLD)
        })
        .hover(move |entry| entry.bg(raised.opacity(0.6)))
        .active(move |entry| entry.bg(raised.opacity(0.85)))
        .focus_visible(focus_ring(cx))
        .on_click(move |_, _, cx| router::open(route.clone(), cx))
        .child(picture)
        .map(|entry| {
            if is_wide {
                entry.child(div().truncate().child(label))
            } else {
                entry.tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            }
        })
        .into_any_element()
}
