use std::{
    future::pending,
    io,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};

use gpui_kit::{Role, TestAppContext, test::TestWindowExt};
use serenade_core::Version;
use serenade_services::{
    Cause, Update,
    update::{Installer, SYSTEM},
};

use super::Stand;
use crate::{
    catalogue::{Answer, Trouble},
    desk::Desk,
    router::Route,
    updates::{Courier, Step},
};

const TALL: [f32; 2] = [1200.0, 5200.0];

/// A courier that brings what a test puts into it.
#[derive(Default)]
pub struct Post {
    newest: Mutex<Option<Update>>,
    asked: Mutex<Vec<Cause>>,
    installed: Mutex<Vec<PathBuf>>,
    is_portable: AtomicBool,
    is_damaged: AtomicBool,
    is_slow: AtomicBool,
    is_metered: AtomicBool,
    fetched: Mutex<usize>,
}

impl Courier for Arc<Post> {
    fn can_look(&self) -> bool {
        true
    }

    fn can_install(&self) -> bool {
        !self.is_portable.load(Relaxed)
    }

    fn known(&self) -> Option<Update> {
        None
    }

    fn look(&self, cause: Cause) -> Answer<Option<Update>> {
        self.asked.lock().unwrap().push(cause);
        let newest = self.newest.lock().unwrap().clone();
        Box::pin(async { Ok(newest) })
    }

    fn fetch(&self, update: &Update) -> Answer<PathBuf> {
        *self.fetched.lock().unwrap() += 1;
        let file = PathBuf::from(&update.installer.file);
        if self.is_slow.load(Relaxed) {
            return Box::pin(pending());
        }
        let is_damaged = self.is_damaged.load(Relaxed);
        Box::pin(async move {
            if is_damaged {
                Err(Trouble::Changed("the installer is damaged".to_owned()))
            } else {
                Ok(file)
            }
        })
    }

    fn install(&self, installer: PathBuf) -> io::Result<()> {
        self.installed.lock().unwrap().push(installer);
        Ok(())
    }

    fn may_fetch_unasked(&self) -> bool {
        !self.is_metered.load(Relaxed)
    }
}

fn newer() -> Update {
    let version: Version = "99.1.0".parse().unwrap();
    Update {
        version,
        installer: Installer {
            system: SYSTEM.to_owned(),
            file: format!("Serenade-{version}-setup.exe"),
            bytes: 17 << 20,
            sha256: "0".repeat(64),
        },
    }
}

impl Stand {
    fn pass_an_hour(cx: &mut TestAppContext) {
        cx.executor().advance_clock(Duration::from_mins(61));
        cx.run_until_parked();
    }

    fn release(&self, cx: &mut TestAppContext) {
        *self.post.newest.lock().unwrap() = Some(newer());
        Self::pass_an_hour(cx);
    }

    fn installed(&self) -> usize {
        self.post.installed.lock().unwrap().len()
    }

    fn text_of_dialog(&self, cx: &mut TestAppContext) -> String {
        self.act(cx, |window, _| {
            let dialog = window.find("update");
            dialog.description().unwrap_or_default().to_owned()
        })
    }
}

#[gpui_kit::test]
async fn a_new_version_is_downloaded_without_a_question(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    let fetched = || *stand.post.fetched.lock().unwrap();
    let is_ready =
        |cx: &mut TestAppContext| cx.update(|cx| Desk::of(cx).updates.read(cx).is_ready(&newer()));
    stand.post.is_metered.store(true, Relaxed);
    stand.release(cx);
    assert_eq!((fetched(), is_ready(cx)), (0, false));
    stand.post.is_metered.store(false, Relaxed);
    Stand::pass_an_hour(cx);
    Stand::pass_an_hour(cx);
    assert_eq!((fetched(), is_ready(cx)), (1, true));
    assert_eq!(stand.installed(), 0);
    stand.act(cx, |window, cx| window.click("update-app", cx));
    assert!(stand.text_of_dialog(cx).contains("is downloaded"));
    stand.act(cx, |window, cx| window.click("update-now", cx));
    assert_eq!(stand.installed(), 1);
}

#[gpui_kit::test]
async fn a_damaged_version_is_not_downloaded_every_hour(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.post.is_damaged.store(true, Relaxed);
    stand.release(cx);
    Stand::pass_an_hour(cx);
    assert_eq!(*stand.post.fetched.lock().unwrap(), 1);
}

#[gpui_kit::test]
async fn a_new_version_waits_in_the_sidebar_and_asks_before_it_comes(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    assert!(!stand.sees_id("update-app", cx));
    stand.post.is_metered.store(true, Relaxed);
    stand.release(cx);
    assert!(stand.sees_id("update-app", cx));
    assert!(!stand.sees_id("update", cx));
    let asked = stand.post.asked.lock().unwrap().clone();
    assert!(asked.iter().all(|cause| *cause == Cause::NewDay));

    stand.act(cx, |window, cx| window.click("update-app", cx));
    let role = stand.act(cx, |window, _| window.find("update").role());
    assert_eq!(role, Some(Role::Dialog));
    assert!(stand.text_of_dialog(cx).contains("17 MB"));
    stand.act(cx, |window, cx| window.click("update-later", cx));
    assert!(!stand.sees_id("update", cx) && stand.sees_id("update-app", cx));
    assert_eq!(stand.installed(), 0);

    stand.act(cx, |window, cx| window.click("update-app", cx));
    stand.act(cx, |window, cx| window.click("update-now", cx));
    assert_eq!(stand.installed(), 1);
}

#[gpui_kit::test]
async fn a_damaged_download_is_told_and_not_started(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.release(cx);
    stand.post.is_damaged.store(true, Relaxed);
    stand.act(cx, |window, cx| window.click("update-app", cx));
    stand.act(cx, |window, cx| window.click("update-now", cx));
    assert!(stand.text_of_dialog(cx).contains("damaged"));
    assert_eq!(stand.installed(), 0);
    stand.act(cx, |window, cx| window.click("update-page", cx));
    let page = cx.opened_url().unwrap();
    assert!(page.ends_with("/releases/tag/v99.1.0"), "{page}");
    stand.post.is_damaged.store(false, Relaxed);
    stand.act(cx, |window, cx| window.click("update-now", cx));
    assert_eq!(stand.installed(), 1);
}

#[gpui_kit::test]
async fn escape_stops_the_download(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.release(cx);
    stand.post.is_slow.store(true, Relaxed);
    stand.act(cx, |window, cx| window.click("update-app", cx));
    stand.act(cx, |window, cx| window.click("update-now", cx));
    let step =
        |cx: &mut TestAppContext| cx.update(|cx| Desk::of(cx).updates.read(cx).step().clone());
    assert_eq!(step(cx), Step::Fetching);
    assert!(stand.sees_id("update-stop", cx) && !stand.sees_id("update-now", cx));
    stand.press(&["escape"], cx);
    assert_eq!(step(cx), Step::Resting);
    assert!(!stand.sees_id("update", cx));
}

#[gpui_kit::test]
async fn a_portable_copy_only_tells(cx: &mut TestAppContext) {
    let stand = Stand::new(cx).await;
    stand.post.is_portable.store(true, Relaxed);
    stand.release(cx);
    stand.act(cx, |window, cx| window.click("update-app", cx));
    assert!(!stand.sees_id("update-now", cx));
    assert!(stand.text_of_dialog(cx).contains("cannot replace itself"));
    stand.act(cx, |window, cx| window.click("update-page", cx));
    assert!(cx.opened_url().is_some());
}

#[gpui_kit::test]
async fn nobody_is_asked_when_it_is_switched_off_or_not_set_up(cx: &mut TestAppContext) {
    let stand = Stand::with([1200.0, 800.0], false, cx).await;
    stand.release(cx);
    assert!(stand.post.asked.lock().unwrap().is_empty());
    cx.update(|cx| {
        Desk::change_settings(cx, |settings| {
            settings.is_set_up = true;
            settings.check_updates = false;
        });
    });
    Stand::pass_an_hour(cx);
    assert!(stand.post.asked.lock().unwrap().is_empty());
}

#[gpui_kit::test]
async fn settings_look_at_once(cx: &mut TestAppContext) {
    let stand = Stand::sized(TALL, cx).await;
    stand.open(Route::Settings, cx).await;
    stand.act(cx, |window, cx| window.click("look-for-update", cx));
    assert_eq!(stand.post.asked.lock().unwrap().last(), Some(&Cause::Asked));
    assert!(!stand.sees_id("offer-update", cx));
    *stand.post.newest.lock().unwrap() = Some(newer());
    stand.act(cx, |window, cx| window.click("look-for-update", cx));
    stand.act(cx, |window, cx| window.click("offer-update", cx));
    assert!(stand.sees_id("update", cx));
    stand.press(&["escape"], cx);
    stand.act(cx, |window, cx| window.click("check-updates", cx));
    assert!(!stand.sees_id("update-app", cx));
}
