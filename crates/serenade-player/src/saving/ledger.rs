use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serenade_core::{
    PlaylistId, VideoId,
    catalogue::{Listing, Song, SongKind},
    provider::Reason,
};
use serenade_store::{Pin, PinKind, SavedList, SavedRecord, SongFile};

use super::SongMark;

const DAY: Duration = Duration::from_hours(24);
const FIRST_WAIT: Duration = Duration::from_mins(1);
const LONGEST_WAIT: Duration = Duration::from_hours(6);
const LONGER_EACH_TIME: u32 = 4;

#[derive(Default)]
pub struct Ledger {
    lists: Vec<SavedList>,
    songs: Vec<Arc<Song>>,
    pins: HashMap<VideoId, Vec<Pin>>,
    here: HashSet<VideoId>,
    missing: HashMap<VideoId, Reason>,
    later: HashMap<String, Later>,
}

#[derive(Clone, Copy)]
struct Later {
    failures: u32,
    until: Instant,
}

impl Ledger {
    pub fn new(record: SavedRecord) -> Self {
        let mut ledger = Self {
            lists: record.lists,
            missing: record.unsavable.into_iter().collect(),
            ..Self::default()
        };
        ledger.count_songs();
        ledger
    }

    pub fn lists(&self) -> &[SavedList] {
        &self.lists
    }

    pub fn pins(&self) -> &HashMap<VideoId, Vec<Pin>> {
        &self.pins
    }

    pub fn pins_of(&self, song: &VideoId) -> Vec<Pin> {
        self.pins.get(song).cloned().unwrap_or_default()
    }

    pub fn adopt(&mut self, files: &[SongFile]) -> Vec<SavedList> {
        let known = self.lists.len();
        for file in files {
            for pin in file.saved_for() {
                let of_pin = self.lists.iter().position(|list| list.pin == pin);
                let at = of_pin.unwrap_or_else(|| {
                    self.lists.push(SavedList::unread(pin, None));
                    self.lists.len() - 1
                });
                if at >= known {
                    let song = Arc::new(file.about().song.clone());
                    self.lists[at].songs.push(song);
                }
            }
        }
        self.count_songs();
        self.lists[known..].to_vec()
    }

    pub fn add(&mut self, list: SavedList) -> bool {
        let mut known = self.lists.iter();
        let is_new = !known.any(|known| known.pin.is_about_the_same(&list.pin));
        if is_new {
            self.lists.push(list);
            self.count_songs();
        }
        is_new
    }

    pub fn remove(&mut self, pins: &[Pin]) -> Vec<Pin> {
        let mut removed = Vec::new();
        self.lists.retain(|list| {
            let is_named = pins.iter().any(|pin| pin.is_about_the_same(&list.pin));
            removed.extend(is_named.then(|| list.pin.clone()));
            !is_named
        });
        self.count_songs();
        removed
    }

    pub fn renew(&mut self, pin: &Pin, listing: Listing, now: SystemTime) -> Option<SavedList> {
        self.later.remove(&pin.id);
        let list = self.lists.iter_mut().find(|list| list.pin == *pin)?;
        let before = std::mem::take(&mut list.songs);
        list.songs = listing.songs.into_iter().map(Arc::new).collect();
        let shown: HashSet<_> = list.songs.iter().map(|song| song.id.clone()).collect();
        let gone = before.into_iter().filter(|song| !shown.contains(&song.id));
        let gone: Vec<_> = gone.collect();
        match listing.hidden {
            Some(hidden) if gone.is_empty() || hidden <= list.hidden => list.hidden = hidden,
            _ => list.songs.extend(gone),
        }
        list.about = Some(listing.about);
        list.checked_at = now;
        let renewed = list.clone();
        self.count_songs();
        Some(renewed)
    }

    pub fn leave_until_tomorrow(&mut self, pin: &Pin, now: SystemTime) {
        self.later.remove(&pin.id);
        if let Some(list) = self.lists.iter_mut().find(|list| list.pin == *pin) {
            list.checked_at = now;
        }
    }

    pub fn look_again(&mut self, playlist: &PlaylistId) {
        let is_it = |pin: &Pin| pin.kind == PinKind::Playlist && pin.id == playlist.as_str();
        for list in self.lists.iter_mut().filter(|list| is_it(&list.pin)) {
            self.later.remove(&list.pin.id);
            list.checked_at = UNIX_EPOCH;
        }
    }

    pub fn next_check(
        &self,
        channel: Option<&str>,
        now: SystemTime,
        clock: Instant,
    ) -> Option<Pin> {
        let is_due = |list: &&SavedList| {
            let passed = now.duration_since(list.checked_at);
            let is_old = passed.is_ok_and(|passed| passed >= DAY);
            list.pin.is_list()
                && (list.checked_at == UNIX_EPOCH || (is_old && list.pin.kind == PinKind::Playlist))
                && may_see(&list.pin, channel)
                && !self.waits(&list.pin.id, clock)
        };
        self.lists.iter().find(is_due).map(|list| list.pin.clone())
    }

    pub fn next_song(&self, channel: Option<&str>, clock: Instant) -> Option<Arc<Song>> {
        let mut left = self.left(channel);
        left.find(|song| !self.waits(song.id.as_str(), clock))
            .cloned()
    }

    pub fn left(&self, channel: Option<&str>) -> impl Iterator<Item = &Arc<Song>> {
        let may_ask = move |song: &Song| {
            let mut pins = self.pins[&song.id].iter();
            song.kind != SongKind::Upload || pins.any(|pin| may_see(pin, channel))
        };
        let songs = self.songs.iter();
        songs.filter(move |song| self.mark(song) == SongMark::Waiting && may_ask(song))
    }

    pub fn next_try(&self) -> Option<Instant> {
        self.later.values().map(|later| later.until).min()
    }

    pub fn try_later(&mut self, id: &str, clock: Instant) {
        let failures = self.later.get(id).map_or(0, |later| later.failures);
        let wait = FIRST_WAIT * LONGER_EACH_TIME.saturating_pow(failures.min(5));
        let later = Later {
            failures: failures + 1,
            until: clock + wait.min(LONGEST_WAIT),
        };
        self.later.insert(id.to_owned(), later);
    }

    pub fn cannot_save(&mut self, song: &Song, why: Reason) {
        self.later.remove(song.id.as_str());
        self.missing.insert(song.id.clone(), why);
    }

    pub fn try_again(&mut self, may_help: impl Fn(Reason) -> bool) -> Vec<VideoId> {
        self.later.clear();
        let of_interest = self.missing.extract_if(|_, why| may_help(*why));
        of_interest.map(|(song, _)| song).collect()
    }

    pub fn is_here(&mut self, songs: HashSet<VideoId>) {
        for song in &songs {
            self.missing.remove(song);
            self.later.remove(song.as_str());
        }
        self.here = songs;
    }

    pub fn marks(&self) -> HashMap<VideoId, SongMark> {
        let marks = self.songs.iter().map(|it| (it.id.clone(), self.mark(it)));
        marks.collect()
    }

    fn mark(&self, song: &Song) -> SongMark {
        if self.here.contains(&song.id) {
            SongMark::Here
        } else if let Some(why) = self.missing.get(&song.id) {
            SongMark::Missing(*why)
        } else if song.playable {
            SongMark::Waiting
        } else {
            SongMark::Missing(Reason::NotOffered)
        }
    }

    fn waits(&self, id: &str, clock: Instant) -> bool {
        self.later.get(id).is_some_and(|later| clock < later.until)
    }

    fn count_songs(&mut self) {
        self.songs.clear();
        self.pins.clear();
        let singles = self.lists.iter().filter(|list| !list.pin.is_list());
        let others = self.lists.iter().filter(|list| list.pin.is_list());
        for list in singles.chain(others) {
            for song in &list.songs {
                let pins = self.pins.entry(song.id.clone()).or_default();
                if pins.is_empty() {
                    self.songs.push(song.clone());
                }
                if !pins.contains(&list.pin) {
                    pins.push(list.pin.clone());
                }
            }
        }
    }
}

fn may_see(pin: &Pin, channel: Option<&str>) -> bool {
    let account = pin.account.as_deref();
    account.is_none_or(|account| channel == Some(account))
}

#[cfg(test)]
mod tests {
    use serenade_core::{
        PageId,
        catalogue::{Collection, CollectionKind, PageLink},
    };
    use serenade_testkit::song;

    use super::*;

    fn songs(numbers: &[u32]) -> Vec<Song> {
        let numbers = numbers.iter();
        numbers.map(|it| song(&format!("{it:011}"))).collect()
    }

    fn collection(id: &str) -> Collection {
        Collection {
            kind: CollectionKind::Playlist,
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

    fn list(id: &str, numbers: &[u32]) -> SavedList {
        let about = collection(id);
        SavedList {
            pin: Pin::of_list(&about).unwrap(),
            about: Some(about),
            songs: songs(numbers).into_iter().map(Arc::new).collect(),
            hidden: 0,
            checked_at: UNIX_EPOCH,
        }
    }

    fn listing(numbers: &[u32], hidden: Option<usize>) -> Listing {
        Listing {
            about: collection("VLPLone"),
            songs: songs(numbers),
            hidden,
        }
    }

    fn wanted(ledger: &Ledger) -> Vec<u32> {
        let numbers = ledger.left(None).map(|song| song.id.as_str().parse());
        numbers.collect::<Result<_, _>>().unwrap()
    }

    #[test]
    fn a_song_in_two_lists_is_wanted_once_until_both_are_gone() {
        let mut ledger = Ledger::default();
        let (one, two) = (list("VLPLone", &[1, 2, 2]), list("VLPLtwo", &[2, 3]));
        assert!(ledger.add(one.clone()) && ledger.add(two.clone()));
        assert!(!ledger.add(one.clone()));
        assert_eq!(wanted(&ledger), [1, 2, 3]);
        let shared = &one.songs[1].id;
        assert_eq!(ledger.pins_of(shared), [one.pin.clone(), two.pin.clone()]);
        assert_eq!(ledger.remove(std::slice::from_ref(&one.pin)), [one.pin]);
        assert_eq!(ledger.pins_of(shared), [two.pin]);
        assert_eq!(wanted(&ledger), [2, 3]);
    }

    #[test]
    fn single_songs_come_before_lists() {
        let mut ledger = Ledger::default();
        ledger.add(list("VLPLone", &[1, 2]));
        let single = songs(&[9]).remove(0);
        let pin = Pin::of_song(&single);
        ledger.add(SavedList {
            songs: vec![Arc::new(single)],
            ..SavedList::unread(pin, None)
        });
        assert_eq!(wanted(&ledger), [9, 1, 2]);
    }

    #[test]
    fn songs_leave_when_they_are_taken_out_but_not_when_youtube_hides_them() {
        let mut ledger = Ledger::default();
        let new = list("VLPLone", &[]);
        let pin = new.pin.clone();
        ledger.add(new);
        let mut renew = |numbers: &[u32], hidden| {
            let listing = listing(numbers, hidden);
            ledger.renew(&pin, listing, SystemTime::now()).unwrap();
            wanted(&ledger)
        };
        assert_eq!(renew(&[1, 2, 3], Some(16)), [1, 2, 3]);
        assert_eq!(renew(&[4, 1], None), [4, 1, 2, 3]);
        assert_eq!(renew(&[4, 1, 2], Some(17)), [4, 1, 2, 3]);
        assert_eq!(renew(&[4, 1, 3], Some(16)), [4, 1, 3]);
        assert_eq!(renew(&[4, 1, 3], Some(18)), [4, 1, 3]);
        assert_eq!(renew(&[4, 1], Some(18)), [4, 1]);
    }

    #[test]
    fn playlists_are_checked_daily_and_albums_once() {
        let mut ledger = Ledger::default();
        let (now, clock) = (SystemTime::now(), Instant::now());
        let playlist = list("VLPLone", &[]);
        let mut album = list("VLPLtwo", &[]);
        album.pin.kind = PinKind::Album;
        let pins = [playlist.pin.clone(), album.pin.clone()];
        ledger.add(playlist);
        ledger.add(album);
        for pin in &pins {
            assert_eq!(ledger.next_check(None, now, clock).as_ref(), Some(pin));
            ledger.leave_until_tomorrow(pin, now);
        }
        assert_eq!(ledger.next_check(None, now + DAY / 2, clock), None);
        let tomorrow = ledger.next_check(None, now + DAY, clock);
        assert_eq!(tomorrow.as_ref(), Some(&pins[0]));
        let playlist = PlaylistId::parse(&pins[0].id).unwrap();
        ledger.look_again(&playlist);
        assert_eq!(ledger.next_check(None, now, clock).as_ref(), Some(&pins[0]));
        ledger.try_later(&pins[0].id, clock);
        assert_eq!(ledger.next_check(None, now + DAY, clock), None);
        let soon = clock + FIRST_WAIT;
        assert!(ledger.next_check(None, now + DAY, soon).is_some());
    }

    #[test]
    fn what_belongs_to_an_account_waits_for_it() {
        let mut ledger = Ledger::default();
        let mut own = list("VLPLone", &[1, 2]);
        own.pin.account = Some("anna".to_owned());
        let mut upload = Song::clone(&own.songs[0]);
        upload.kind = SongKind::Upload;
        own.songs[0] = Arc::new(upload);
        ledger.add(own);
        let (now, clock) = (SystemTime::now(), Instant::now());
        let count = |channel| ledger.left(channel).count();
        assert_eq!(
            (count(None), count(Some("ben")), count(Some("anna"))),
            (1, 1, 2)
        );
        assert_eq!(ledger.next_check(Some("ben"), now, clock), None);
        assert!(ledger.next_check(Some("anna"), now, clock).is_some());
    }

    #[test]
    fn a_failed_song_waits_longer_each_time_and_lets_others_pass() {
        let mut ledger = Ledger::default();
        ledger.add(list("VLPLone", &[1, 2]));
        let clock = Instant::now();
        let next = |ledger: &Ledger, clock| {
            let song = ledger.next_song(None, clock);
            song.map(|song| song.id.as_str().parse::<u32>().unwrap())
        };
        let first = format!("{:011}", 1);
        ledger.try_later(&first, clock);
        assert_eq!(next(&ledger, clock), Some(2));
        assert_eq!(next(&ledger, clock + FIRST_WAIT), Some(1));
        ledger.try_later(&first, clock);
        assert_eq!(next(&ledger, clock + 3 * FIRST_WAIT), Some(2));
        assert_eq!(ledger.next_try(), Some(clock + 4 * FIRST_WAIT));
        for _ in 0..9 {
            ledger.try_later(&first, clock);
        }
        assert_eq!(ledger.next_try(), Some(clock + LONGEST_WAIT));

        ledger.cannot_save(&songs(&[1])[0], Reason::Age);
        ledger.cannot_save(&songs(&[2])[0], Reason::Gone);
        assert_eq!(next(&ledger, clock), None);
        let again = ledger.try_again(|why| why == Reason::Age);
        assert_eq!(again, [songs(&[1])[0].id.clone()]);
        assert_eq!(wanted(&ledger), [1]);
    }

    #[test]
    fn a_greyed_out_song_is_missing_unless_it_is_already_here() {
        let mut ledger = Ledger::default();
        let mut list = list("VLPLone", &[1]);
        let mut grey = Song::clone(&list.songs[0]);
        grey.playable = false;
        let id = grey.id.clone();
        list.songs[0] = Arc::new(grey);
        ledger.add(list);
        assert_eq!(ledger.marks()[&id], SongMark::Missing(Reason::NotOffered));
        ledger.is_here([id.clone()].into());
        assert_eq!(ledger.marks()[&id], SongMark::Here);
    }
}
