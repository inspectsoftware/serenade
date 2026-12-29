use std::{fs, path::Path, sync::Arc, time::Duration};

use serenade_core::{
    SecretUrl, VideoId, Volume,
    account::{AccountId, Channel, Marks, Opinion, Wish},
    catalogue::{Named, Page, Song, SongKind},
    lyrics::{Lyrics, LyricsSource, LyricsText, Shift},
    queue::{AddedBy, Batch, Queue},
    stream::{Codec, Stream, StreamSource, WayId},
};
use serenade_store::{CoverStore, Folders, Pin, SavedList, SongStore, Store};
use url::Url;

const OPEN: &str = "openopenope";
const SECRET: &str = "sEcReTsEcRe";

fn song(name: &str) -> Song {
    Song {
        id: VideoId::parse(name).unwrap(),
        title: format!("Song {name}"),
        artists: vec![Named {
            name: format!("Artist {name}"),
            page: None,
        }],
        album: None,
        duration: Some(Duration::from_secs(61)),
        cover: None,
        kind: SongKind::Song,
        explicit: false,
        playable: true,
        note: None,
        counterpart: None,
        marks: Marks::default(),
    }
}

fn stream() -> Stream {
    Stream {
        way: WayId::Store,
        itag: 251,
        codec: Codec::Opus,
        source: StreamSource::File {
            url: SecretUrl::new("https://r1.googlevideo.com/x".parse().unwrap()),
            length: 5_000,
        },
        duration: Duration::from_secs(61),
        loudness_db: None,
        expires_at: None,
        keep_in: None,
    }
}

fn lyrics(name: &str) -> Lyrics {
    Lyrics {
        source: LyricsSource::YouTube,
        credit: None,
        text: LyricsText::plain(&format!("Words of {name}")).unwrap(),
    }
}

fn liked(name: &str) -> Wish {
    Wish::Opinion {
        song: VideoId::parse(name).unwrap(),
        opinion: Opinion::Liked,
    }
}

fn cover(name: &str) -> Url {
    format!("https://i.ytimg.com/{name}.jpg").parse().unwrap()
}

struct Stand {
    folders: Folders,
    store: Store,
    songs: SongStore,
    covers: CoverStore,
}

impl Stand {
    fn open(folder: &Path) -> Self {
        let folders = Folders::under(folder);
        fs::create_dir_all(folders.data()).unwrap();
        let (store, _) = Store::open(&folders.database()).unwrap();
        let songs = SongStore::open(folders.audio(), &[5; 32], store.clone(), 100).unwrap();
        let covers = CoverStore::new(folders.covers(), folders.saved_covers());
        fs::create_dir_all(folders.covers()).unwrap();
        Self {
            folders,
            store,
            songs,
            covers,
        }
    }

    fn be_private(&self, is_private: bool) {
        self.store.be_private(is_private);
        self.covers.be_private(is_private);
    }

    async fn account(&self) -> AccountId {
        let channel = Channel {
            key: "a".into(),
            name: "A".into(),
            handle: None,
            picture: None,
            auth_user: 0,
            page_id: None,
            is_selected: true,
        };
        let known = self.store.keep_login(None, vec![channel]).await;
        known.unwrap();
        self.store.accounts().await.unwrap().accounts[0].id
    }

    fn listen(&self, account: AccountId, name: &str) {
        let song = song(name);
        let mut queue = Queue::default();
        let batch = Batch {
            songs: vec![song.clone()],
            origin: None,
            added_by: AddedBy::Listener,
        };
        queue.replace(batch, 0, 7);
        let current = queue.current().map(|entry| entry.id);
        self.store.save_queue(queue.saved());
        self.store.save_position(current, Duration::from_secs(9));
        self.store.remember_play(&song);
        self.store.like_locally(&song, true);
        self.store
            .remember_opinions(account, vec![(song.id.clone(), Opinion::Liked)]);
        self.store.add_wish(account, &liked(name));
        self.store.remember_search(name);
        let page = Page {
            header: None,
            chips: Vec::new(),
            countries: vec![name.to_owned()],
            shelves: Vec::new(),
            next: None,
            skipped: Vec::new(),
        };
        self.store.keep_page(None, name, &page);
        self.store.keep_lyrics(&song.id, Some(&lyrics(name)), true);
        self.store.shift_lyrics(&song.id, Shift::from_ms(100));
        self.covers.put(&cover(name), name.as_bytes()).unwrap();
    }

    async fn knows(&self, account: AccountId, name: &str) -> Vec<&'static str> {
        let id = VideoId::parse(name).unwrap();
        let store = &self.store;
        let record = store.load_player().await.unwrap();
        let queued = record.queue.entries;
        let plays = store.local_history().await.unwrap();
        let likes = store.local_likes().await.unwrap();
        let opinions = store.opinions_of(account).await.unwrap();
        let wishes = store.wishes_of(account).await.unwrap();
        let searches = store.past_searches().await.unwrap();
        let page = store.kept_page(None, name).await.unwrap();
        let lyrics = store.lyrics(&id).await.unwrap();
        let known = [
            ("queue", queued.iter().any(|entry| entry.song.id == id)),
            ("play", plays.iter().any(|play| play.song.id == id)),
            ("like", likes.iter().any(|song| song.id == id)),
            ("opinion", opinions.iter().any(|(song, _)| *song == id)),
            ("wish", wishes.contains(&liked(name))),
            ("search", searches.iter().any(|text| text == name)),
            ("page", page.is_some()),
            ("lyrics", lyrics.is_some_and(|kept| kept.shift.ms() == 100)),
            ("cover", self.covers.get(&cover(name)).is_some()),
            ("file", !self.songs.find(&id).is_empty()),
        ];
        let known = known.into_iter().filter(|(_, is_known)| *is_known);
        known.map(|(what, _)| what).collect()
    }
}

fn files_naming(folder: &Path, name: &str) -> Vec<String> {
    let mut found = Vec::new();
    for file in fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        if path.is_dir() {
            found.extend(files_naming(&path, name));
        } else {
            let bytes = fs::read(&path).unwrap_or_default();
            let mut parts = bytes.windows(name.len());
            if parts.any(|part| part.eq_ignore_ascii_case(name.as_bytes())) {
                found.push(path.display().to_string());
            }
        }
    }
    found
}

#[tokio::test]
async fn nothing_heard_in_private_is_written_or_outlives_it() {
    const ALL: [&str; 9] = [
        "queue", "play", "like", "opinion", "wish", "search", "page", "lyrics", "cover",
    ];
    let folder = tempfile::tempdir().unwrap();
    let stand = Stand::open(folder.path());
    let account = stand.account().await;
    stand.listen(account, OPEN);
    assert_eq!(stand.knows(account, OPEN).await, ALL);

    stand.be_private(true);
    stand.listen(account, SECRET);
    assert_eq!(stand.songs.keep(&song(SECRET), &stream()).unwrap(), None);
    stand.store.save_volume(Volume::from(30), true);
    let known = stand.knows(account, SECRET).await;
    assert_eq!(known, ["like", "opinion", "wish", "page", "lyrics"]);
    assert_eq!(files_naming(folder.path(), SECRET), [""; 0]);
    assert!(!files_naming(folder.path(), OPEN).is_empty());

    stand.be_private(false);
    assert_eq!(stand.knows(account, SECRET).await, [""; 0]);
    assert_eq!(stand.knows(account, OPEN).await, ALL);
    drop(stand);
    assert_eq!(files_naming(folder.path(), SECRET), [""; 0]);
    let stand = Stand::open(folder.path());
    assert_eq!(stand.knows(account, OPEN).await, ALL);
    let record = stand.store.load_player().await.unwrap();
    assert_eq!((record.volume, record.is_muted), (Volume::from(30), true));
}

#[tokio::test]
async fn private_changes_to_what_is_kept_take_it_away_but_add_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let stand = Stand::open(folder.path());
    let account = stand.account().await;
    stand.listen(account, OPEN);
    let id = VideoId::parse(OPEN).unwrap();
    let store = &stand.store;

    stand.be_private(true);
    store.like_locally(&song(OPEN), false);
    let disliked = Wish::Opinion {
        song: id.clone(),
        opinion: Opinion::Disliked,
    };
    store.add_wish(account, &disliked);
    assert_eq!(store.wishes_of(account).await.unwrap(), [disliked]);
    store.remember_opinions(account, vec![(id.clone(), Opinion::Disliked)]);
    let opinions = store.opinions_of(account).await.unwrap();
    assert_eq!(opinions, [(id.clone(), Opinion::Disliked)]);
    store.shift_lyrics(&id, Shift::from_ms(300));
    let shifted = store.lyrics(&id).await.unwrap().unwrap();
    assert_eq!(shifted.shift.ms(), 300);
    store.forget_search(OPEN);
    store.forget_all_plays();

    stand.be_private(false);
    let left = stand.knows(account, OPEN).await;
    assert_eq!(left, ["queue", "page", "lyrics", "cover"]);
}

#[tokio::test]
async fn songs_saved_in_private_stay() {
    let folder = tempfile::tempdir().unwrap();
    let stand = Stand::open(folder.path());
    stand.be_private(true);
    let song = song(SECRET);
    let pin = Pin::of_song(&song);
    let pins = vec![pin.clone()];
    let saved = stand.songs.save(&song, &stream(), pins).unwrap();
    let file = saved.unwrap();
    file.write(0, &[vec![1; 5_000].into()]).unwrap();
    let list = SavedList {
        songs: vec![Arc::new(song.clone())],
        ..SavedList::unread(pin.clone(), None)
    };
    stand.store.keep_saved(list);
    drop(file);
    drop(stand);

    let stand = Stand::open(folder.path());
    assert_eq!(stand.songs.saved().len(), 1);
    assert_eq!(stand.store.saved().await.unwrap().lists.len(), 1);
    stand.be_private(true);
    let file = stand.songs.saved().remove(0);
    stand.songs.release(file).unwrap();
    stand.store.forget_saved(vec![pin]);
    assert!(stand.songs.find(&song.id).is_empty());
    let audio = fs::read_dir(stand.folders.audio()).unwrap();
    assert_eq!(audio.count(), 0);
}
