use std::time::Duration;

use gpui_kit::{
    Animation, AnimationExt, AnyElement, App, Context, Entity, FocusHandle, Focusable, FontWeight,
    KeyDownEvent, Render, Role, StyleRefinement, TestSupportExt, Window, anchored,
    base::cached_unless_a11y, deferred, div, img, prelude::*, px, relative,
};
use serenade_core::settings::InterfaceSize;
use serenade_player::Command;

use super::{
    account,
    dialog::{self, DialogView},
    footer::Footer,
    mini,
    now_playing::NowPlaying,
    over_video::{self, LEAST_VIDEO, OverVideoExt, inside},
    page,
    panel_top::PanelTop,
    playlist_form,
    side_panel::SidePanel,
    sidebar::Sidebar,
    title_bar::{TopBar, bar},
    transport,
    video_frame::{VideoSize, video_frame},
    welcome::Welcome,
};
use crate::{
    arrangement::{Arrangement, Side},
    desk::Desk,
    frame::{FOOTER, Frame, MARGIN, PAGE_EDGE, SIDE_PANEL, VIDEO_STRIP},
    keys::{
        APP, CloseTop, FindMusic, GoBack, GoForward, LargerInterface, OpenSettings,
        SmallerInterface, ToggleLyrics, ToggleMini, ToggleNowPlaying, TogglePlay, ToggleQueue,
        ToggleSound, UsualInterface,
    },
    notices::{Notice, Notices},
    router::{self, Moved, Route, Shown},
    texts,
    theme::{Look, WindowsLook},
    ui::{EdgeExt, Icon, IconButton, Space, SpokenExt, TextSize, panel, text_button, u},
};

/// GPUI mixes the edge of a stretched picture with whatever lies beside it in graphics memory.
const GLOW_OUTSIDE: f32 = 0.005;
const FADE: Duration = Duration::from_millis(400);

pub struct Shell {
    focus: FocusHandle,
    top_bar: Entity<TopBar>,
    sidebar: Entity<Sidebar>,
    footer: Entity<Footer>,
    side: Entity<SidePanel>,
    panel_top: Entity<PanelTop>,
    now_playing: Entity<NowPlaying>,
    welcome: Entity<Welcome>,
    dialog: Entity<DialogView>,
    is_using_keyboard: bool,
}

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let desk = Desk::of(cx);
        let (router, notices, menu) =
            (desk.router.clone(), desk.notices.clone(), desk.menu.clone());
        let (arrangement, preferences) = (desk.arrangement.clone(), desk.preferences.clone());
        let household = desk.household.clone();
        cx.observe(&router, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(&router, window, |shell, router, _: &Moved, window, cx| {
            let page = match router.read(cx).shown() {
                Some(Shown::Page(page)) => page.focus_handle(cx),
                Some(Shown::Settings(settings)) => settings.focus_handle(cx),
                Some(Shown::SignIn(sign_in)) => sign_in.focus_handle(cx),
                None => shell.focus.clone(),
            };
            window.focus(&page, cx);
            Desk::arrange(cx, |arrangement| arrangement.fill_window(false));
        })
        .detach();
        cx.observe(&notices, |_, _, cx| cx.notify()).detach();
        cx.observe(&menu, |_, _, cx| cx.notify()).detach();
        let dialog = cx.new(DialogView::new);
        let mut was_open = false;
        cx.observe_in(&arrangement, window, {
            let dialog = dialog.clone();
            move |_, _, window, cx| {
                let is_open = dialog::is_open(cx);
                if is_open && !was_open {
                    dialog.update(cx, |dialog, cx| dialog.take_focus(window, cx));
                    pause_video_inside(cx);
                }
                was_open = is_open;
                cx.notify();
            }
        })
        .detach();
        cx.observe(&household, |_, _, cx| cx.notify()).detach();
        let playing = Desk::of(cx).playing.clone();
        let mut shown = None;
        cx.observe(&playing, move |_, playing, cx| {
            let now = inside(playing.read(cx).now().watched.as_ref()).cloned();
            if shown != now {
                follow_video(shown.is_some(), now.is_some(), cx);
                shown = now;
                cx.notify();
            }
        })
        .detach();
        let mut was_set_up = is_set_up(cx);
        cx.observe(&preferences, move |_, _, cx| {
            if was_set_up != is_set_up(cx) {
                was_set_up = is_set_up(cx);
                cx.notify();
            }
        })
        .detach();
        cx.observe_window_activation(window, |_, window, cx| {
            if window.is_window_active() {
                look_at_windows(cx);
            }
        })
        .detach();
        Look::grow_with(window, cx);
        cx.observe_window_bounds(window, |_, window, cx| Look::grow_with(window, cx))
            .detach();
        cx.observe_window_appearance(window, |_, _, cx| look_at_windows(cx))
            .detach();
        let main = window.window_handle();
        Desk::arrange(cx, |arrangement| arrangement.main = Some(main));
        let focus = Desk::of(cx).rest.clone();
        window.focus(&focus, cx);
        cx.on_focus_lost(window, |shell, window, cx| window.focus(&shell.focus, cx))
            .detach();
        Self {
            focus,
            top_bar: cx.new(|cx| TopBar::new(window, cx)),
            sidebar: cx.new(Sidebar::new),
            footer: cx.new(Footer::new),
            side: cx.new(SidePanel::new),
            panel_top: cx.new(PanelTop::new),
            now_playing: cx.new(NowPlaying::new),
            welcome: cx.new(Welcome::new),
            dialog,
            is_using_keyboard: false,
        }
    }

    fn page(cx: &App) -> Option<Entity<page::PageView>> {
        match Desk::of(cx).router.read(cx).shown()? {
            Shown::Page(page) => Some(page),
            Shown::Settings(_) | Shown::SignIn(_) => None,
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(page) = Self::page(cx) {
            page.update(cx, |page, cx| page.key(event, window, cx));
        }
    }

    fn toggle_play(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_on_control = window
            .focused(cx)
            .is_some_and(|focused| focused != self.focus && !self.is_on_page(&focused, cx));
        if self.is_using_keyboard && is_on_control {
            cx.propagate();
        } else {
            Desk::play(cx, Command::Toggle);
        }
    }

    fn is_on_page(&self, focused: &FocusHandle, cx: &App) -> bool {
        Self::page(cx).is_some_and(|page| page.read(cx).owns(focused))
    }

    fn close_top(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if dialog::is_open(cx) {
            return dialog::leave(window, cx);
        }
        if Desk::of(cx).menu.read(cx).form().is_some() {
            return playlist_form::close(window, cx);
        }
        let is_covering = Frame::of(window, cx).side_panel_covers;
        let arrangement = Desk::of(cx).arrangement.read(cx);
        if arrangement.fills_window() {
            Desk::toggle_now_playing(window, cx);
        } else if is_covering && arrangement.side().is_some() {
            Desk::arrange(cx, Arrangement::close_side);
            window.refresh();
        }
        window.focus(&self.focus, cx);
    }

    fn notice(cx: &App) -> Option<AnyElement> {
        let notice = Desk::of(cx).notices.read(cx).shown()?.clone();
        let look = Look::of(cx);
        let (panel, line, accent) = (look.raised, look.line(), look.accent);
        let role = if notice.is_problem {
            Role::Alert
        } else {
            Role::Status
        };
        let pill = div()
            .id("notice")
            .role(role)
            .aria_label(notice.text.clone())
            .test_support()
            .occlude()
            .max_w(u(620.0))
            .pl(Space::Block)
            .pr(Space::Close)
            .py(Space::Close)
            .flex()
            .items_center()
            .gap(Space::Part)
            .rounded(u(look.corners(10.0)))
            .bg(panel)
            .border_1()
            .border_color(line)
            .shadow_md()
            .child(div().min_w_0().child(notice.text))
            .children(notice.button.map(|(label, _)| {
                div()
                    .flex_none()
                    .text_color(accent)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text_button(
                        label.clone(),
                        "notice-button",
                        label,
                        |_, window, cx| Notices::press(window, cx),
                        cx,
                    ))
            }))
            .child(
                IconButton::new("close-notice", Icon::Close, texts::close())
                    .size(14.0, 26.0)
                    .press(|_, _, cx| close_notice(cx)),
            )
            .told_at_once(notice.is_problem);
        Some(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(u(FOOTER + MARGIN))
                .flex()
                .justify_center()
                .child(div().child(pill).over_video())
                .into_any_element(),
        )
    }

    fn first_start(&self, window: &Window, cx: &App) -> impl IntoElement + use<> {
        div()
            .id("serenade")
            .key_context(APP)
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .text_size(TextSize::Body)
            .line_height(relative(1.35))
            .text_color(Look::of(cx).text)
            .child(backdrop(cx))
            .child(
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(bar(div(), window, cx))
                    .child(div().flex_1().min_h_0().child(self.welcome.clone())),
            )
            .children(Self::notice(cx))
    }

    fn menu(cx: &App) -> Option<AnyElement> {
        let (menu, at) = Desk::of(cx).menu.read(cx).shown()?.clone();
        let look = Look::of(cx);
        let menu = div()
            .rounded(u(look.corners(8.0)))
            .edged(look)
            .child(menu)
            .over_video();
        let menu = anchored()
            .position(at)
            .snap_to_window_with_margin(px(8.0))
            .child(menu);
        Some(deferred(menu).with_priority(2).into_any_element())
    }

    /// The video over a page, while there is no room for it above the queue.
    fn small_video(window: &Window, cx: &App) -> Option<AnyElement> {
        let arrangement = Desk::of(cx).arrangement.read(cx);
        let (has_side, fills_window) = (arrangement.side().is_some(), arrangement.fills_window());
        let playing = Desk::of(cx).playing.read(cx);
        let watched = inside(playing.now().watched.as_ref()).filter(|_| !fills_window)?;
        let look = Look::of(cx);
        let least = LEAST_VIDEO / look.scale;
        let frame = Frame::of(window, cx);
        if has_side && frame.panel_video(least).is_some() {
            return None;
        }
        let [width, height] = frame.video_corner(has_side, least);
        let beside = if has_side {
            SIDE_PANEL + MARGIN
        } else {
            MARGIN
        };
        Some(
            div()
                .id("small-video")
                .occlude()
                .absolute()
                .right(u(beside + MARGIN))
                .bottom(u(FOOTER + MARGIN))
                .w(u(width))
                .h(u(height + VIDEO_STRIP))
                .bg(look.raised)
                .edged(look)
                .shadow_lg()
                .child(video_frame(watched, VideoSize::Corner))
                .into_any_element(),
        )
    }

    fn form(cx: &App) -> Option<AnyElement> {
        let (form, at) = Desk::of(cx).menu.read(cx).form()?.clone();
        let form = anchored()
            .position(at)
            .snap_to_window_with_margin(px(8.0))
            .child(div().child(form).over_video());
        Some(deferred(form).with_priority(1).into_any_element())
    }
}

impl Focusable for Shell {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let covers = Desk::of(cx).covers.clone();
        covers.update(cx, |covers, cx| covers.begin_draw(window, cx));
        over_video::begin_draw(cx);
        let frame = Frame::of(window, cx);
        let arrangement = Desk::of(cx).arrangement.clone();
        arrangement.update(cx, |arrangement, _| {
            arrangement.make_room_beside(!frame.side_panel_covers);
        });
        if !is_set_up(cx) {
            return self.first_start(window, cx).into_any_element();
        }
        let arrangement = Desk::of(cx).arrangement.read(cx);
        let (has_panel, fills_window) = (arrangement.side().is_some(), arrangement.fills_window());
        let shown = Desk::of(cx).router.read(cx).shown();
        let look = Look::of(cx);
        let kept = |view: gpui_kit::AnyView| {
            cached_unless_a11y(view, StyleRefinement::default().size_full(), window)
        };
        let page = div()
            .w(u(frame.page_width(has_panel) + 2.0 * PAGE_EDGE))
            .max_w_full()
            .h_full()
            .children(shown.map(|shown| match shown {
                Shown::Page(page) => kept(page.into()),
                Shown::Settings(settings) => settings.into_any_element(),
                Shown::SignIn(sign_in) => sign_in.into_any_element(),
            }));
        let main = panel(look)
            .id("main")
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .children(account::banner(cx))
            .child(div().flex_1().min_h_0().flex().justify_center().child(page));
        let side = has_panel.then(|| {
            let content = div()
                .size_full()
                .flex()
                .flex_col()
                .child(self.panel_top.clone())
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(kept(self.side.clone().into())),
                );
            let side = panel(look)
                .id("side")
                .w(u(SIDE_PANEL))
                .h_full()
                .child(content);
            if frame.side_panel_covers {
                side.occlude()
                    .absolute()
                    .right(u(MARGIN))
                    .top_0()
                    .bg(look.panel)
                    .border_1()
                    .border_color(look.line())
                    .shadow_lg()
            } else {
                side.flex_none()
            }
        });
        let middle = div().relative().flex_1().min_h_0().px(u(MARGIN));
        let playing = Desk::of(cx).playing.read(cx);
        let watched = inside(playing.now().watched.as_ref());
        let middle = match watched {
            Some(watched) if fills_window => middle.child(video_frame(watched, VideoSize::Large)),
            None if fills_window => middle.child(self.now_playing.clone()),
            _ => middle
                .flex()
                .gap(u(MARGIN))
                .child(self.sidebar.clone())
                .child(main)
                .children(side),
        };
        let root = div()
            .id("serenade")
            .key_context(APP)
            .track_focus(&self.focus);
        transport::with_keys(root)
            .capture_any_mouse_down(cx.listener(|shell, _, _, cx| {
                shell.is_using_keyboard = false;
                take_keyboard_from_video(cx);
                let shortcuts = Desk::of(cx).shortcuts.clone();
                shortcuts.update(cx, |shortcuts, cx| shortcuts.stop_asking(cx));
            }))
            .capture_key_down(cx.listener(|shell, event: &KeyDownEvent, _, _| {
                let is_walking = matches!(
                    event.keystroke.key.as_str(),
                    "tab" | "up" | "down" | "left" | "right"
                );
                shell.is_using_keyboard |= is_walking;
            }))
            .on_key_down(cx.listener(Self::key))
            .on_action(cx.listener(|shell, _: &TogglePlay, window, cx| {
                shell.toggle_play(window, cx);
            }))
            .on_action(cx.listener(|shell, _: &FindMusic, window, cx| {
                if Desk::of(cx).arrangement.read(cx).fills_window() {
                    Desk::toggle_now_playing(window, cx);
                }
                let search = shell.top_bar.read(cx).search.clone();
                search.update(cx, |search, cx| search.focus(window, cx));
            }))
            .on_action(|_: &ToggleQueue, window, cx| {
                Desk::toggle_side(Side::Queue, window, cx);
            })
            .on_action(|_: &ToggleLyrics, window, cx| {
                Desk::toggle_side(Side::Lyrics, window, cx);
            })
            .on_action(|_: &ToggleSound, window, cx| {
                Desk::toggle_side(Side::Sound, window, cx);
            })
            .on_action(|_: &ToggleNowPlaying, window, cx| {
                Desk::toggle_now_playing(window, cx);
            })
            .on_action(|_: &ToggleMini, _, cx| mini::open(cx))
            .on_action(|_: &GoBack, _, cx| {
                let router = Desk::of(cx).router.clone();
                router.update(cx, |router, cx| router.back(cx));
            })
            .on_action(|_: &GoForward, _, cx| {
                let router = Desk::of(cx).router.clone();
                router.update(cx, |router, cx| router.forward(cx));
            })
            .on_action(|_: &OpenSettings, _, cx| router::open(Route::Settings, cx))
            .on_action(|_: &LargerInterface, _, cx| resize_interface(InterfaceSize::larger, cx))
            .on_action(|_: &SmallerInterface, _, cx| resize_interface(InterfaceSize::smaller, cx))
            .on_action(|_: &UsualInterface, _, cx| {
                resize_interface(|_| InterfaceSize::default(), cx);
            })
            .on_action(cx.listener(|shell, _: &CloseTop, window, cx| shell.close_top(window, cx)))
            .relative()
            .size_full()
            .text_size(TextSize::Body)
            .line_height(relative(1.35))
            .text_color(look.text)
            .child(backdrop(cx))
            .child(
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(self.top_bar.clone())
                    .child(middle)
                    .child(self.footer.clone()),
            )
            .children(Self::small_video(window, cx))
            .children(Self::notice(cx))
            .children(Self::form(cx))
            .children(Self::menu(cx))
            .children(dialog::is_open(cx).then(|| self.dialog.clone()))
            .into_any_element()
    }
}

fn resize_interface(change: impl FnOnce(InterfaceSize) -> InterfaceSize, cx: &mut App) {
    let before = Desk::of(cx).preferences.read(cx).settings().interface_size;
    let size = change(before);
    Desk::change_settings(cx, |settings| settings.interface_size = size);
    Notice::news(texts::interface_size_is(size.percent())).show(cx);
}

fn has_video_inside(cx: &App) -> bool {
    let playing = Desk::of(cx).playing.read(cx);
    inside(playing.now().watched.as_ref()).is_some()
}

fn follow_video(was_inside: bool, is_inside: bool, cx: &mut App) {
    match (was_inside, is_inside) {
        (false, true) => Desk::arrange(cx, Arrangement::video_opens),
        (true, false) => {
            over_video::forget_place(cx);
            Desk::arrange(cx, Arrangement::video_goes);
        }
        _ => {}
    }
}

fn pause_video_inside(cx: &mut App) {
    if has_video_inside(cx) {
        Desk::play(cx, Command::Pause);
    }
}

fn take_keyboard_from_video(cx: &App) {
    if has_video_inside(cx) {
        let playing = Desk::of(cx).playing.read(cx);
        playing.tell(Command::LeaveVideoKeyboard);
    }
}

fn is_set_up(cx: &App) -> bool {
    Desk::of(cx).preferences.read(cx).settings().is_set_up
}

pub fn backdrop(cx: &App) -> AnyElement {
    let look = Look::of(cx);
    let ground = div().absolute().size_full().bg(look.base);
    let Some(glow) = look.glow.clone() else {
        return ground.into_any_element();
    };
    let picture = |picture| {
        img(gpui_kit::ImageSource::Render(picture))
            .absolute()
            .top(relative(-GLOW_OUTSIDE))
            .left(relative(-GLOW_OUTSIDE))
            .size(relative(1.0 + 2.0 * GLOW_OUTSIDE))
            .object_fit(gpui_kit::ObjectFit::Fill)
    };
    let has_motion = !cx.reduce_motion();
    ground
        .children(glow.before.filter(|_| has_motion).map(picture))
        .child(if glow.number > 0 && has_motion {
            picture(glow.now)
                .with_animation(
                    ("glow", glow.number),
                    Animation::new(FADE).with_easing(gpui_kit::ease_out_quint()),
                    |picture, part| picture.opacity(part),
                )
                .into_any_element()
        } else {
            picture(glow.now).into_any_element()
        })
        .into_any_element()
}

fn look_at_windows(cx: &mut App) {
    let windows = WindowsLook::ask(cx);
    if Look::of(cx).wishes().windows != windows {
        Look::change(cx, |wishes| wishes.windows = windows);
    }
}

fn close_notice(cx: &mut App) {
    let notices = Desk::of(cx).notices.clone();
    notices.update(cx, |notices, cx| notices.close(cx));
}
