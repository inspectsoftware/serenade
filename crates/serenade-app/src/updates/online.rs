use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::SystemTime,
};

use serenade_core::settings::Settings;
use serenade_innertube::TubeError;
use serenade_player::windows_network;
use serenade_services::{Cause, FetchError, Update, UpdateError, Updates, update::take_waiting};
use serenade_store::Folders;
use tokio::runtime::Handle;

use super::Courier;
use crate::{
    catalogue::{Answer, Trouble, answer_on},
    system::{Call, IN_TRAY},
};

/// The installer leaves this beside the app.
const UNINSTALLER: &str = "unins000.exe";
const WRITE_TEST: &str = "write-test";

pub struct OnlineCourier {
    runtime: Handle,
    updates: Arc<Updates>,
    installed_in: Option<PathBuf>,
}

impl OnlineCourier {
    pub fn new(runtime: Handle, updates: Updates) -> Self {
        Self {
            runtime,
            updates: Arc::new(updates),
            installed_in: replaceable_folder(),
        }
    }
}

impl Courier for OnlineCourier {
    fn can_look(&self) -> bool {
        self.updates.can_look()
    }

    fn can_install(&self) -> bool {
        self.installed_in.is_some()
    }

    fn known(&self) -> Option<Update> {
        let known = self.updates.known();
        if known.is_none() {
            self.updates.tidy_up();
        }
        known
    }

    fn look(&self, cause: Cause) -> Answer<Option<Update>> {
        let updates = self.updates.clone();
        answer_on(&self.runtime, async move {
            updates.look(cause, SystemTime::now()).await
        })
    }

    fn fetch(&self, update: &Update) -> Answer<PathBuf> {
        let (updates, update) = (self.updates.clone(), update.clone());
        answer_on(&self.runtime, async move { updates.fetch(&update).await })
    }

    fn install(&self, installer: PathBuf) -> io::Result<()> {
        let folder = self.installed_in.as_deref();
        let folder = folder.ok_or(io::ErrorKind::Unsupported)?;
        replace(folder, &installer, &Call::Show)
    }

    fn may_fetch_unasked(&self) -> bool {
        !windows_network().is_metered
    }
}

/// Starts the installer that was downloaded earlier. The app has to end for it, and the new
/// version answers the call.
pub fn install_waiting(folders: &Folders, settings: &Settings, call: &Call) -> bool {
    let is_wanted =
        settings.in_force().check_updates && matches!(call, Call::Show | Call::StayInTray);
    let Some(folder) = replaceable_folder().filter(|_| is_wanted) else {
        return false;
    };
    let Some(installer) = take_waiting(folders.updates(), &super::keys()) else {
        return false;
    };
    let started = replace(&folder, &installer, call);
    if let Err(error) = &started {
        tracing::error!(%error, "the waiting installer cannot be started");
    }
    started.is_ok()
}

fn replace(folder: &Path, installer: &Path, call: &Call) -> io::Result<()> {
    let mut command = Command::new(installer);
    command.args(["/NORESTART", "/UPDATE"]);
    command.arg(format!("/DIR={}", folder.display()));
    if *call == Call::StayInTray {
        command.args(["/VERYSILENT", "/SUPPRESSMSGBOXES"]);
        command.arg(format!("/START={IN_TRAY}"));
    } else {
        command.arg("/SILENT");
    }
    command.spawn().map(drop)
}

fn replaceable_folder() -> Option<PathBuf> {
    let program = env::current_exe().ok()?;
    let folder = program.parent()?;
    is_replaceable(folder).then(|| folder.to_owned())
}

fn is_replaceable(folder: &Path) -> bool {
    let test = folder.join(WRITE_TEST);
    folder.join(UNINSTALLER).exists()
        && fs::write(&test, []).is_ok()
        && fs::remove_file(&test).is_ok()
}

impl From<UpdateError> for Trouble {
    fn from(error: UpdateError) -> Self {
        match error {
            UpdateError::NotFetched(FetchError::Net(error)) => TubeError::Net(error).into(),
            UpdateError::NotFetched(FetchError::NotYet) => Self::SlowDown { retry_in: None },
            UpdateError::WronglySigned | UpdateError::Unusable(_) | UpdateError::Damaged => {
                Self::Changed(error.to_string())
            }
            other => Self::Other(other.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_writable_copy_with_an_uninstaller_is_replaced() {
        let folder = tempfile::tempdir().unwrap();
        assert!(!is_replaceable(folder.path()));
        fs::write(folder.path().join(UNINSTALLER), []).unwrap();
        assert!(is_replaceable(folder.path()));
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
        fs::create_dir(folder.path().join(WRITE_TEST)).unwrap();
        assert!(!is_replaceable(folder.path()));
    }
}
