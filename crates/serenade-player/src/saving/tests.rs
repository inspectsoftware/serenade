use std::{
    collections::HashMap,
    fs,
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

use serenade_audio::PlayState;
use serenade_core::{
    PageId,
    catalogue::CollectionKind,
    provider::{Network, Tried},
    queue::Queue,
    stream::{Stream, Why},
};
use serenade_net::Net;
use serenade_store::{PinKind, SLOT, SongFile};
use serenade_testkit::{FakeProvider, SoundServer, Trouble, song};

use super::*;
use crate::Now;

const LONGEST: Duration = Duration::from_secs(20);
const A_MOMENT: Duration = Duration::from_millis(150);

#[derive(Default)]
struct FakeShelves(Mutex<Shelf>);

#[derive(Default)]
struct Shelf {
    channel: Option<String>,
    listings: HashMap<String, Listing>,
    asked: usize,
    covers: Vec<Cover>,
}

impl FakeShelves {
    fn lock(&self) -> MutexGuard<'_, Shelf> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn show(&self, about: &Collection, songs: &[Song], hidden: Option<usize>) {
        let listing = Listing {
            about: about.clone(),
            songs: songs.to_vec(),
            hidden,
        };
        let id = about.link.id.as_str().to_owned();
        self.lock().listings.insert(id, listing);
    }
}

impl Shelves for FakeShelves {
    fn channel(&self) -> Option<String> {
        self.lock().channel.clone()
    }

    async fn listing(&self, page: &PageLink) -> Result<Listing, ResolveError> {
        let mut shelf = self.lock();
        shelf.asked += 1;
        let listing = shelf.listings.get(page.id.as_str()).cloned();
        listing.ok_or(ResolveError::Unavailable(Reason::Gone))
    }

    async fn keep_cover(&self, cover: &Cover) {
        self.lock().covers.push(cover.clone());
    }

    async fn keep_only_covers(&self, needed: Vec<Cover>) {
        self.lock().covers.retain(|cover| needed.contains(cover));
    }
}

struct Rig {
    saver: Option<Saver>,
    provider: Arc<FakeProvider>,
    shelves: Arc<FakeShelves>,
    player: watch::Sender<View>,
    is_metered: Arc<AtomicBool>,
    pace: SavingPace,
    server: SoundServer,
}

fn quick() -> SavingPace {
    let short = Duration::from_millis(20);
    SavingPace {
        between_songs: short,
        offline: short,
        metered: short,
        not_ready: short,
        disk_full: short,
        slow_down: short,
        trouble: short,
        idle: short,
        longest_for_player: LONGEST,
    }
}

fn silent_player() -> View {
    View {
        queue: Arc::new(Queue::default()),
        now: Now {
            watched: None,
            state: PlayState::Idle,
            duration: None,
            cuts: Default::default(),
            way: None,
            tried: Tried::new(),
            ad: None,
            volume: Default::default(),
            is_muted: false,
            tune: Default::default(),
            sleep: None,
            can_undo_clear: false,
            is_finding_similar: false,
            device: None,
            devices: Vec::new(),
        },
    }
}

fn songs(count: usize) -> Vec<Song> {
    let song = |number| Song {
        cover: Some(cover(number)),
        ..song(&format!("{number:011}"))
    };
    (1..=count).map(song).collect()
}

fn cover(number: usize) -> Cover {
    let url = format!("https://lh3.googleusercontent.com/{number}=w60");
    Cover::new(url.parse().unwrap())
}

fn collection(kind: CollectionKind, id: &str) -> Collection {
    Collection {
        kind,
        link: PageLink {
            id: PageId::parse(id).unwrap(),
            params: None,
        },
        title: "A list".to_owned(),
        note: None,
        cover: None,
        explicit: false,
        plays: None,
        tie: None,
    }
}

fn playlist(id: &str) -> Collection {
    collection(CollectionKind::Playlist, id)
}

impl Rig {
    fn new() -> Self {
        Self::at(quick())
    }

    fn at(pace: SavingPace) -> Self {
        let mut rig = Self {
            saver: None,
            provider: Arc::default(),
            shelves: Arc::default(),
            player: watch::channel(silent_player()).0,
            is_metered: Arc::default(),
            pace,
            server: SoundServer::start(),
        };
        rig.restart();
        rig
    }

    fn restart(&mut self) {
        self.close();
        let net = Net::with_stand_in(self.server.address()).unwrap();
        let is_metered = self.is_metered.clone();
        let parts = SaverParts {
            provider: self.provider.clone(),
            shelves: self.shelves.clone(),
            downloads: Downloads::new(net),
            store: self.server.store().clone(),
            songs: self.server.songs().clone(),
            settings: Settings::default(),
            network: Arc::new(move || Network {
                is_metered: is_metered.load(Ordering::Acquire),
                ..Network::default()
            }),
        };
        let player = ToPlayer {
            view: self.player.subscribe(),
            tell: Box::new(|_| {}),
        };
        let runtime = self.server.runtime();
        let saver = runtime.block_on(Saver::start_at_pace(parts, player, self.pace));
        self.saver = Some(saver);
    }

    fn close(&mut self) {
        if let Some(saver) = self.saver.take() {
            self.server.runtime().block_on(saver.close());
        }
    }

    fn send(&self, order: Order) {
        self.saver.as_ref().unwrap().send(order);
    }

    fn view(&self) -> SavingView {
        self.saver.as_ref().unwrap().view().borrow().clone()
    }

    fn until(&self, what: &str, is_so: impl Fn(&SavingView) -> bool) -> SavingView {
        let deadline = Instant::now() + LONGEST;
        loop {
            let view = self.view();
            if is_so(&view) {
                return view;
            }
            assert!(Instant::now() < deadline, "never: {what}; now {view:?}");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn until_here(&self, songs: &[Song]) -> SavingView {
        self.until("all songs are here", |view| {
            let mut marks = songs.iter().map(|song| view.mark(&song.id));
            marks.all(|mark| mark == Some(SongMark::Here))
        })
    }

    fn can_save(&self, songs: &[Song]) {
        for song in songs {
            let stream = self.stream(song, SLOT as usize + 10);
            self.provider.plays(song, stream);
        }
    }

    fn stream(&self, song: &Song, length: usize) -> Stream {
        self.server.file(song.id.as_str(), vec![7; length])
    }

    fn save(&self, list: &Collection, songs: &[Song]) {
        self.shelves.show(list, songs, Some(0));
        self.send(Order::SaveList(list.clone()));
    }

    fn file(&self, song: &Song) -> SongFile {
        let mut files = self.server.songs().find(&song.id);
        assert_eq!(files.len(), 1);
        files.remove(0)
    }

    fn is_saved(&self, song: &Song) -> bool {
        let files = self.server.songs().find(&song.id);
        files.iter().any(|file| file.is_saved())
    }

    fn player_is(&self, state: PlayState) {
        self.player.send_modify(|view| view.now.state = state);
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.close();
    }
}

#[test]
fn an_album_is_saved_and_the_song_that_cannot_be_is_named() {
    let rig = Rig::new();
    let songs = songs(3);
    rig.can_save(&songs);
    let gone = ResolveError::Unavailable(Reason::Gone);
    rig.provider.always_fails(&songs[1], gone);
    let album = collection(CollectionKind::Album, "MPREb_abc");
    rig.save(&album, &songs);
    let view = rig.until_here(&[songs[0].clone(), songs[2].clone()]);
    let missing = Some(SongMark::Missing(Reason::Gone));
    assert_eq!(view.mark(&songs[1].id), missing);
    assert_eq!((view.left, view.pause), (0, None));
    assert_eq!(view.lists[0].songs.len(), 3);
    assert_eq!(view.bytes, 2 * (SLOT + 10));
    assert_eq!(rig.shelves.lock().covers, [cover(1), cover(3)]);

    rig.provider.works_again(&songs[1]);
    std::thread::sleep(A_MOMENT);
    assert_eq!(rig.view().mark(&songs[1].id), missing);
    rig.send(Order::TryAgain);
    rig.until_here(&songs);
}

#[test]
fn songs_are_asked_for_one_by_one_and_played_ones_at_once() {
    let mut pace = quick();
    pace.between_songs = Duration::from_millis(300);
    let rig = Rig::at(pace);
    let songs = songs(5);
    rig.can_save(&songs);
    for song in &songs[2..] {
        let id = rig.server.songs().keep(song, &rig.stream(song, 100));
        let file = rig.server.songs().file(id.unwrap().unwrap()).unwrap();
        file.write(0, &[vec![7; 100].into()]).unwrap();
        rig.provider.plays(song, file.stream());
    }
    let started = Instant::now();
    rig.save(&playlist("VLPLabc"), &songs);
    let view = rig.until("the first list", |view| view.left == 4);
    assert_eq!(view.time_left, 4 * pace.between_songs);
    rig.until_here(&songs);
    let took = started.elapsed();
    assert!(took >= pace.between_songs, "{took:?}");
    assert!(took < 4 * pace.between_songs, "{took:?}");
}

#[test]
fn saving_goes_on_after_a_restart() {
    let mut rig = Rig::new();
    let songs = songs(3);
    rig.can_save(&songs);
    let long = rig.stream(&songs[1], 3 * SLOT as usize);
    rig.provider.plays(&songs[1], long);
    let second = songs[1].id.as_str();
    rig.server
        .trouble(second, Trouble::StatusFrom(SLOT + 1, 503));
    rig.save(&playlist("VLPLabc"), &songs);
    rig.until("a part of the second song", |view| {
        view.loading == Some((songs[1].id.clone(), 1.0 / 3.0)) || view.pause == Some(Pause::Offline)
    });
    rig.close();
    rig.server.no_trouble(second);
    rig.restart();
    rig.until_here(&songs);
    let first_parts = format!("{second} 0-{}", SLOT - 1);
    let asked = rig.server.asked();
    assert_eq!(asked.iter().filter(|it| **it == first_parts).count(), 1);
    let of_first = rig.provider.asked();
    let of_first = of_first.iter().filter(|it| *it == songs[0].id.as_str());
    assert_eq!(of_first.count(), 1);
    assert_eq!(rig.shelves.lock().asked, 1);
}

#[test]
fn a_song_of_two_playlists_stays_until_both_are_removed() {
    let rig = Rig::new();
    let songs = songs(3);
    rig.can_save(&songs);
    let lists = [playlist("VLPLone"), playlist("VLPLtwo")];
    rig.save(&lists[0], &songs[..2]);
    rig.save(&lists[1], &songs[1..]);
    rig.until_here(&songs);
    let pins = lists.each_ref().map(|list| Pin::of_list(list).unwrap());
    assert_eq!(rig.file(&songs[1]).saved_for(), pins);

    rig.send(Order::Remove(vec![pins[0].clone()]));
    rig.until("one list", |view| view.lists.len() == 1);
    let saved = songs.iter().map(|song| rig.is_saved(song));
    assert_eq!(saved.collect::<Vec<_>>(), [false, true, true]);
    assert_eq!(rig.shelves.lock().covers, [cover(2), cover(3)]);
    rig.send(Order::Remove(vec![pins[1].clone()]));
    let view = rig.until("no list", |view| view.lists.is_empty());
    assert_eq!((view.bytes, view.marks.len()), (0, 0));
    assert!(!rig.is_saved(&songs[1]));
}

#[test]
fn a_playlist_follows_youtube_but_keeps_what_youtube_hides() {
    let mut rig = Rig::new();
    let songs = songs(3);
    rig.can_save(&songs);
    let list = playlist("VLPLabc");
    rig.save(&list, &songs[..2]);
    rig.until_here(&songs[..2]);
    let mut check = |shown: &[Song], hidden| {
        rig.close();
        let store = rig.server.store().clone();
        let record = rig.server.runtime().block_on(store.saved()).unwrap();
        let mut old = record.lists[0].clone();
        old.checked_at -= Duration::from_hours(25);
        store.keep_saved(old);
        rig.shelves.show(&list, shown, hidden);
        let asked = rig.shelves.lock().asked;
        rig.restart();
        rig.until("the check", |_| rig.shelves.lock().asked > asked);
        rig.until_here(shown);
        std::thread::sleep(A_MOMENT);
        songs.iter().map(|it| rig.is_saved(it)).collect::<Vec<_>>()
    };
    assert_eq!(check(&songs[1..], None), [true, true, true]);
    assert_eq!(check(&songs[1..], Some(1)), [true, true, true]);
    assert_eq!(check(&songs[1..], Some(0)), [false, true, true]);
}

#[test]
fn a_song_that_starts_to_play_gets_the_whole_line() {
    let rig = Rig::new();
    let songs = songs(1);
    rig.can_save(&songs);
    let id = songs[0].id.as_str();
    rig.server.trouble(id, Trouble::Slow(A_MOMENT));
    rig.send(Order::SaveSong(Arc::new(songs[0].clone())));
    rig.until("the first request", |_| !rig.server.asked().is_empty());
    rig.player_is(PlayState::Loading);
    std::thread::sleep(3 * A_MOMENT);
    assert_eq!(rig.server.asked().len(), 1);
    assert_eq!(rig.file(&songs[0]).missing_slot(), Some(0));
    rig.player_is(PlayState::Playing);
    rig.until_here(&songs);
    assert_eq!(rig.file(&songs[0]).saved_for()[0].kind, PinKind::Song);
}

#[test]
fn saving_pauses_when_youtube_or_the_network_ask_for_it() {
    let mut pace = quick();
    pace.slow_down = A_MOMENT;
    pace.metered = LONGEST;
    let rig = Rig::at(pace);
    let songs = songs(2);
    rig.can_save(&songs);
    let retry_after = Duration::from_millis(1);
    let slow_down = ResolveError::RateLimited { retry_after };
    rig.provider.fails_once(&songs[0], slow_down);
    rig.save(&playlist("VLPLabc"), &songs);
    rig.until("a pause", |view| view.pause == Some(Pause::SlowDown));
    let since = Instant::now();
    rig.until_here(&songs[..1]);
    assert!(since.elapsed() >= A_MOMENT / 2);

    let more = vec![Song {
        ..song("moremoremor")
    }];
    rig.can_save(&more);
    rig.is_metered.store(true, Ordering::Release);
    rig.send(Order::SaveSong(Arc::new(more[0].clone())));
    rig.until("a metered network", |view| {
        view.pause == Some(Pause::Metered)
    });
    rig.send(Order::UseSettings(Settings {
        save_on_metered: true,
        ..Settings::default()
    }));
    rig.until_here(&more);
}

#[test]
fn a_stream_that_ends_early_is_reported_and_other_songs_go_first() {
    let mut pace = quick();
    pace.idle = LONGEST;
    let rig = Rig::at(pace);
    let songs = songs(2);
    rig.can_save(&songs);
    let bad = songs[0].id.as_str();
    rig.server.trouble(bad, Trouble::HalfOfThePiece);
    rig.save(&playlist("VLPLabc"), &songs);
    let view = rig.until_here(&songs[1..]);
    assert_eq!(view.mark(&songs[0].id), Some(SongMark::Waiting));
    assert_eq!(rig.provider.reports(), [Why::Cut]);
    rig.server.no_trouble(bad);
    rig.send(Order::TryAgain);
    rig.until_here(&songs);
}

#[test]
fn a_lost_database_is_filled_from_the_files() {
    let mut rig = Rig::new();
    let songs = songs(2);
    rig.can_save(&songs);
    let list = playlist("VLPLabc");
    rig.save(&list, &songs);
    rig.until_here(&songs);
    rig.close();
    let pin = Pin::of_list(&list).unwrap();
    rig.server.store().forget_saved(vec![pin.clone()]);
    rig.restart();
    let view = rig.until("the list", |view| {
        view.lists.first().is_some_and(|list| list.about.is_some())
    });
    assert_eq!((view.lists.len(), &view.lists[0].pin), (1, &pin));
    rig.until_here(&songs);
}

#[test]
fn a_damaged_part_is_fetched_again_into_the_same_file() {
    let rig = Rig::new();
    let songs = songs(1);
    rig.can_save(&songs);
    rig.send(Order::SaveSong(Arc::new(songs[0].clone())));
    rig.until_here(&songs);
    let (file, asked) = (rig.file(&songs[0]), rig.server.asked().len());
    let folder = rig.server.folders().audio();
    let path = fs::read_dir(folder).unwrap().next().unwrap();
    let path = path.unwrap().path();
    let mut bytes = fs::read(&path).unwrap();
    let last = bytes.len() - 1;
    bytes[last] ^= 1;
    fs::write(path, bytes).unwrap();
    assert!(file.read(1).is_err());
    rig.until("the song is whole again", |_| file.is_complete());
    assert_eq!(rig.server.asked().len(), asked + 1);
    assert_eq!(file.read(1).unwrap(), vec![7; 10]);
}
