use gpui_kit::{
    AnyElement, App, Context, FontWeight, Render, Role, SharedString, TestSupportExt, Window,
    component::switch::Switch, div, prelude::*,
};
use serenade_core::{brand, settings::Settings};

use crate::{
    desk::Desk,
    router::{self, Route},
    texts,
    theme::Look,
    ui::{Button, EdgeExt, Edges, Icon, Space, TextSize, heading, prose, scrolling, u},
    updates,
};

pub struct Welcome;

impl Welcome {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let preferences = Desk::of(cx).preferences.clone();
        cx.observe(&preferences, |_, _, cx| cx.notify()).detach();
        Self
    }

    fn choice(
        id: &'static str,
        label: SharedString,
        hint: SharedString,
        is_on: bool,
        set: fn(&mut Settings, bool),
        cx: &Context<Self>,
    ) -> AnyElement {
        let muted = Look::of(cx).muted;
        div()
            .id(id)
            .role(Role::Group)
            .aria_label(label.clone())
            .px(Space::Block)
            .py(Space::Part)
            .flex()
            .items_center()
            .gap(Space::Wide)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_weight(FontWeight::MEDIUM).child(label.clone()))
                    .child(
                        div()
                            .text_size(TextSize::Note)
                            .text_color(muted)
                            .child(prose(hint)),
                    ),
            )
            .child(
                Switch::new(id)
                    .checked(is_on)
                    .accessibility_label(label)
                    .on_click(move |is_on, _, cx| {
                        Desk::change_settings(cx, |settings| set(settings, *is_on))
                    }),
            )
            .into_any_element()
    }
}

impl Render for Welcome {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = Desk::of(cx).preferences.read(cx).settings().clone();
        let updates = updates::of(cx).can_look().then(|| {
            let (label, hint) = updates::of(cx).wording();
            Self::choice(
                "welcome-updates",
                label,
                hint,
                settings.check_updates,
                |settings, is_on| settings.check_updates = is_on,
                cx,
            )
        });
        let choices = [
            Self::choice(
                "welcome-lrclib",
                texts::lrclib_lyrics(),
                texts::lrclib_lyrics_hint(),
                settings.lrclib_lyrics,
                |settings, is_on| settings.lrclib_lyrics = is_on,
                cx,
            ),
            Self::choice(
                "welcome-sponsorblock",
                texts::skip_parts_without_music(),
                texts::skip_parts_without_music_hint(),
                settings.skip_parts_without_music,
                |settings, is_on| settings.skip_parts_without_music = is_on,
                cx,
            ),
            Self::choice(
                "welcome-fixes",
                texts::fetch_fixes(),
                texts::fetch_fixes_hint(),
                settings.fetch_fixes,
                |settings, is_on| settings.fetch_fixes = is_on,
                cx,
            ),
            Self::choice(
                "welcome-discord",
                texts::discord(),
                texts::discord_hint(),
                settings.discord.is_on,
                |settings, is_on| settings.discord.is_on = is_on,
                cx,
            ),
        ];
        let look = Look::of(cx);
        let (raised, muted, corners) = (look.raised, look.muted, look.corners(10.0));
        let edges = Edges::from(look);
        div()
            .id("welcome")
            .role(Role::Main)
            .aria_label(texts::welcome(brand::NAME))
            .test_support()
            .size_full()
            .px(Space::Wide)
            .pt(Space::Part)
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(
                scrolling(div().id("welcome-texts"), "welcome-scroll", window, cx)
                    .min_h_0()
                    .w_full()
                    .max_w(u(560.0))
                    .flex()
                    .flex_col()
                    .gap(Space::Block)
                    .child(
                        div()
                            .text_size(TextSize::Page)
                            .font_weight(FontWeight::BOLD)
                            .child(heading(texts::welcome(brand::NAME))),
                    )
                    .child(div().child(prose(texts::welcome_what())))
                    .child(
                        div()
                            .rounded(u(corners))
                            .bg(raised.opacity(0.5))
                            .edged(edges)
                            .children(choices)
                            .children(updates),
                    )
                    .child(
                        div()
                            .text_size(TextSize::Note)
                            .text_color(muted)
                            .child(prose(texts::welcome_terms())),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .max_w(u(560.0))
                    .py(Space::Block)
                    .flex()
                    .flex_wrap()
                    .gap(Space::Near)
                    .child(
                        Button::new("welcome-sign-in", texts::sign_in())
                            .icon(Icon::SignIn)
                            .main()
                            .press(|_, _, cx| {
                                finish(cx);
                                router::open(Route::SignIn, cx);
                            }),
                    )
                    .child(
                        Button::new("welcome-done", texts::continue_without_account())
                            .press(|_, _, cx| finish(cx)),
                    ),
            )
    }
}

fn finish(cx: &mut App) {
    Desk::change_settings(cx, |settings| {
        settings.is_set_up = true;
        settings.knows_about_discord = true;
    });
    router::open(Route::Home, cx);
}
