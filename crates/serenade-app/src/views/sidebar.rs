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
    frame::{Frame, MARGIN},
    from_youtube, household,
    router::{self, Part, Route},
    texts,
    theme::Look,
    ui::{
        Button, EdgeExt, Icon, IconButton, PressExt, Space, SpokenExt, TextSize, cover, focus_ring,
        heading, icon, panel, prose, scrolling, tip, u,
    },
    updates,
    views::playlist_form,
};

const ENTRY: f32 = 38.0;
const PLAYLIST: f32 = 52.0;
const PLAYLIST_COVER: f32 = 40.0;
const EDGE: f32 = 8.0;
const FOLDED_EDGE: f32 = 6.0;
const LEAST_PLAYLISTS: f32 = 120.0;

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
        let from_youtube = Desk::of(cx).from_youtube.clone();
        cx.observe(&from_youtube, |_, _, cx| cx.notify()).detach();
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let is_wide = Frame::of(window, cx).has_wide_library;
        let now = Desk::of(cx).router.read(cx).route().cloned();
        let playlists = household::of(cx).playlists().get(range.clone());
        let playlists: Vec<_> = range
            .zip(playlists.unwrap_or_default().iter().cloned())
            .collect();
        playlists
            .into_iter()
            .map(|(number, playlist)| {
                let route = Route::from(playlist.link);
                let is_on = now.as_ref() == Some(&route);
                let label: SharedString = playlist.title.into();
                let look = Look::of(cx);
                let (muted, corners) = (look.muted, look.corners(6.0));
                let picture = playlist.cover.as_ref();
                let picture = cover(picture, PLAYLIST_COVER, corners, window, cx);
                let words = div()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(label.clone()))
                    .children(playlist.note.map(|note| {
                        div()
                            .truncate()
                            .text_size(TextSize::Small)
                            .text_color(muted)
                            .child(note)
                    }));
                line(("playlist", number), label.clone(), route, is_on, cx)
                    .h(u(PLAYLIST))
                    .px(Space::Close)
                    .gap(Space::Part)
                    .child(picture)
                    .map(|line| {
                        if is_wide {
                            line.child(words)
                        } else {
                            line.tooltip(tip(label))
                        }
                    })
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

fn without_playlists(cx: &App) -> impl IntoElement + use<> {
    let household = household::of(cx);
    let (needs_account, can_sign_in) = (
        household.active().is_none(),
        household.accounts().is_empty(),
    );
    panel(Look::of(cx))
        .id("no-playlists")
        .test_support()
        .flex_1()
        .min_h_0()
        .p(u(EDGE))
        .flex()
        .flex_col()
        .child(playlists_head(cx))
        .when(needs_account, |panel| {
            panel.child(
                div()
                    .px(Space::Near)
                    .pb(Space::Part)
                    .text_size(TextSize::Note)
                    .text_color(Look::of(cx).muted)
                    .child(prose(texts::playlists_need_account())),
            )
        })
        .when(can_sign_in, |panel| {
            let sign_in = Button::new("sign-in-beside", texts::sign_in())
                .icon(Icon::SignIn)
                .press(|_, _, cx| router::open(Route::SignIn, cx));
            panel.child(div().px(Space::Near).flex().child(sign_in))
        })
}

fn playlists_head(cx: &App) -> impl IntoElement + use<> {
    let can_make = household::of(cx).active().is_some();
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(u(36.0))
        .pl(Space::Near)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(Look::of(cx).muted)
                .child(heading(texts::playlists())),
        )
        .when(can_make, |head| {
            head.child(
                IconButton::new("add-playlist", Icon::Plus, texts::new_playlist())
                    .size(17.0, 30.0)
                    .press(|event, window, cx| {
                        playlist_form::create(event.position(), Vec::new(), window, cx);
                    }),
            )
        })
}

impl Render for Sidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame = Frame::of(window, cx);
        let is_wide = frame.has_wide_library;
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
        let edge = if is_wide { EDGE } else { FOLDED_EDGE };
        let shows_playlists = shows(Place::Playlists);
        let playlists = (count > 0 && shows_playlists).then(|| {
            panel(Look::of(cx))
                .id("own-playlists")
                .test_support()
                .on_key_down(cx.listener(Self::key))
                .flex_1()
                .min_h(u(LEAST_PLAYLISTS))
                .p(u(edge))
                .flex()
                .flex_col()
                .when(is_wide, |panel| panel.child(playlists_head(cx)))
                .child(
                    uniform_list("playlists", count, cx.processor(Self::playlists))
                        .track_scroll(&self.scroll)
                        .flex_1()
                        .min_h_0(),
                )
        });
        let places = div().id("places").flex_initial().min_h_0();
        let places = scrolling(places, "places-scroll", window, cx)
            .flex()
            .flex_col()
            .gap(Space::Hair)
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
                                .text_size(TextSize::Small)
                                .text_color(muted)
                                .child(left.to_string()),
                        )
                    })
            }));
        let has_videos = from_youtube::of(cx).songs().len() > 0;
        let places = places.children((has_videos && shows(Place::Videos)).then(|| {
            let label = texts::saved_from_youtube();
            entry("videos", Icon::Video, label, Route::SavedFromYouTube, cx)
        }));
        let settings = entry(
            "settings",
            Icon::Settings,
            texts::settings(),
            Route::Settings,
            cx,
        );
        let places = panel(Look::of(cx))
            .p(u(edge))
            .flex()
            .flex_col()
            .gap(Space::Hair)
            .child(places.test_support())
            .children(update_entry(is_wide, cx))
            .child(settings);
        div()
            .id("sidebar")
            .role(Role::Navigation)
            .aria_label(texts::sidebar())
            .w(u(frame.library()))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap(u(MARGIN))
            .map(|library| match playlists {
                Some(playlists) => library
                    .child(places.flex_initial().min_h_0())
                    .child(playlists),
                None if is_wide && shows_playlists => library
                    .child(places.flex_initial().min_h_0())
                    .child(without_playlists(cx)),
                None => library.child(places.flex_1().min_h_0()),
            })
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
        let line = line.px_0().justify_center().tooltip(tip(label));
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
    line.px_0()
        .justify_center()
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
        .px(Space::Part)
        .flex()
        .items_center()
        .gap(Space::Part)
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
