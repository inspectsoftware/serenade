use gpui_kit::{
    AnyElement, App, Context, FocusHandle, FontWeight, KeyDownEvent, Render, Role, SharedString,
    TestSupportExt, Window, component::FocusTrapElement, div, prelude::*,
};

use super::{close_question, crash_report, update};
use crate::{
    arrangement::Dialog,
    desk::Desk,
    theme::Look,
    ui::{Button, Space, TextSize, heading, prose, u},
    updates,
};

type Act = fn(&mut Window, &mut App);

/// A question or text in front of everything else.
pub struct DialogView {
    focus: FocusHandle,
}

pub struct Content {
    pub id: &'static str,
    pub width: f32,
    pub title: SharedString,
    pub text: SharedString,
    pub hint: Option<SharedString>,
    pub body: Option<AnyElement>,
    pub buttons: Vec<Button>,
    pub on_enter: Option<Act>,
}

impl DialogView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let updates = Desk::of(cx).updates.clone();
        cx.observe(&updates, |_, _, cx| cx.notify()).detach();
        Self {
            focus: cx.focus_handle(),
        }
    }

    pub fn take_focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus, cx);
    }
}

pub fn show(dialog: Dialog, cx: &mut App) {
    Desk::arrange(cx, |arrangement| arrangement.dialog = Some(dialog));
}

pub fn is_open(cx: &App) -> bool {
    Desk::of(cx).arrangement.read(cx).dialog.is_some()
}

pub fn leave(window: &mut Window, cx: &mut App) {
    let dialog = Desk::of(cx).arrangement.read(cx).dialog.clone();
    if let Some(Dialog::Update(_)) = dialog {
        updates::with(cx, |updates, cx| updates.stop(cx));
    }
    Desk::arrange(cx, |arrangement| arrangement.dialog = None);
    Desk::rest_focus(window, cx);
}

impl Render for DialogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = Look::of(cx);
        let (panel, base, muted) = (look.raised, look.base, look.muted);
        let (line, corners) = (look.line(), look.corners(14.0));
        let content = match Desk::of(cx).arrangement.read(cx).dialog.clone() {
            None => return div(),
            Some(Dialog::CloseQuestion) => close_question::content(),
            Some(Dialog::CrashReport(report)) => crash_report::content(&report, window, cx),
            Some(Dialog::Update(update)) => update::content(&update, cx),
        };
        let Content {
            id,
            width,
            title,
            text,
            hint,
            body,
            buttons,
            on_enter,
        } = content;
        let card = div()
            .id(id)
            .role(Role::Dialog)
            .aria_label(title.clone())
            .aria_description(text.clone())
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "enter"
                    && let Some(act) = on_enter
                {
                    act(window, cx);
                }
            })
            .w(u(width))
            .max_w_full()
            .max_h_full()
            .p(Space::Wide)
            .flex()
            .flex_col()
            .gap(Space::Part)
            .rounded(u(corners))
            .bg(panel)
            .border_1()
            .border_color(line)
            .shadow_lg()
            .child(
                div()
                    .text_size(TextSize::Head)
                    .font_weight(FontWeight::BOLD)
                    .child(heading(title)),
            )
            .child(div().child(prose(text)))
            .children(body)
            .children(hint.map(|hint| {
                div()
                    .text_size(TextSize::Note)
                    .text_color(muted)
                    .child(prose(hint))
            }))
            .child(
                div()
                    .mt(Space::Close)
                    .flex()
                    .flex_wrap()
                    .gap(Space::Near)
                    .children(buttons),
            )
            .test_support()
            .focus_trap(id, &self.focus);
        div()
            .absolute()
            .inset_0()
            .occlude()
            .p(Space::Wide)
            .flex()
            .items_center()
            .justify_center()
            .bg(base.opacity(0.7))
            .child(card)
    }
}
