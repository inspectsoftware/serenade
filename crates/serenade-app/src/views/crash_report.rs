use gpui_kit::{App, ClipboardItem, Role, TestSupportExt, Window, div, prelude::*};
use serenade_core::brand;

use super::dialog::{self, Content};
use crate::{
    arrangement::{Dialog, Presence},
    crash::{Report, Reports},
    desk::Desk,
    notices::Notice,
    texts,
    theme::Look,
    ui::{Button, Icon, Space, TextSize, focus_ring, scrolling, u},
};

const MONOSPACED: &str = "Consolas";

/// Tells once that the app crashed, as soon as somebody can see it.
pub fn offer_unread(cx: &mut App) {
    if unread(cx).is_none() {
        return;
    }
    let arrangement = Desk::of(cx).arrangement.clone();
    if arrangement.read(cx).presence == Presence::Shown {
        return offer(cx);
    }
    let mut is_told = false;
    cx.observe(&arrangement, move |arrangement, cx| {
        if !is_told && arrangement.read(cx).presence == Presence::Shown {
            is_told = true;
            offer(cx);
        }
    })
    .detach();
}

fn unread(cx: &App) -> Option<Report> {
    Desk::of(cx).folders.crashes.as_ref()?.unread()
}

fn offer(cx: &mut App) {
    let Some(report) = unread(cx) else {
        return;
    };
    with_report(
        Notice::problem(texts::crashed_last_time(brand::NAME)),
        report,
    )
    .staying()
    .show(cx);
    if let Some(reports) = &Desk::of(cx).folders.crashes {
        reports.mark_read();
    }
}

/// Lets a notice about a crash show what was written about it.
pub fn with_newest(notice: Notice, cx: &App) -> Notice {
    let reports = Desk::of(cx).folders.crashes.as_ref();
    match reports.and_then(Reports::newest) {
        Some(report) => with_report(notice, report),
        None => notice,
    }
}

fn with_report(notice: Notice, report: Report) -> Notice {
    notice.leading(texts::show_report(), move |_, cx| {
        dialog::show(Dialog::CrashReport(report.clone()), cx);
    })
}

pub fn content(report: &Report, window: &mut Window, cx: &mut App) -> Content {
    let look = Look::of(cx);
    let (corners, ground) = (look.corners(8.0), look.base);
    let line = look.line();
    let text = div()
        .id("report-text")
        .role(Role::Document)
        .aria_label(report.text.clone())
        .tab_index(0)
        .focus_visible(focus_ring(cx));
    let text = scrolling(text, "report-scroll", window, cx)
        .test_support()
        .max_h(u(360.0))
        .min_h(u(60.0))
        .p(Space::Part)
        .rounded(u(corners))
        .bg(ground)
        .border_1()
        .border_color(line)
        .font_family(MONOSPACED)
        .text_size(TextSize::Small)
        .child(report.text.clone());
    let copied = report.text.clone();
    let copy = Button::new("copy-report", texts::copy_report()).press(move |_, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
        Notice::news(texts::report_copied()).show(cx);
    });
    let to_send = report.clone();
    let issue = Button::new("open-issue", texts::open_issue())
        .main()
        .icon(Icon::Open)
        .press(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(to_send.text.clone()));
            if let Some(address) = to_send.issue() {
                cx.open_url(address.as_str());
            }
        });
    let close = Button::new("close-report", texts::close())
        .press(|_, window, cx| dialog::leave(window, cx));
    Content {
        id: "crash-report",
        width: 680.0,
        title: texts::crash_report(),
        text: texts::crash_report_text(),
        hint: Some(texts::open_issue_hint()),
        body: Some(text.into_any_element()),
        buttons: vec![issue, copy, close],
        on_enter: None,
    }
}
