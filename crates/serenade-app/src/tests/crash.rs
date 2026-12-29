use std::io::Write;

use gpui_kit::{Role, TestAppContext, test::TestWindowExt};
use jiff::Timestamp;

use super::Stand;
use crate::{
    arrangement::Presence,
    crash::{Kind, Reports},
    desk::Desk,
    router::Route,
    views::crash_report,
};

const TALL: [f32; 2] = [1200.0, 5200.0];

impl Stand {
    fn after_a_crash(&self, cx: &mut TestAppContext) -> Reports {
        let reports = Reports::in_folder(self.folder.path().join("crashes"));
        let mut file = reports.begin(Kind::Crash, Timestamp::now()).unwrap();
        writeln!(file, "Error: as planned").unwrap();
        cx.update(|cx| cx.global_mut::<Desk>().folders.crashes = Some(reports.clone()));
        reports
    }
}

#[gpui_kit::test]
async fn a_crash_is_offered_once_and_its_report_shown(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    let reports = stand.after_a_crash(cx);
    cx.update(crash_report::offer_unread);
    assert_eq!(reports.unread(), None);
    cx.executor().advance_clock(super::PATIENCE * 10);
    stand.act(cx, |window, cx| window.click("notice-button", cx));
    let (dialog, text) = stand.act(cx, |window, _| {
        let text = window.find("report-text").label().map(str::to_owned);
        (window.find("crash-report").role(), text)
    });
    assert_eq!(dialog, Some(Role::Dialog));
    assert_eq!(text.as_deref(), Some("Error: as planned\n"));
    assert!(!stand.sees_id("notice", cx));

    stand.act(cx, |window, cx| window.click("copy-report", cx));
    let copied = cx.update(|cx| cx.read_from_clipboard()?.text());
    assert_eq!(copied.as_deref(), Some("Error: as planned\n"));
    stand.act(cx, |window, cx| window.click("open-issue", cx));
    let opened = cx.opened_url().unwrap();
    assert!(
        opened.contains("/issues/new?template=crash.yml&title=as+planned"),
        "{opened}"
    );
    stand.press(&["escape"], cx);
    assert!(!stand.sees_id("crash-report", cx));
    cx.update(crash_report::offer_unread);
    assert!(!stand.sees_id("notice-button", cx));
}

#[gpui_kit::test]
async fn a_crash_is_told_when_the_window_leaves_the_tray(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    let reports = stand.after_a_crash(cx);
    cx.update(|cx| {
        Desk::arrange(cx, |arrangement| arrangement.presence = Presence::Hidden);
        crash_report::offer_unread(cx);
    });
    assert!(!stand.sees_id("notice-button", cx));
    assert!(reports.unread().is_some());
    cx.update(|cx| Desk::arrange(cx, |arrangement| arrangement.presence = Presence::Shown));
    assert!(stand.sees_id("notice-button", cx));
    assert!(reports.unread().is_none());
}

#[gpui_kit::test]
async fn the_newest_report_is_in_the_settings(cx: &mut TestAppContext) {
    let stand = Stand::sized(TALL, cx).await;
    stand.open(Route::Settings, cx).await;
    assert!(!stand.sees_id("show-report", cx));
    assert!(stand.sees_id("crashes", cx));
    stand.after_a_crash(cx);
    stand.act(cx, |window, _| window.refresh());
    stand.act(cx, |window, cx| window.click("show-report", cx));
    assert!(stand.sees_id("crash-report", cx));
    stand.press(&["tab", "tab", "tab", "tab", "tab"], cx);
    stand.act(cx, |window, cx| window.click("close-report", cx));
    assert!(!stand.sees_id("crash-report", cx));
}
