mod online;
#[cfg(feature = "test-update")]
mod rehearsal;

use std::{io, path::PathBuf, time::Duration};

use gpui_kit::{App, Context, SharedString, Task};
use serenade_core::{Version, brand};
#[cfg(not(feature = "test-update"))]
use serenade_services::Keys;
use serenade_services::{Cause, Update};

pub use self::online::{OnlineCourier, install_waiting};
#[cfg(feature = "test-update")]
pub use self::rehearsal::{keys, updates_from_this_pc};
use crate::{
    arrangement::Dialog,
    catalogue::{Answer, Trouble},
    desk::Desk,
    playing::describe,
    texts,
    views::dialog,
};

/// The keys that a release has to be signed with.
#[cfg(not(feature = "test-update"))]
pub fn keys() -> Keys {
    Keys::built_in()
}

const BETWEEN_LOOKS: Duration = Duration::from_hours(1);

/// Brings news about versions of the app, and the versions themselves.
pub trait Courier: Send + Sync {
    /// Whether this build can tell a real update from a wrong one.
    fn can_look(&self) -> bool;
    /// Whether this copy of the app can be replaced, or only be told about a new version.
    fn can_install(&self) -> bool;
    /// The update that was found before.
    fn known(&self) -> Option<Update>;
    /// `None`: there is nothing newer.
    fn look(&self, cause: Cause) -> Answer<Option<Update>>;
    fn fetch(&self, update: &Update) -> Answer<PathBuf>;
    /// Starts the installer, which waits for the end of this app and starts the new one.
    fn install(&self, installer: PathBuf) -> io::Result<()>;
    /// Whether the network is free to use without a question.
    fn may_fetch_unasked(&self) -> bool;
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Resting,
    Looking,
    /// Nothing newer was there a moment ago.
    IsNewest,
    Fetching,
    Failed(SharedString),
}

pub struct Updates {
    courier: Box<dyn Courier>,
    found: Option<Update>,
    /// Its installer is on this PC and is started by the next start of the app.
    ready: Option<Version>,
    damaged: Option<Version>,
    step: Step,
    work: Option<Task<()>>,
    _watch: Task<()>,
}

pub fn with(cx: &mut App, act: impl FnOnce(&mut Updates, &mut Context<Updates>)) {
    let updates = Desk::of(cx).updates.clone();
    updates.update(cx, act);
}

pub fn of(cx: &App) -> &Updates {
    Desk::of(cx).updates.read(cx)
}

/// The update to tell about without being asked.
pub fn to_tell(cx: &App) -> Option<&Update> {
    let wants_to_know = Desk::of(cx).preferences.read(cx).settings().check_updates;
    of(cx).found.as_ref().filter(|_| wants_to_know)
}

/// Offers the update that was found.
pub fn offer(cx: &mut App) {
    if let Some(update) = of(cx).found.clone() {
        dialog::show(Dialog::Update(update), cx);
    }
}

impl Updates {
    pub fn new(courier: Box<dyn Courier>, cx: &mut Context<Self>) -> Self {
        let watch = cx.spawn(async move |updates, cx| {
            while let Ok(answer) = updates.update(cx, Self::look_if_wanted) {
                if let Some(answer) = answer
                    && let Ok(found) = answer.await
                {
                    let _ = updates.update(cx, |updates, cx| {
                        updates.found = found;
                        cx.notify();
                    });
                }
                if let Ok(Some((version, installer))) = updates.update(cx, Self::fetch_if_wanted) {
                    let installer = installer.await;
                    let _ = updates.update(cx, |updates, cx| {
                        match installer {
                            Ok(_) => updates.ready = Some(version),
                            Err(Trouble::Changed(_)) => updates.damaged = Some(version),
                            Err(_) => {}
                        }
                        cx.notify();
                    });
                }
                cx.background_executor().timer(BETWEEN_LOOKS).await;
            }
        });
        Self {
            found: courier.known(),
            courier,
            ready: None,
            damaged: None,
            step: Step::default(),
            work: None,
            _watch: watch,
        }
    }

    pub fn found(&self) -> Option<&Update> {
        self.found.as_ref()
    }

    /// What the switch says: a copy that cannot replace itself only tells.
    pub fn wording(&self) -> (SharedString, SharedString) {
        if self.can_install() {
            let hint = texts::update_by_itself_hint(brand::NAME);
            (texts::update_by_itself(), hint)
        } else {
            (texts::check_updates(), texts::check_updates_hint())
        }
    }

    pub fn is_ready(&self, update: &Update) -> bool {
        self.ready == Some(update.version)
    }

    pub fn step(&self) -> &Step {
        &self.step
    }

    pub fn can_look(&self) -> bool {
        self.courier.can_look()
    }

    pub fn can_install(&self) -> bool {
        self.courier.can_install()
    }

    pub fn look(&mut self, cx: &mut Context<Self>) {
        self.step = Step::Looking;
        let answer = self.courier.look(Cause::Asked);
        self.work = Some(cx.spawn(async move |updates, cx| {
            let answer = answer.await;
            let _ = updates.update(cx, |updates, cx| {
                updates.step = match answer {
                    Ok(found) => {
                        updates.found = found;
                        match updates.found {
                            Some(_) => Step::Resting,
                            None => Step::IsNewest,
                        }
                    }
                    Err(trouble) => Step::Failed(why(&trouble)),
                };
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Downloads the update, hands over to its installer and ends the app.
    pub fn install(&mut self, update: &Update, cx: &mut Context<Self>) {
        self.step = Step::Fetching;
        let answer = self.courier.fetch(update);
        self.work = Some(cx.spawn(async move |updates, cx| {
            let answer = answer.await;
            let _ = updates.update(cx, |updates, cx| {
                let started = match answer {
                    Ok(installer) => updates.courier.install(installer).map_err(|error| {
                        tracing::error!(%error, "the installer cannot be started");
                        texts::installer_does_not_start()
                    }),
                    Err(trouble) => Err(why(&trouble)),
                };
                match started {
                    Ok(()) => cx.quit(),
                    Err(why) => updates.step = Step::Failed(why),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        self.work = None;
        self.step = Step::Resting;
        cx.notify();
    }

    fn look_if_wanted(&mut self, cx: &mut Context<Self>) -> Option<Answer<Option<Update>>> {
        let settings = Desk::of(cx).preferences.read(cx).settings().in_force();
        let may_look = settings.check_updates && self.can_look();
        may_look.then(|| self.courier.look(Cause::NewDay))
    }

    fn fetch_if_wanted(&mut self, cx: &mut Context<Self>) -> Option<(Version, Answer<PathBuf>)> {
        let settings = Desk::of(cx).preferences.read(cx).settings().in_force();
        let update = self.found.as_ref()?;
        let version = Some(update.version);
        let may_fetch = settings.check_updates
            && self.can_install()
            && self.ready != version
            && self.damaged != version
            && self.courier.may_fetch_unasked();
        may_fetch.then(|| (update.version, self.courier.fetch(update)))
    }
}

fn why(trouble: &Trouble) -> SharedString {
    match trouble {
        Trouble::Changed(_) => texts::update_is_damaged(),
        other => describe(other),
    }
}
