use serenade_store::{Folders, SongStore, Store};
use tempfile::TempDir;

const KEY: [u8; 32] = [7; 32];
const LIMIT_MB: u32 = 200;

pub struct TemporaryStore {
    folder: TempDir,
}

impl TemporaryStore {
    pub fn create() -> Self {
        Self {
            folder: tempfile::tempdir().expect("a temporary folder can be made"),
        }
    }

    pub fn folders(&self) -> Folders {
        Folders::under(self.folder.path())
    }

    pub fn open(&self) -> (Store, SongStore) {
        let folders = self.folders();
        let (store, _) = Store::open(&folders.database()).expect("a new database opens");
        let songs = SongStore::open(folders.audio(), &KEY, store.clone(), LIMIT_MB);
        (store, songs.expect("an empty song store opens"))
    }
}
