use gpui_kit::{
    App, Bounds, ClickEvent, Context, Entity, FocusHandle, Focusable, FontWeight, Pixels, Render,
    Role, SharedString, TestSupportExt, Window, WindowBounds, WindowControlArea, WindowOptions,
    div, point, prelude::*, px, size,
};
use serenade_core::brand;
use serenade_win::WindowId;

use super::{footer::ad_label, seek::SeekBar, shell::backdrop, transport};
use crate::{
    arrangement::Mini,
    desk::Desk,
    keys::{APP, CloseTop, ToggleMini},
    main_window,
    notices::{Notice, Notices},
    texts,
    theme::Look,
    ui::{Icon, IconButton, Space, SpokenExt, TextSize, cover, in_reading_order, text_button, u},
    views::page::all_names,
    window_memory::place_on_screen,
};

const SIZE: [f32; 2] = [400.0, 128.0];
const COVER: f32 = 104.0;
const CORNER_BUTTONS: f32 = 56.0;
const FROM_THE_EDGE: f32 = 24.0;

pub struct MiniPlayer {
    seek: Entity<SeekBar>,
    focus: FocusHandle,
    scale: f32,
}

pub fn toggle(cx: &mut App) {
    match Desk::of(cx).arrangement.read(cx).mini {
        Mini::Closed => open(cx),
        Mini::Opening => {}
        Mini::Open(_) => leave(cx),
    }
}

pub fn open(cx: &mut App) {
    let arrangement = Desk::of(cx).arrangement.read(cx);
    if arrangement.mini != Mini::Closed {
        return;
    }
    let (place, main) = (arrangement.mini_place, arrangement.main);
    Desk::arrange(cx, |arrangement| arrangement.mini = Mini::Opening);
    Look::stop_growing(cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(first_bounds(place, cx))),
        titlebar: None,
        is_resizable: false,
        is_minimizable: false,
        app_id: Some(brand::APP_USER_MODEL_ID.to_owned()),
        ..WindowOptions::default()
    };
    let opening = main_window::open_any(options, cx, |window, cx| {
        main_window::follow_song(window, cx);
        window.on_window_should_close(cx, |_, cx| {
            leave(cx);
            false
        });
        cx.new(|cx| MiniPlayer::new(window, cx))
    });
    cx.spawn(async move |cx| match opening.await {
        Ok(mini) => cx.update(|cx| {
            Desk::arrange(cx, |arrangement| arrangement.mini = Mini::Open(mini));
            if let Some(main) = main {
                let _ = main.update(cx, |_, window, cx| main_window::hide(window, cx));
            }
        }),
        Err(error) => {
            tracing::error!(%error, "the mini player cannot open");
            cx.update(|cx| {
                Desk::arrange(cx, |arrangement| arrangement.mini = Mini::Closed);
                if let Some(main) = main {
                    let _ = main.update(cx, |_, window, cx| Look::grow_with(window, cx));
                }
                Notice::problem(texts::mini_cannot_open()).show(cx);
            });
        }
    })
    .detach();
}

pub fn leave(cx: &mut App) {
    let Mini::Open(mini) = Desk::of(cx).arrangement.read(cx).mini else {
        return;
    };
    cx.defer(move |cx| {
        let bringing = main_window::bring(cx);
        cx.spawn(async move |cx| {
            if bringing.await {
                cx.update(|cx| {
                    Desk::arrange(cx, |arrangement| arrangement.mini = Mini::Closed);
                    let _ = mini.update(cx, |_, window, _| window.remove_window());
                });
            }
        })
        .detach();
    });
}

fn notice(notice: Notice, cx: &App) -> impl IntoElement + use<> {
    let leads_to_window = notice.leads_to_window;
    let button = notice.button.map(|(label, _)| {
        let press = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            Notices::press(window, cx);
            if leads_to_window {
                leave(cx);
            }
        };
        div()
            .flex_none()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(Look::of(cx).accent)
            .child(text_button(
                label.clone(),
                "notice-button",
                label,
                press,
                cx,
            ))
    });
    let role = if notice.is_problem {
        Role::Alert
    } else {
        Role::Status
    };
    div()
        .id("notice")
        .role(role)
        .aria_label(notice.text.clone())
        .test_support()
        .flex()
        .gap(Space::Near)
        .text_size(TextSize::Note)
        .child(div().flex_1().min_w_0().line_clamp(3).child(notice.text))
        .children(button)
        .told_at_once(notice.is_problem)
}

fn keep_on_top(is_on_top: bool, window: &Window, cx: &App) {
    let Some(window) = WindowId::of(window) else {
        return;
    };
    cx.spawn(async move |_| {
        if let Err(error) = window.keep_on_top(is_on_top) {
            tracing::warn!(%error, "Windows does not change the order of the mini player");
        }
    })
    .detach();
}

fn first_bounds(place: Option<[f32; 2]>, cx: &App) -> Bounds<Pixels> {
    let scale = Look::of(cx).scale;
    let size = size(px(SIZE[0] * scale), px(SIZE[1] * scale));
    let screens: Vec<_> = cx
        .displays()
        .iter()
        .map(|screen| screen.visible_bounds())
        .collect();
    let main = cx
        .primary_display()
        .map_or_else(Bounds::default, |screen| screen.visible_bounds());
    let corner = main.bottom_right() - point(size.width, size.height);
    let usual = corner - point(px(FROM_THE_EDGE), px(FROM_THE_EDGE));
    place_on_screen(place, size, &screens).unwrap_or(Bounds::new(usual, size))
}

impl MiniPlayer {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let desk = Desk::of(cx);
        let (playing, singing) = (desk.playing.clone(), desk.singing.clone());
        let notices = desk.notices.clone();
        let preferences = desk.preferences.clone();
        cx.observe(&playing, |_, _, cx| cx.notify()).detach();
        cx.observe(&singing, |_, _, cx| cx.notify()).detach();
        cx.observe(&notices, |_, _, cx| cx.notify()).detach();
        cx.observe_in(&preferences, window, |_, preferences, window, cx| {
            let is_on_top = preferences.read(cx).settings().mini_on_top;
            keep_on_top(is_on_top, window, cx);
            cx.notify();
        })
        .detach();
        cx.observe_window_bounds(window, |_, window, cx| {
            let place = window.bounds().origin;
            let place = [f32::from(place.x), f32::from(place.y)];
            let arrangement = Desk::of(cx).arrangement.clone();
            arrangement.update(cx, |arrangement, _| arrangement.mini_place = Some(place));
        })
        .detach();
        let is_on_top = preferences.read(cx).settings().mini_on_top;
        keep_on_top(is_on_top, window, cx);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        cx.on_focus_lost(window, |mini, window, cx| window.focus(&mini.focus, cx))
            .detach();
        Self {
            seek: cx.new(SeekBar::new),
            focus,
            scale: Look::of(cx).scale,
        }
    }

    fn fit_scale(&mut self, window: &mut Window, cx: &App) {
        let scale = Look::of(cx).scale;
        if self.scale != scale {
            self.scale = scale;
            window.resize(size(px(SIZE[0] * scale), px(SIZE[1] * scale)));
        }
    }
}

impl Focusable for MiniPlayer {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for MiniPlayer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.fit_scale(window, cx);
        let covers = Desk::of(cx).covers.clone();
        covers.update(cx, |covers, cx| covers.begin_draw(window, cx));
        let desk = Desk::of(cx);
        let song = desk.playing.read(cx).song().cloned();
        let ad = desk.playing.read(cx).now().ad;
        let line = desk.singing.read(cx).line_now().filter(|_| ad.is_none());
        let line = line.map(str::to_owned);
        let ad = ad.map(|left| div().mt(Space::Tight).child(ad_label(left, cx)));
        let is_on_top = desk.preferences.read(cx).settings().mini_on_top;
        let look = Look::of(cx);
        let (text, muted, accent) = (look.text, look.muted, look.accent);
        let corners = look.corners(9.0);
        let picture = song.as_ref().and_then(|song| song.cover.clone());
        let picture = cover(picture.as_ref(), COVER, corners, window, cx);
        let (title, artists) = match &song {
            Some(song) => (
                SharedString::from(song.title.clone()),
                all_names(&song.artists),
            ),
            None => (texts::nothing_playing(), SharedString::default()),
        };
        let pin = if is_on_top { Icon::Pin } else { Icon::Unpin };
        let corner_buttons = div()
            .absolute()
            .top(u(8.0))
            .right(u(8.0))
            .flex()
            .child(
                IconButton::new("mini-pin", pin, texts::stay_on_top())
                    .size(14.0, 26.0)
                    .on(is_on_top)
                    .press(move |_, _, cx| {
                        let preferences = Desk::of(cx).preferences.clone();
                        preferences.update(cx, |preferences, cx| {
                            preferences.change(cx, |settings| settings.mini_on_top = !is_on_top);
                        });
                    }),
            )
            .child(
                IconButton::new("mini-leave", Icon::Fill, texts::back_to_window())
                    .size(14.0, 26.0)
                    .press(|_, _, cx| leave(cx)),
            );
        let title = div()
            .pr(u(CORNER_BUTTONS))
            .truncate()
            .font_weight(FontWeight::SEMIBOLD)
            .child(title);
        let words = div()
            .window_control_area(WindowControlArea::Drag)
            .flex_1()
            .min_h_0()
            .child(title);
        let notice = Desk::of(cx).notices.read(cx).shown().cloned();
        let words = match notice {
            Some(notice) => words.child(self::notice(notice, cx)),
            None => words
                .child(
                    div()
                        .pr(u(CORNER_BUTTONS))
                        .truncate()
                        .text_size(TextSize::Note)
                        .text_color(muted)
                        .child(artists),
                )
                .children(ad)
                .children(line.map(|line| {
                    div()
                        .id("mini-line")
                        .role(Role::Status)
                        .aria_label(line.clone())
                        .mt(Space::Tight)
                        .truncate()
                        .text_size(TextSize::Note)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(accent)
                        .child(in_reading_order(&line))
                })),
        };
        let root = div()
            .id("mini")
            .key_context(APP)
            .role(Role::Window)
            .aria_label(texts::mini_player())
            .track_focus(&self.focus)
            .on_action(|_: &ToggleMini, _, cx| leave(cx))
            .on_action(|_: &CloseTop, _, cx| leave(cx));
        transport::with_play_key(transport::with_keys(root))
            .relative()
            .size_full()
            .text_size(TextSize::Body)
            .line_height(gpui_kit::relative(1.35))
            .text_color(text)
            .child(backdrop(cx))
            .child(
                div()
                    .relative()
                    .size_full()
                    .p(Space::Part)
                    .flex()
                    .gap(Space::Part)
                    .child(
                        div()
                            .window_control_area(WindowControlArea::Drag)
                            .child(picture),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(words)
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(Space::Close)
                                    .children(transport::buttons(30.0, cx))
                                    .child(
                                        div().ml(Space::Close).flex_1().child(self.seek.clone()),
                                    ),
                            ),
                    )
                    .child(corner_buttons),
            )
            .test_support()
    }
}
