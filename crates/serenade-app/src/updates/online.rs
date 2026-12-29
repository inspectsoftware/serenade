use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::SystemTime,
};

use serenade_innertube::TubeError;
use serenade_services::{Cause, FetchError, Update, UpdateError, Updates};
use tokio::runtime::Handle;

use super::Courier;
use crate::catalogue::{Answer, Trouble, answer_on};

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
        let program = env::current_exe().ok();
        let folder = program.as_deref().and_then(Path::parent);
        Self {
            runtime,
            updates: Arc::new(updates),
            installed_in: folder
                .filter(|folder| is_replaceable(folder))
                .map(Into::into),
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
        Command::new(installer)
            .args(["/SILENT", "/NORESTART", "/UPDATE"])
            .arg(format!("/DIR={}", folder.display()))
            .spawn()
            .map(drop)
    }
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
