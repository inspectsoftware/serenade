use std::{
    fmt::Write as _,
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use serde::{Deserialize, Serialize};
use serenade_core::{Version, brand};
use serenade_net::{Call, Net, NetError};
use serenade_store::whole_file;
use sha2::{Digest, Sha256};
use url::Url;

use crate::{
    Keys,
    signed::{Cause, FetchError, Published, Shelf, Signed, purpose},
};

pub const SCHEMA: u32 = 1;
/// The kind of computer that this version of the app is for.
pub const SYSTEM: &str = "windows-x64";
/// The version whose installer was started without a question.
const TRIED: &str = "tried.json";
const LARGEST_INSTALLER: usize = 200 << 20;
const LONGEST_DOWNLOAD: Duration = Duration::from_mins(30);

/// The list that every release carries as `latest.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Latest {
    pub schema: u32,
    pub version: Version,
    pub installers: Vec<Installer>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installer {
    pub system: String,
    pub file: String,
    pub bytes: usize,
    pub sha256: String,
}

/// A version of the app that is newer than this one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
    pub version: Version,
    pub installer: Installer,
}

/// Newer versions of the app, from its releases on GitHub.
pub struct Updates {
    file: Published,
    keys: Keys,
}

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("this version has no key to check a new one with")]
    NoKey,
    #[error(transparent)]
    NotFetched(#[from] FetchError),
    #[error("the signature is wrong")]
    WronglySigned,
    #[error("the list of installers cannot be used: {0}")]
    Unusable(String),
    #[error("the installer is damaged")]
    Damaged,
}

impl Updates {
    pub fn new(net: Net, folder: PathBuf, keys: Keys) -> Self {
        let file = Published {
            net,
            shelf: Shelf(folder),
            address: address("latest/download/latest.json"),
        };
        Self { file, keys }
    }

    pub fn can_look(&self) -> bool {
        self.keys.for_releases().can_check()
    }

    /// The update that was found earlier.
    pub fn known(&self) -> Option<Update> {
        known_in(&self.file.shelf, &self.keys)
    }

    /// Asks for the newest version. `None`: it is this one.
    pub async fn look(&self, cause: Cause, now: SystemTime) -> Result<Option<Update>, UpdateError> {
        if !self.can_look() {
            return Err(UpdateError::NoKey);
        }
        let found = self.file.fetch(cause, now).await?;
        let update = accept(&found, &self.keys)?;
        self.file.shelf.keep(&found).map_err(FetchError::from)?;
        Ok(update)
    }

    /// Downloads the installer. It is only handed out if it is the one that was signed.
    pub async fn fetch(&self, update: &Update) -> Result<PathBuf, UpdateError> {
        let Installer { file, bytes, .. } = &update.installer;
        let place = self.file.shelf.0.join(file);
        if update.is_kept_as(&place) {
            return Ok(place);
        }
        self.tidy_up();
        let call = Call::get(update.address())
            .timeout(LONGEST_DOWNLOAD)
            .at_most(*bytes);
        let answer = match self.file.net.send(call).await {
            Err(NetError::TooLarge) => return Err(UpdateError::Damaged),
            answer => answer.map_err(FetchError::from)?,
        };
        if !update.is_whole(&answer.body) {
            return Err(UpdateError::Damaged);
        }
        whole_file::write(&place, &answer.body).map_err(FetchError::from)?;
        Ok(place)
    }

    /// Removes the installers of earlier updates.
    pub fn tidy_up(&self) {
        let installers = fs::read_dir(&self.file.shelf.0).into_iter().flatten();
        for file in installers.flatten().map(|entry| entry.path()) {
            if file.extension().is_some_and(|ending| ending != "json") {
                let _ = whole_file::remove(&file);
            }
        }
    }
}

/// The installer that was downloaded before this start. Each version is handed out only once, so
/// that one that fails cannot keep the app from starting.
pub fn take_waiting(folder: PathBuf, keys: &Keys) -> Option<PathBuf> {
    let shelf = Shelf(folder);
    let update = known_in(&shelf, keys)?;
    let place = shelf.0.join(&update.installer.file);
    let was_tried = shelf.read(TRIED) == Some(update.version);
    if was_tried || !update.is_kept_as(&place) {
        return None;
    }
    shelf.write(TRIED, &update.version).ok()?;
    Some(place)
}

fn known_in(shelf: &Shelf, keys: &Keys) -> Option<Update> {
    accept(&shelf.kept()?, keys).ok().flatten()
}

fn accept(found: &Signed, keys: &Keys) -> Result<Option<Update>, UpdateError> {
    let named = found.signed_as(keys.for_releases());
    let named = named.ok_or(UpdateError::WronglySigned)?;
    let latest = Latest::read(found.text())?;
    if named != signed_as(latest.version) {
        return Err(UpdateError::WronglySigned);
    }
    if latest.version <= Version::own() {
        return Ok(None);
    }
    let mut installers = latest.installers.into_iter();
    let installer = installers.find(|installer| installer.system == SYSTEM);
    let installer = installer
        .ok_or_else(|| UpdateError::Unusable(format!("{} is not for {SYSTEM}", latest.version)))?;
    Ok(Some(Update {
        version: latest.version,
        installer,
    }))
}

impl Latest {
    pub fn read(text: &str) -> Result<Self, UpdateError> {
        #[derive(Deserialize)]
        struct Head {
            schema: u32,
        }
        let unusable = |error: serde_json::Error| UpdateError::Unusable(error.to_string());
        let head: Head = serde_json::from_str(text).map_err(unusable)?;
        if head.schema != SCHEMA {
            return Err(UpdateError::Unusable(format!(
                "it has format {}",
                head.schema
            )));
        }
        let latest: Self = serde_json::from_str(text).map_err(unusable)?;
        match latest.installers.iter().find(|it| !it.is_plausible()) {
            Some(wrong) => Err(UpdateError::Unusable(format!("{wrong:?}"))),
            None => Ok(latest),
        }
    }
}

impl Installer {
    pub fn of(file: &Path) -> io::Result<Self> {
        let bytes = fs::read(file)?;
        let name = file.file_name().unwrap_or_default();
        Ok(Self {
            system: SYSTEM.to_owned(),
            file: name.to_string_lossy().into_owned(),
            bytes: bytes.len(),
            sha256: sha256(&bytes),
        })
    }

    fn is_plausible(&self) -> bool {
        let is_plain = |letter: char| letter.is_ascii_alphanumeric() || "-_.".contains(letter);
        self.file.chars().all(is_plain)
            && self.file.ends_with(".exe")
            && self.bytes <= LARGEST_INSTALLER
            && self.sha256.len() == 64
    }
}

impl Update {
    pub fn bytes(&self) -> usize {
        self.installer.bytes
    }

    /// What is new, and where to get it by hand.
    pub fn page(&self) -> Url {
        address(&format!("tag/v{}", self.version))
    }

    fn address(&self) -> Url {
        address(&format!(
            "download/v{}/{}",
            self.version, self.installer.file
        ))
    }

    fn is_kept_as(&self, place: &Path) -> bool {
        let kept = whole_file::read(place).ok().flatten();
        kept.is_some_and(|kept| self.is_whole(&kept))
    }

    fn is_whole(&self, bytes: &[u8]) -> bool {
        bytes.len() == self.installer.bytes && sha256(bytes) == self.installer.sha256
    }
}

pub fn signed_as(version: Version) -> String {
    purpose(&format!("release {version}"))
}

fn address(of: &str) -> Url {
    Url::parse(&format!("{}/releases/{of}", brand::REPOSITORY))
        .expect("the repository has an address")
}

fn sha256(bytes: &[u8]) -> String {
    let hash = Sha256::digest(bytes);
    hash.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}
