use std::ops::Range;

use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, FocusHandle, FontWeight, KeyDownEvent, Render, Role,
    ScrollStrategy, SharedString, Stateful, TestSupportExt, UniformListScrollHandle, Window, div,
    prelude::*, uniform_list,
};

use serenade_core::settings::Place;

use crate::{
    desk::Desk,
    downloads,
    frame::Frame,
    household,
    router::{self, Part, Route},
    texts,
    theme::Look,
    ui::{EdgeExt, Icon, PressExt, SpokenExt, focus_ring, heading, icon, scrolling, tip, u},
    updates,
};

const ENTRY: f32 = 37.0;
const PLAYLIST: f32 = 33.0;
const EDGE: f32 = 10.0;

pub struct Sidebar {
    scroll: UniformListScrollHandle,
    /// Tab leads to this playlist only, and the arrow keys go on from there.
    cursor: usize,
    cursor_focus: FocusHandle,
}

impl Sidebar {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let router = Desk::of(cx).router.clone();
        cx.observe(&router, |_, _, cx| cx.notify()).detach();
        let household = Desk::of(cx).household.clone();
        cx.observe(&household, |_, _, cx| cx.notify()).detach();
        let downloads = Desk::of(cx).downloads.clone();
        cx.observe(&downloads, |_, _, cx| cx.notify()).detach();
        let preferences = Desk::of(cx).preferences.clone();
        cx.observe(&preferences, |_, _, cx| cx.notify()).detach();
        let updates = Desk::of(cx).updates.clone();
        cx.observe(&updates, |_, _, cx| cx.notify()).detach();
        Self {
            scroll: UniformListScrollHandle::new(),
            cursor: 0,
            cursor_focus: cx.focus_handle().tab_stop(true),
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let is_here = self.cursor_focus.is_focused(window);
        if !is_here || event.keystroke.modifiers.modified() {
            return;
        }
        let last = household::of(cx).playlists().len().saturating_sub(1);
        self.cursor = match event.keystroke.key.as_str() {
            "down" => (self.cursor + 1).min(last),
            "up" => self.cursor.saturating_sub(1),
            "home" => 0,
            "end" => last,
            _ => return,
        };
        self.scroll
            .scroll_to_item(self.cursor, ScrollStrategy::Nearest);
        cx.stop_propagation();
        cx.notify();
    }

    /// Only playlists in sight exist for the keyboard, so the cursor stays with them.
    fn keep_cursor_in_sight(&mut self, count: usize, window: &Window) {
        self.cursor = self.cursor.min(count.saturating_sub(1));
        if self.cursor_focus.is_focused(window) {
            return;
        }
        let area = self.scroll.0.borrow().base_handle.clone();
        let row = u(PLAYLIST).to_pixels(window.rem_size());
        let first = (-area.offset().y / row).ceil() as usize;
        let in_sight = (area.bounds().size.height / row) as usize;
        if in_sight > 0 && !(first..first + in_sight).contains(&self.cursor) {
            self.cursor = first.min(count.saturating_sub(1));
        }
    }

    fn playlists(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let now = Desk::of(cx).router.read(cx).route();
        let playlists = household::of(cx).playlists().get(range.clone());
        let playlists = range.zip(playlists.unwrap_or_default());
        playlists
            .map(|(number, playlist)| {
                let route = Route::from(playlist.link.clone());
                let is_on = now == Some(&route);
                let title = playlist.title.clone().into();
                let label: SharedString = title;
                let line = line(("playlist", number), label.clone(), route, is_on, cx);
                line.h(u(PLAYLIST))
                    .child(div().truncate().child(label))
                    .test_support()
                    .when(number == self.cursor, |line| {
                        line.track_focus(&self.cursor_focus)
                    })
                    .told_here(is_on)
                    .into_any_element()
            })
            .collect()
    }
}

impl Render for Sidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame = Frame::of(window, cx);
        let is_wide = frame.has_wide_sidebar;
        let now = Desk::of(cx).router.read(cx).route().cloned();
        let entry = |name, picture, label, route: Route, cx: &App| {
            let is_on = match (&now, &route) {
                (Some(Route::Library(_)), Route::Library(_)) => true,
                (now, route) => now.as_ref() == Some(route),
            };
            entry(name, picture, label, route, is_on, is_wide, cx)
        };
        let left = downloads::of(cx).view().left;
        let library = Route::Library(Part::Playlists);
        let count = household::of(cx).playlists().len();
        let muted = Look::of(cx).muted;
        let hidden = Desk::of(cx).preferences.read(cx).settings();
        let hidden = hidden.hidden_places.clone();
        let shows = |place: Place| !hidden.contains(&place);
        self.keep_cursor_in_sight(count, window);
        let playlists = (is_wide && count > 0 && shows(Place::Playlists)).then(|| {
            div()
                .id("own-playlists")
                .on_key_down(cx.listener(Self::key))
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .mt(u(16.0))
                        .mx(u(EDGE + 12.0))
                        .mb(u(6.0))
                        .text_size(u(13.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(muted)
                        .child(heading(texts::playlists())),
                )
                .child(
                    uniform_list("playlists", count, cx.processor(Self::playlists))
                        .track_scroll(&self.scroll)
                        .px(u(EDGE))
                        .flex_1()
                        .min_h_0(),
                )
        });
        let places = div().id("places").flex_initial().min_h_0();
        let places = scrolling(places, "places-scroll", window, cx)
            .flex()
            .flex_col()
            .gap(u(2.0))
            .px(u(EDGE))
            .pt(u(6.0))
            .child(entry("home", Icon::Home, texts::home(), Route::Home, cx))
            .children(shows(Place::Explore).then(|| {
                let label = texts::explore();
                entry("explore", Icon::Explore, label, Route::Explore, cx)
            }))
            .children(
                shows(Place::Library)
                    .then(|| entry("library", Icon::Library, texts::library(), library, cx)),
            )
            .children(shows(Place::Liked).then(|| {
                let label = texts::liked_songs();
                entry("liked-songs", Icon::Like, label, Route::Liked, cx)
            }))
            .children(shows(Place::Downloads).then(|| {
                let label = texts::downloads();
                let downloads = entry("downloads", Icon::Download, label, Route::Downloads, cx);
                div()
                    .relative()
                    .flex_none()
                    .child(downloads)
                    .when(is_wide && left > 0, |entry| {
                        entry.child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .right(u(12.0))
                                .flex()
                                .items_center()
                                .text_size(u(12.0))
                                .text_color(muted)
                                .child(left.to_string()),
                        )
                    })
            }));
        let has_playlists = playlists.is_some();
        div()
            .id("sidebar")
            .role(Role::Navigation)
            .aria_label(texts::sidebar())
            .w(u(frame.sidebar()))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .child(places)
            .children(playlists)
            .when(!has_playlists, |sidebar| sidebar.child(div().flex_1()))
            .child(
                div()
                    .flex_none()
                    .px(u(EDGE))
                    .pt(u(2.0))
                    .pb(u(10.0))
                    .flex()
                    .flex_col()
                    .gap(u(2.0))
                    .children(update_entry(is_wide, cx))
                    .child(entry(
                        "settings",
                        Icon::Settings,
                        texts::settings(),
                        Route::Settings,
                        cx,
                    )),
            )
    }
}

fn update_entry(is_wide: bool, cx: &App) -> Option<AnyElement> {
    let update = updates::to_tell(cx)?;
    let label = if updates::of(cx).is_ready(update) {
        texts::restart_to_update()
    } else {
        texts::update_to(update.version.to_string())
    };
    let accent = Look::of(cx).accent;
    let line = place("update-app", label.clone(), false, cx)
        .role(Role::Button)
        .tab_index(0)
        .h(u(ENTRY))
        .text_color(accent)
        .on_press(|_, _, cx| updates::offer(cx))
        .child(icon(Icon::Update, 19.0));
    Some(if is_wide {
        let line = line.child(div().truncate().child(label));
        line.test_support().into_any_element()
    } else {
        let line = line.px(u(10.0)).tooltip(tip(label));
        line.test_support().into_any_element()
    })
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
    let (accent, muted) = (look.accent, look.muted);
    let picture = icon(picture, 19.0).text_color(if is_on { accent } else { muted });
    let line = line(name, label.clone(), route, is_on, cx)
        .tab_index(0)
        .h(u(ENTRY))
        .child(picture);
    if is_wide {
        let line = line.child(div().truncate().child(label));
        return line.test_support().told_here(is_on).into_any_element();
    }
    line.px(u(10.0))
        .tooltip(tip(label))
        .test_support()
        .told_here(is_on)
        .into_any_element()
}

fn line(
    id: impl Into<ElementId>,
    label: SharedString,
    route: Route,
    is_on: bool,
    cx: &App,
) -> Stateful<Div> {
    place(id, label, is_on, cx)
        .role(Role::Link)
        .on_press(move |_, _, cx| router::open(route.clone(), cx))
}

fn place(id: impl Into<ElementId>, label: SharedString, is_on: bool, cx: &App) -> Stateful<Div> {
    let look = Look::of(cx);
    let raised = look.raised;
    div()
        .id(id)
        .aria_label(label)
        .flex_none()
        .px(u(12.0))
        .flex()
        .items_center()
        .gap(u(14.0))
        .rounded(u(look.corners(8.0)))
        .cursor_pointer()
        .when(is_on, |entry| {
            entry
                .bg(raised.opacity(0.75))
                .marked(look)
                .font_weight(FontWeight::SEMIBOLD)
        })
        .hover(move |entry| entry.bg(raised.opacity(0.6)))
        .active(move |entry| entry.bg(raised.opacity(0.85)))
        .focus_visible(focus_ring(cx))
}
