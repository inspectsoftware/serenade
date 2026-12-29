use std::{
    env,
    path::{Path, PathBuf},
};

use serenade_core::brand;

#[derive(Clone, Debug)]
pub struct Folders {
    data: PathBuf,
    settings: PathBuf,
}

impl Folders {
    pub fn find() -> Option<Self> {
        let program = env::current_exe().ok()?;
        let beside = program.parent()?;
        if beside.join("portable").exists() {
            return Some(Self::under(&beside.join("data")));
        }
        let own = |variable| Some(PathBuf::from(env::var_os(variable)?).join(brand::NAME));
        Some(Self {
            data: own("LOCALAPPDATA")?,
            settings: own("APPDATA")?,
        })
    }

    pub fn under(folder: &Path) -> Self {
        Self {
            data: folder.to_owned(),
            settings: folder.to_owned(),
        }
    }

    pub fn data(&self) -> &Path {
        &self.data
    }

    pub fn database(&self) -> PathBuf {
        self.data.join("serenade.db")
    }

    pub fn audio(&self) -> PathBuf {
        self.data.join("audio")
    }

    pub fn covers(&self) -> PathBuf {
        self.data.join("covers")
    }

    pub fn saved_covers(&self) -> PathBuf {
        self.data.join("saved-covers")
    }

    pub fn secrets(&self) -> PathBuf {
        self.data.join("secrets")
    }

    pub fn rules(&self) -> PathBuf {
        self.data.join("rules")
    }

    pub fn updates(&self) -> PathBuf {
        self.data.join("updates")
    }

    pub fn solver(&self) -> PathBuf {
        self.data.join("solver")
    }

    pub fn logs(&self) -> PathBuf {
        self.data.join("logs")
    }

    pub fn crashes(&self) -> PathBuf {
        self.data.join("crashes")
    }

    pub fn window(&self) -> PathBuf {
        self.data.join("window.json")
    }

    pub fn themes(&self) -> PathBuf {
        self.settings.join("themes")
    }

    pub fn settings(&self) -> PathBuf {
        self.settings.join("settings.json")
    }
}
