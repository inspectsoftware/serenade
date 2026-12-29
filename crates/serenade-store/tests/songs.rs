use std::{fs, path::Path, time::Duration};

use bytes::Bytes;
use serenade_core::{
    PageId, SecretUrl, VideoId, Volume,
    account::Marks,
    catalogue::{Cover, Named, Song, SongKind},
    effects::{Pitch, Speed, Tune},
    queue::{AddedBy, Batch, Queue, Repeat},
    stream::{Codec, FileId, Stream, StreamSource, WayId},
};
use serenade_store::{Lost, Pin, PinKind, SongFile, SongStore, Store};

const SLOT: usize = 1 << 20;
const KEY: [u8; 32] = [5; 32];

fn song(number: u32) -> Song {
    Song {
        id: VideoId::parse(&format!("{number:011}")).unwrap(),
        title: format!("Song \"{number}\" 日本"),
        artists: vec![Named {
            name: "Someone".into(),
            page: PageId::parse("UC123"),
        }],
        album: Some(Named {
            name: "Album".into(),
            page: PageId::parse("MPREb_1"),
        }),
        duration: Some(Duration::from_millis(61_500)),
        cover: Some(Cover::new("https://i.ytimg.com/a.jpg".parse().unwrap())),
        kind: SongKind::Song,
        explicit: true,
        playable: true,
        note: None,
        counterpart: VideoId::parse("gAjR4_CbPpQ"),
        marks: Marks::default(),
    }
}

fn stream(length: usize) -> Stream {
    Stream {
        way: WayId::Store,
        itag: 251,
        codec: Codec::Opus,
        source: StreamSource::File {
            url: SecretUrl::new("https://r1.googlevideo.com/x".parse().unwrap()),
            length: length as u64,
        },
        duration: Duration::from_millis(61_400),
        loudness_db: Some(2.5),
        expires_at: None,
        keep_in: None,
    }
}

fn open(folder: &Path, limit_mb: u32) -> (Store, SongStore) {
    let (store, _) = Store::open(&folder.join("serenade.db")).unwrap();
    let songs = SongStore::open(folder.join("audio"), &KEY, store.clone(), limit_mb).unwrap();
    (store, songs)
}

fn part(slot: usize, length: usize) -> Bytes {
    Bytes::from(vec![slot as u8 + 1; length])
}

fn keep(songs: &SongStore, number: u32, length: usize) -> SongFile {
    let id = songs.keep(&song(number), &stream(length)).unwrap().unwrap();
    let file = songs.file(id).unwrap();
    for slot in 0..length.div_ceil(SLOT) {
        let size = SLOT.min(length - slot * SLOT);
        file.write(slot, &[part(slot, size)]).unwrap();
    }
    file
}

fn path(folder: &Path, id: FileId) -> std::path::PathBuf {
    folder.join("audio").join(format!("{id}.oc"))
}

#[test]
fn a_kept_song_is_there_after_a_restart() {
    let folder = tempfile::tempdir().unwrap();
    let (store, songs) = open(folder.path(), 100);
    let id = songs
        .keep(&song(1), &stream(2 * SLOT + 9))
        .unwrap()
        .unwrap();
    let file = songs.file(id).unwrap();
    let halves = [part(0, 100), part(0, SLOT - 100)];
    file.write(0, &halves).unwrap();
    file.write(2, &[part(2, 9)]).unwrap();
    assert!(file.write(1, &[part(1, 9)]).is_err());
    drop((file, songs, store));

    let (_store, songs) = open(folder.path(), 100);
    let [file] = &songs.find(&song(1).id)[..] else {
        panic!("one file")
    };
    assert_eq!(file.about().song, song(1));
    assert_eq!(file.stream().duration, Duration::from_millis(61_400));
    assert_eq!(file.stream().loudness_db, Some(2.5));
    assert!(!file.is_complete());
    assert_eq!(file.read(0).unwrap(), part(0, SLOT));
    assert_eq!(file.read(1), Err(Lost));
    assert_eq!(file.read(2).unwrap(), part(2, 9));
    let again = songs.keep(&song(1), &stream(2 * SLOT + 9)).unwrap();
    assert_eq!(again, Some(id));
    let other_length = songs.keep(&song(1), &stream(SLOT)).unwrap();
    assert_ne!(other_length, Some(id));
}

#[test]
fn a_song_file_shows_nothing_about_its_song() {
    let folder = tempfile::tempdir().unwrap();
    let (_store, songs) = open(folder.path(), 100);
    let file = keep(&songs, 1, 5_000);
    let bytes = fs::read(path(folder.path(), file.id())).unwrap();
    for hidden in [&b"Song"[..], b"Someone", b"00000000001", &[1; 32]] {
        assert!(!bytes.windows(hidden.len()).any(|part| part == hidden));
    }
}

#[test]
fn damage_is_noticed_and_can_be_repaired() {
    let folder = tempfile::tempdir().unwrap();
    let (_store, songs) = open(folder.path(), 100);
    let file = keep(&songs, 1, SLOT + 50);
    let path = path(folder.path(), file.id());
    let mut bytes = fs::read(&path).unwrap();
    let last = bytes.len() - 5;
    bytes[last] ^= 1;
    fs::write(&path, bytes).unwrap();
    assert_eq!(file.read(1), Err(Lost));
    assert!(file.has(0) && !file.has(1) && !file.is_complete());
    file.write(1, &[part(1, 50)]).unwrap();
    assert_eq!(file.read(1).unwrap(), part(1, 50));
}

#[test]
fn the_oldest_songs_leave_a_full_cache_and_saved_ones_stay() {
    let folder = tempfile::tempdir().unwrap();
    let (_store, songs) = open(folder.path(), 3);
    let pin = Pin {
        kind: PinKind::Song,
        id: "00000000001".into(),
        account: None,
    };
    keep(&songs, 1, SLOT).save_for(vec![pin]).unwrap();
    let in_use = keep(&songs, 2, SLOT);
    for number in 3..=6 {
        keep(&songs, number, SLOT);
    }
    songs.set_limit(2);
    let here = |number| !songs.find(&song(number).id).is_empty();
    assert!(here(1) && here(2));
    assert_eq!((3..=6).filter(|number| here(*number)).count(), 1);
    assert_eq!(songs.cached_bytes(), 2 * SLOT as u64);
    assert_eq!(
        fs::read_dir(folder.path().join("audio")).unwrap().count(),
        3
    );
    drop(in_use);
    songs.set_limit(0);
    assert_eq!(songs.cached_bytes(), 0);
    assert!(here(1) && !here(2));
    assert_eq!(songs.keep(&song(9), &stream(10)).unwrap(), None);
}

#[test]
fn a_ten_hour_mix_is_not_cached() {
    let folder = tempfile::tempdir().unwrap();
    let (_store, songs) = open(folder.path(), 50_000);
    let long = stream(301 * SLOT);
    assert_eq!(songs.keep(&song(1), &long).unwrap(), None);
}

#[test]
fn saved_songs_are_found_again_without_their_database() {
    let folder = tempfile::tempdir().unwrap();
    let (store, songs) = open(folder.path(), 100);
    let pins: Vec<_> = ["one", "two"]
        .iter()
        .map(|id| Pin {
            kind: PinKind::Playlist,
            id: (*id).into(),
            account: Some("me".into()),
        })
        .collect();
    let file = keep(&songs, 1, SLOT + 50);
    file.save_for(pins[..1].to_vec()).unwrap();
    file.save_for(pins.clone()).unwrap();
    let id = file.id();
    drop((file, songs, store));
    let audio = folder.path().join("audio");
    for database in fs::read_dir(folder.path()).unwrap() {
        let file = database.unwrap().path();
        if file.is_file() {
            fs::remove_file(file).unwrap();
        }
    }
    fs::write(audio.join(format!("{}.oc", "0".repeat(32))), b"junk").unwrap();
    fs::write(audio.join("a note.txt"), b"not ours").unwrap();

    for _ in 0..2 {
        let (_store, songs) = open(folder.path(), 0);
        let file = songs.file(id).unwrap();
        assert!(file.is_saved() && file.is_complete());
        assert_eq!(file.about().song, song(1));
        assert_eq!(file.read(1).unwrap(), part(1, 50));
        assert_eq!(fs::read_dir(&audio).unwrap().count(), 2);
    }
}

#[test]
fn a_missing_file_is_forgotten() {
    let folder = tempfile::tempdir().unwrap();
    let (store, songs) = open(folder.path(), 100);
    let id = keep(&songs, 1, 50).id();
    drop((songs, store));
    fs::remove_file(path(folder.path(), id)).unwrap();
    let (_store, songs) = open(folder.path(), 100);
    assert!(songs.find(&song(1).id).is_empty());
}

#[tokio::test]
async fn the_queue_comes_back_as_it_was() {
    let folder = tempfile::tempdir().unwrap();
    let (store, songs) = open(folder.path(), 100);
    let first = store.load_player().await.unwrap();
    assert_eq!(first, serenade_store::PlayerRecord::default());
    let mut queue = Queue::default();
    let batch = Batch {
        songs: [1, 2, 3, 1].map(song).to_vec(),
        origin: song(1).album,
        added_by: AddedBy::Listener,
    };
    queue.replace(batch, 1, 0);
    queue.shuffle(4);
    queue.set_repeat(Repeat::All);
    store.save_queue(queue.saved());
    let current = queue.current().unwrap().id;
    store.save_position(Some(current), Duration::from_millis(1_234));
    store.save_volume(Volume::from(35), true);
    let tune = Tune {
        speed: Speed::from_percent(125),
        pitch: Pitch::from_semitones(-2),
    };
    store.save_tune(tune);
    drop((store, songs));

    let (store, _songs) = open(folder.path(), 100);
    let record = store.load_player().await.unwrap();
    assert_eq!(record.queue, queue.saved());
    assert_eq!(record.position, Duration::from_millis(1_234));
    assert_eq!((record.volume, record.is_muted), (Volume::from(35), true));
    assert_eq!(record.tune, tune);
}

#[tokio::test]
async fn five_thousand_songs_are_saved_quickly() {
    let folder = tempfile::tempdir().unwrap();
    let (store, _songs) = open(folder.path(), 100);
    let mut queue = Queue::default();
    let batch = Batch {
        songs: (0..5_000).map(song).collect(),
        origin: None,
        added_by: AddedBy::Listener,
    };
    queue.replace(batch, 0, 0);
    let started = std::time::Instant::now();
    store.save_queue(queue.saved());
    let record = store.load_player().await.unwrap();
    assert_eq!(record.queue.entries.len(), 5_000);
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn a_new_song_is_never_the_one_that_makes_room() {
    let folder = tempfile::tempdir().unwrap();
    let (_store, songs) = open(folder.path(), 1);
    for number in 1..=20 {
        keep(&songs, number, SLOT);
        assert_eq!(songs.find(&song(number).id).len(), 1);
    }
}

#[test]
fn a_saved_song_may_be_larger_than_the_cache_and_goes_with_its_last_pin() {
    let folder = tempfile::tempdir().unwrap();
    let (_store, songs) = open(folder.path(), 1);
    let pin = |id: &str| Pin {
        kind: PinKind::Playlist,
        id: id.to_owned(),
        account: None,
    };
    let long = stream(3 * SLOT);
    assert_eq!(songs.keep(&song(1), &long).unwrap(), None);
    let both = vec![pin("one"), pin("two")];
    let file = songs.save(&song(1), &long, both).unwrap().unwrap();
    assert_eq!((file.missing_slot(), file.part_here()), (Some(0), 0.0));
    for slot in 0..3 {
        file.write(slot, &[part(slot, SLOT)]).unwrap();
    }
    assert!(file.is_complete() && songs.saved() == [file.clone()]);

    file.save_for(vec![pin("two")]).unwrap();
    songs.set_limit(1);
    assert_eq!(songs.find(&song(1).id).len(), 1);
    songs.release(file).unwrap();
    assert!(songs.find(&song(1).id).is_empty() && songs.saved().is_empty());
}

#[test]
fn songs_of_a_lost_key_do_not_stay_around() {
    let folder = tempfile::tempdir().unwrap();
    let (store, songs) = open(folder.path(), 100);
    keep(&songs, 1, SLOT);
    keep(&songs, 2, SLOT);
    drop(songs);
    let audio = folder.path().join("audio");
    let songs = SongStore::open(audio.clone(), &[9; 32], store, 100).unwrap();
    assert!(songs.find(&song(1).id).is_empty());
    assert_eq!(fs::read_dir(audio).unwrap().count(), 0);
}
