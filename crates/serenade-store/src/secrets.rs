use std::{io, path::PathBuf};

use crate::{StoreError, seal::random, whole_file};

#[derive(Clone)]
pub struct Secrets(PathBuf);

impl Secrets {
    pub fn new(folder: PathBuf) -> Self {
        Self(folder)
    }

    pub fn read(&self, name: &str) -> Result<Option<Vec<u8>>, StoreError> {
        let Some(protected) = whole_file::read(&self.0.join(name))? else {
            return Ok(None);
        };
        let secret = serenade_win::unprotect(&protected);
        secret
            .map(Some)
            .map_err(|_| StoreError::Locked(name.to_owned()))
    }

    pub fn write(&self, name: &str, secret: &[u8]) -> Result<(), StoreError> {
        let protected = serenade_win::protect(secret).map_err(io::Error::other)?;
        Ok(whole_file::write(&self.0.join(name), &protected)?)
    }

    pub fn remove(&self, name: &str) -> Result<(), StoreError> {
        Ok(whole_file::remove(&self.0.join(name))?)
    }

    /// Only the same person on the same PC can read a secret again.
    pub fn is_from_elsewhere(&self, name: &str) -> bool {
        matches!(self.read(name), Err(StoreError::Locked(_)))
    }

    pub fn key(&self, name: &str) -> Result<[u8; 32], StoreError> {
        let known = match self.read(name) {
            Err(StoreError::Locked(_)) => None,
            other => other?,
        };
        if let Some(key) = known.and_then(|bytes| bytes.try_into().ok()) {
            return Ok(key);
        }
        let path = self.0.join(name);
        if path.exists() {
            tracing::warn!(name, "a key cannot be read any more, a new one is made");
            whole_file::set_aside(&path, ".broken")?;
        }
        let key = random();
        self.write(name, &key)?;
        Ok(key)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn a_secret_is_not_readable_in_its_file() {
        let folder = tempfile::tempdir().unwrap();
        let secrets = Secrets::new(folder.path().to_owned());
        assert!(secrets.read("jar").unwrap().is_none());
        secrets.write("jar", b"planted-secret").unwrap();
        assert_eq!(secrets.read("jar").unwrap().unwrap(), b"planted-secret");
        let file = fs::read(folder.path().join("jar")).unwrap();
        assert!(!file.windows(7).any(|part| part == b"planted"));
        secrets.remove("jar").unwrap();
        secrets.remove("jar").unwrap();
        assert!(secrets.read("jar").unwrap().is_none());
    }

    #[test]
    fn a_key_stays_until_it_is_unreadable() {
        let folder = tempfile::tempdir().unwrap();
        let secrets = Secrets::new(folder.path().to_owned());
        assert!(!secrets.is_from_elsewhere("songs"));
        let key = secrets.key("songs").unwrap();
        assert_eq!(secrets.key("songs").unwrap(), key);
        assert!(!secrets.is_from_elsewhere("songs"));
        fs::write(folder.path().join("songs"), b"garbage").unwrap();
        assert!(matches!(
            secrets.read("songs"),
            Err(StoreError::Locked(name)) if name == "songs"
        ));
        assert!(secrets.is_from_elsewhere("songs"));
        let fresh = secrets.key("songs").unwrap();
        assert_ne!(fresh, key);
        assert_eq!(secrets.key("songs").unwrap(), fresh);
        assert!(folder.path().join("songs.broken").exists());
    }
}
