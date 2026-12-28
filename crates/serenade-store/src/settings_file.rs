use std::path::PathBuf;

use serenade_core::settings::{Settings, SettingsText};

use crate::{StoreError, whole_file};

pub struct SettingsFile {
    path: PathBuf,
    text: SettingsText,
    pub was_broken: bool,
}

impl SettingsFile {
    pub fn open(path: PathBuf) -> Result<Self, StoreError> {
        let bytes = whole_file::read(&path)?;
        let text = bytes.map(|bytes| SettingsText::parse(&String::from_utf8_lossy(&bytes)));
        let was_broken = matches!(text, Some(Err(_)));
        if was_broken {
            whole_file::set_aside(&path, ".bad")?;
        }
        Ok(Self {
            path,
            text: text.and_then(Result::ok).unwrap_or_default(),
            was_broken,
        })
    }

    pub fn settings(&self) -> Settings {
        self.text.settings()
    }

    pub fn save(&mut self, settings: &Settings) -> Result<(), StoreError> {
        self.text.update(settings);
        Ok(whole_file::write(
            &self.path,
            self.text.to_text().as_bytes(),
        )?)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn a_broken_file_is_kept_aside() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("settings.json");
        fs::write(&path, "{ \"quality\": ").unwrap();
        let mut file = SettingsFile::open(path.clone()).unwrap();
        assert!(file.was_broken);
        assert_eq!(file.settings(), Settings::default());
        let kept = fs::read_to_string(folder.path().join("settings.json.bad"));
        assert_eq!(kept.unwrap(), "{ \"quality\": ");
        let settings = Settings {
            pause_on_unplug: false,
            ..Settings::default()
        };
        file.save(&settings).unwrap();
        let again = SettingsFile::open(path).unwrap();
        assert!(!again.was_broken);
        assert_eq!(again.settings(), settings);
    }
}
