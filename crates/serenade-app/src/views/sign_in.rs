use gpui_kit::{
    AnyElement, App, AppContext, Context, Entity, FocusHandle, Focusable, FontWeight, Render, Role,
    SharedString, TestSupportExt, Window,
    component::input::{Textarea, TextareaState},
    div,
    prelude::*,
};
use serenade_core::brand;

use crate::{
    catalogue::Trouble,
    desk::Desk,
    household,
    notices::WEBVIEW_DOWNLOAD,
    playing::describe,
    registry::SignInEnd,
    texts,
    theme::Look,
    ui::{
        Button, EdgeExt, Icon, Space, SpokenExt, TextSize, heading, prose, scrolling, text_button,
        u,
    },
};

/// With a fixed number of rows the Tab key leaves the field instead of writing a tab.
const PASTE_ROWS: usize = 5;
const PASTE_FIELD: f32 = 110.0;

pub struct SignInView {
    focus: FocusHandle,
    pasted: Option<Entity<TextareaState>>,
    shows_other_way: bool,
    is_checking: bool,
}

impl SignInView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let household = Desk::of(cx).household.clone();
        cx.observe(&household, |view, household, cx| {
            let household = household.read(cx);
            view.is_checking &= household.is_signing_in();
            view.shows_other_way |= household.last_sign_in() == Some(&Ok(SignInEnd::Refused));
            cx.notify();
        })
        .detach();
        Self {
            focus: cx.focus_handle(),
            pasted: None,
            shows_other_way: false,
            is_checking: false,
        }
    }

    fn pasted(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<TextareaState> {
        let field = self.pasted.get_or_insert_with(|| {
            cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(PASTE_ROWS, PASTE_ROWS)
                    .placeholder(texts::paste_here())
            })
        });
        field.clone()
    }

    fn use_pasted(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.pasted.clone() else {
            return;
        };
        let headers = field.read(cx).value();
        if headers.trim().is_empty() {
            field.update(cx, |field, cx| field.focus(window, cx));
            return;
        }
        field.update(cx, |field, cx| field.set_value("", window, cx));
        self.is_checking = true;
        household::with(cx, |household, cx| household.sign_in_with(&headers, cx));
    }

    fn state(&self, cx: &App) -> AnyElement {
        let household = household::of(cx);
        if household.is_signing_in() {
            let text = if self.is_checking {
                texts::sign_in_checking()
            } else {
                texts::sign_in_waiting()
            };
            return div()
                .flex()
                .items_center()
                .gap(Space::Part)
                .child(
                    Button::new("stop-sign-in", texts::cancel())
                        .press(|_, _, cx| household::with(cx, |it, cx| it.stop_sign_in(cx))),
                )
                .child(said(Role::Status, text).test_support().told_at_once(false))
                .into_any_element();
        }
        let start = Button::new("sign-in-google", texts::sign_in_google())
            .icon(Icon::SignIn)
            .main()
            .press(|_, _, cx| household::with(cx, |household, cx| household.sign_in(cx)));
        let needs_webview = household.last_sign_in() == Some(&Ok(SignInEnd::NoWebview));
        div()
            .flex()
            .flex_col()
            .gap(Space::Part)
            .children(household.last_sign_in().and_then(outcome).map(|text| {
                said(Role::Alert, text)
                    .text_color(Look::of(cx).accent)
                    .test_support()
                    .told_at_once(true)
            }))
            .child(
                div()
                    .flex()
                    .gap(Space::Near)
                    .child(start)
                    .when(needs_webview, |buttons| {
                        buttons.child(
                            Button::new("get-webview", texts::get_webview())
                                .icon(Icon::Open)
                                .press(|_, _, cx| cx.open_url(WEBVIEW_DOWNLOAD)),
                        )
                    }),
            )
            .into_any_element()
    }

    fn other_way(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let field = self.pasted(window, cx);
        let look = Look::of(cx);
        let (raised, muted, corners) = (look.raised, look.muted, look.corners(8.0));
        let steps = [
            texts::other_way_open(),
            texts::other_way_find(),
            texts::other_way_copy(),
            texts::other_way_paste(),
        ];
        let steps = steps.into_iter().enumerate().map(|(number, step)| {
            div()
                .flex()
                .gap(Space::Near)
                .child(
                    div()
                        .w(u(18.0))
                        .flex_none()
                        .text_color(muted)
                        .child(format!("{}.", number + 1)),
                )
                .child(div().flex_1().min_w_0().child(prose(step)))
        });
        div()
            .flex()
            .flex_col()
            .gap(Space::Near)
            .children(steps)
            .child(
                div()
                    .mt(Space::Tight)
                    .p(Space::Tight)
                    .rounded(u(corners))
                    .bg(raised.opacity(0.7))
                    .edged(look)
                    .child(
                        Textarea::new(&field)
                            .h(u(PASTE_FIELD))
                            .appearance(false)
                            .aria_label(texts::paste_here()),
                    ),
            )
            .child(
                div().flex().child(
                    Button::new("use-pasted", texts::use_this_sign_in())
                        .press(cx.listener(|view, _, window, cx| view.use_pasted(window, cx))),
                ),
            )
            .into_any_element()
    }
}

impl Focusable for SignInView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SignInView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let other_way = self.shows_other_way.then(|| self.other_way(window, cx));
        let muted = Look::of(cx).muted;
        let small = |text: SharedString| {
            let small = div().text_size(TextSize::Note).text_color(muted);
            small.child(prose(text))
        };
        let toggle = cx.listener(|view, _, _, cx| {
            view.shows_other_way = !view.shows_other_way;
            cx.notify();
        });
        let area = div()
            .id("sign-in-page")
            .role(Role::Main)
            .aria_label(texts::sign_in())
            .track_focus(&self.focus)
            .size_full();
        scrolling(area, "sign-in-scroll", window, cx)
            .test_support()
            .px(Space::Wide)
            .pt(Space::Wide)
            .pb(Space::Wide)
            .child(
                div()
                    .max_w(u(600.0))
                    .flex()
                    .flex_col()
                    .gap(Space::Block)
                    .child(
                        div()
                            .text_size(TextSize::Page)
                            .line_height(u(36.0))
                            .font_weight(FontWeight::BOLD)
                            .child(heading(texts::sign_in())),
                    )
                    .child(prose(texts::sign_in_what()))
                    .child(self.state(cx))
                    .child(small(texts::sign_in_safety(brand::NAME)))
                    .child(small(texts::sign_in_risk()))
                    .child(
                        div()
                            .flex()
                            .font_weight(FontWeight::MEDIUM)
                            .child(text_button(
                                texts::other_way(),
                                "other-way",
                                texts::other_way(),
                                toggle,
                                cx,
                            )),
                    )
                    .children(other_way),
            )
    }
}

fn said(role: Role, text: SharedString) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id("sign-in-state")
        .role(role)
        .aria_label(text.clone())
        .child(text)
}

fn outcome(end: &Result<SignInEnd, Trouble>) -> Option<SharedString> {
    Some(match end {
        Ok(SignInEnd::Done) => return None,
        Ok(SignInEnd::Closed) => texts::sign_in_closed(),
        Ok(SignInEnd::Refused) => texts::sign_in_refused(),
        Ok(SignInEnd::NotAccepted) => texts::sign_in_not_accepted(),
        Ok(SignInEnd::NoWebview) => texts::needs_webview(),
        Err(trouble) => texts::sign_in_failed(describe(trouble).to_string()),
    })
}
