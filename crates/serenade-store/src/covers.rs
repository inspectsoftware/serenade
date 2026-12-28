use std::{
    fmt::Write as _,
    fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::SystemTime,
};

use bytes::Bytes;
use sha2::{Digest, Sha256};
use url::Url;

use crate::whole_file;

const LIMIT: u64 = 200 << 20;

pub struct CoverStore {
    folder: PathBuf,
    limit: u64,
    used: Mutex<Option<u64>>,
}

impl CoverStore {
    pub fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            limit: LIMIT,
            used: Mutex::default(),
        }
    }

    pub fn get(&self, url: &Url) -> Option<Bytes> {
        let path = self.path(url);
        let picture = whole_file::read(&path).ok()??;
        let file = fs::File::options().write(true).open(path);
        let _ = file.and_then(|file| file.set_modified(SystemTime::now()));
        Some(picture.into())
    }

    pub fn put(&self, url: &Url, picture: &[u8]) -> io::Result<()> {
        whole_file::write(&self.path(url), picture)?;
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

    fn path(&self, url: &Url) -> PathBuf {
        let hash = Sha256::digest(url.as_str());
        let name = hash.iter().take(16).fold(String::new(), |mut name, byte| {
            let _ = write!(name, "{byte:02x}");
            name
        });
        self.folder.join(name)
    }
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
        let mut covers = CoverStore::new(folder.path().join("covers"));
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
        let again = CoverStore::new(folder.path().join("covers"));
        assert!(again.get(&url(11)).is_some());
    }
}
