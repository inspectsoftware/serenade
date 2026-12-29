use std::{
    collections::HashSet,
    ffi::OsString,
    fmt::Write as _,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::SystemTime,
};

use bytes::Bytes;
use sha2::{Digest, Sha256};
use url::Url;

use crate::whole_file;

const LIMIT: u64 = 200 << 20;

/// The covers seen lately, except in private, and those of saved songs, which stay as long as
/// the songs.
pub struct CoverStore {
    folder: PathBuf,
    saved: PathBuf,
    limit: u64,
    used: Mutex<Option<u64>>,
    is_private: AtomicBool,
}

impl CoverStore {
    pub fn new(folder: PathBuf, saved: PathBuf) -> Self {
        Self {
            folder,
            saved,
            limit: LIMIT,
            used: Mutex::default(),
            is_private: AtomicBool::new(false),
        }
    }

    pub fn be_private(&self, is_private: bool) {
        self.is_private.store(is_private, Ordering::Release);
    }

    fn is_private(&self) -> bool {
        self.is_private.load(Ordering::Acquire)
    }

    pub fn get(&self, url: &Url) -> Option<Bytes> {
        let path = self.folder.join(name(url));
        let picture = whole_file::read(&path).ok()??;
        if !self.is_private() {
            let file = fs::File::options().write(true).open(path);
            let _ = file.and_then(|file| file.set_modified(SystemTime::now()));
        }
        Some(picture.into())
    }

    pub fn put(&self, url: &Url, picture: &[u8]) -> io::Result<()> {
        if self.is_private() {
            return Ok(());
        }
        whole_file::write(&self.folder.join(name(url)), picture)?;
        let mut used = self.used.lock().unwrap_or_else(PoisonError::into_inner);
        let total = match *used {
            Some(before) => before + picture.len() as u64,
            None => files(&self.folder)?.iter().map(|file| file.size).sum(),
        };
        *used = Some(if total > self.limit {
            make_room(&self.folder, self.limit / 10 * 9)?
        } else {
            total
        });
        Ok(())
    }

    pub fn save(&self, url: &Url, picture: &[u8]) -> io::Result<()> {
        whole_file::write(&self.saved.join(name(url)), picture)
    }

    pub fn is_saved(&self, url: &Url) -> bool {
        self.saved.join(name(url)).exists()
    }

    pub fn saved(&self, url: &Url) -> Option<Bytes> {
        let picture = whole_file::read(&self.saved.join(name(url)));
        Some(picture.ok()??.into())
    }

    pub fn keep_only_saved<'a>(&self, needed: impl Iterator<Item = &'a Url>) -> io::Result<()> {
        if !self.saved.exists() {
            return Ok(());
        }
        let needed: HashSet<_> = needed.map(|url| OsString::from(name(url))).collect();
        for file in fs::read_dir(&self.saved)? {
            let file = file?;
            if !needed.contains(&file.file_name()) {
                fs::remove_file(file.path())?;
            }
        }
        Ok(())
    }
}

fn name(url: &Url) -> String {
    let hash = Sha256::digest(url.as_str());
    hash.iter().take(16).fold(String::new(), |mut name, byte| {
        let _ = write!(name, "{byte:02x}");
        name
    })
}

struct Picture {
    path: PathBuf,
    size: u64,
    used_at: SystemTime,
}

fn files(folder: &Path) -> io::Result<Vec<Picture>> {
    let mut files = Vec::new();
    for file in fs::read_dir(folder)? {
        let file = file?;
        let about = file.metadata()?;
        files.push(Picture {
            path: file.path(),
            size: about.len(),
            used_at: about.modified()?,
        });
    }
    Ok(files)
}

fn make_room(folder: &Path, wanted: u64) -> io::Result<u64> {
    let mut files = files(folder)?;
    files.sort_by_key(|file| file.used_at);
    let mut total = files.iter().map(|file| file.size).sum();
    for file in files {
        if total <= wanted {
            break;
        }
        fs::remove_file(file.path)?;
        total -= file.size;
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use std::{thread, time::Duration};

    use super::*;

    fn url(number: u32) -> Url {
        format!("https://i.ytimg.com/{number}").parse().unwrap()
    }

    #[test]
    fn the_covers_not_seen_for_longest_go_first() {
        let folder = tempfile::tempdir().unwrap();
        let open = || {
            let saved = folder.path().join("saved");
            CoverStore::new(folder.path().join("covers"), saved)
        };
        let mut covers = open();
        covers.limit = 1000;
        assert!(covers.get(&url(0)).is_none());
        for number in 0..9 {
            covers.put(&url(number), &[number as u8; 100]).unwrap();
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(covers.get(&url(0)).unwrap(), vec![0; 100]);
        thread::sleep(Duration::from_millis(5));
        for number in 9..12 {
            covers.put(&url(number), &[number as u8; 100]).unwrap();
        }
        let here: Vec<_> = (0..12)
            .filter(|it| covers.get(&url(*it)).is_some())
            .collect();
        assert_eq!(here, [0, 3, 4, 5, 6, 7, 8, 9, 10, 11]);
        assert!(open().get(&url(11)).is_some());
    }

    #[test]
    fn saved_covers_stay_until_nothing_needs_them() {
        let folder = tempfile::tempdir().unwrap();
        let saved = folder.path().join("saved");
        let covers = CoverStore::new(folder.path().join("covers"), saved);
        covers.keep_only_saved([].into_iter()).unwrap();
        for number in 0..3 {
            covers.save(&url(number), &[number as u8]).unwrap();
        }
        covers.keep_only_saved([url(0), url(2)].iter()).unwrap();
        let here = [0, 1, 2].map(|number| covers.is_saved(&url(number)));
        assert_eq!(here, [true, false, true]);
        assert_eq!(covers.saved(&url(2)).unwrap(), vec![2]);
        assert_eq!((covers.saved(&url(1)), covers.get(&url(2))), (None, None));
    }
}
