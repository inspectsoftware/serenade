use std::{
    collections::HashSet,
    io,
    pin::Pin as Pinned,
    sync::Arc,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use serenade_core::{
    VideoId,
    account::Tie,
    catalogue::{Collection, Cover, Listing, Song, SongKind},
    provider::{Reason, ResolveError, StreamProvider},
    settings::Settings,
};
use serenade_store::{Pin, SavedList, SongFile};
use tokio::{sync::mpsc::UnboundedReceiver, time::sleep_until};

use super::{
    Order, Pause, SavingView, Shelves,
    ledger::Ledger,
    tools::{Attempt, CannotSave, How, Tools},
};

const FAILURES_ACCEPTED: u32 = 3;

pub struct Work<P, S> {
    tools: Arc<Tools<P, S>>,
    ledger: Ledger,
    settings: Settings,
    pause: Option<(Pause, Instant)>,
    next_song_at: Instant,
    played_songs_are_good_enough: bool,
    failures: u32,
    bytes: u64,
}

struct Job {
    what: What,
    doing: Pinned<Box<dyn Future<Output = Outcome> + Send>>,
}

enum What {
    Rest,
    Check(Pin),
    Save(VideoId),
}

enum Outcome {
    Rested,
    Checked(Pin, Box<Result<Listing, ResolveError>>),
    Tried(Attempt),
}

impl<P: StreamProvider, S: Shelves> Work<P, S> {
    pub async fn begin(tools: Tools<P, S>, settings: Settings) -> Self {
        let record = tools.store.saved().await.unwrap_or_else(|error| {
            tracing::warn!(%error, "the saved lists are read from the files");
            Default::default()
        });
        let mut ledger = Ledger::new(record);
        for found in ledger.adopt(&tools.songs.saved()) {
            tools.store.keep_saved(found);
        }
        let mut work = Self {
            tools: Arc::new(tools),
            ledger,
            settings,
            pause: None,
            next_song_at: Instant::now(),
            played_songs_are_good_enough: true,
            failures: 0,
            bytes: 0,
        };
        work.tidy().await;
        work.look_at_files();
        work.publish();
        work
    }

    pub async fn run(mut self, mut orders: UnboundedReceiver<Order>) {
        let mut job = self.next_job();
        self.publish();
        loop {
            tokio::select! {
                order = orders.recv() => {
                    let Some(order) = order else { return };
                    self.obey(order).await;
                    self.look_at_files();
                    if self.is_needed(&job.what) {
                        self.publish();
                        continue;
                    }
                }
                outcome = &mut job.doing => {
                    self.take(outcome).await;
                    self.look_at_files();
                }
            }
            job = self.next_job();
            self.publish();
        }
    }

    fn is_needed(&self, what: &What) -> bool {
        match what {
            What::Rest => false,
            What::Check(pin) => self.ledger.lists().iter().any(|list| list.pin == *pin),
            What::Save(song) => !self.ledger.pins_of(song).is_empty(),
        }
    }

    fn next_job(&mut self) -> Job {
        let (now, clock) = (SystemTime::now(), Instant::now());
        self.pause = self.pause.filter(|(_, until)| clock < *until);
        if let Some((_, until)) = self.pause {
            return rest(until);
        }
        let channel = self.tools.shelves.channel();
        if let Some(pin) = self.ledger.next_check(channel.as_deref(), now, clock) {
            let (tools, list) = (self.tools.clone(), pin.clone());
            return Job {
                what: What::Check(pin),
                doing: Box::pin(async move {
                    let listing = tools.list(&list).await;
                    Outcome::Checked(list, Box::new(listing))
                }),
            };
        }
        if let Some(song) = self.ledger.next_song(channel.as_deref(), clock) {
            return self.save(song);
        }
        let idle = clock + self.tools.pace.idle;
        rest(self.ledger.next_try().map_or(idle, |next| next.min(idle)))
    }

    fn save(&self, song: Arc<Song>) -> Job {
        let pins = self.ledger.pins_of(&song.id);
        let how = How::from(&self.settings);
        let is_played = self.tools.songs.find(&song.id);
        let is_played = is_played.iter().any(SongFile::is_complete);
        let is_quick = is_played && self.played_songs_are_good_enough;
        let start = (!is_quick).then_some(self.next_song_at);
        let tools = self.tools.clone();
        Job {
            what: What::Save(song.id.clone()),
            doing: Box::pin(async move {
                if let Some(start) = start {
                    sleep_until(start.into()).await;
                }
                Outcome::Tried(tools.save(song, pins, how).await)
            }),
        }
    }

    async fn obey(&mut self, order: Order) {
        match order {
            Order::SaveSong(song) => {
                let mut pin = Pin::of_song(&song);
                if song.kind == SongKind::Upload {
                    pin.account = self.tools.shelves.channel();
                }
                self.add(SavedList {
                    songs: vec![song],
                    checked_at: SystemTime::now(),
                    ..SavedList::unread(pin, None)
                });
                self.tidy().await;
            }
            Order::SaveList(about) => {
                let Some(mut pin) = Pin::of_list(&about) else {
                    return;
                };
                if pin.is_liked_songs() || is_own(&about) {
                    pin.account = self.tools.shelves.channel();
                }
                self.add(SavedList::unread(pin, Some(about)));
            }
            Order::Remove(pins) => {
                let removed = self.ledger.remove(&pins);
                self.tools.store.forget_saved(removed);
                self.tidy().await;
                let needed = self.covers();
                self.tools.shelves.keep_only_covers(needed).await;
            }
            Order::TryAgain => {
                self.pause = None;
                self.try_again(|_| true);
            }
            Order::LookAgain(list) => self.ledger.look_again(&list),
            Order::UseSettings(settings) => {
                self.settings = settings;
                self.played_songs_are_good_enough = true;
                self.end_pause(Pause::Metered);
            }
            Order::ChangeListener => {
                self.played_songs_are_good_enough = true;
                self.end_pause(Pause::BestQuality);
                self.try_again(|why| why != Reason::Gone);
            }
        }
    }

    fn add(&mut self, list: SavedList) {
        if self.ledger.add(list.clone()) {
            self.tools.store.keep_saved(list);
        }
    }

    fn end_pause(&mut self, over: Pause) {
        self.pause = self.pause.filter(|(pause, _)| *pause != over);
    }

    fn try_again(&mut self, may_help: impl Fn(Reason) -> bool) {
        let songs = self.ledger.try_again(may_help);
        self.tools.store.may_save_again(songs);
    }

    async fn take(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Rested => {}
            Outcome::Checked(pin, listing) => match *listing {
                Ok(listing) => {
                    let renewed = self.ledger.renew(&pin, listing, SystemTime::now());
                    if let Some(renewed) = renewed {
                        self.tools.store.keep_saved(renewed);
                    }
                    self.tidy().await;
                }
                Err(error) => {
                    let error = error.into();
                    match lasting(&error) {
                        Some(_) => self.ledger.leave_until_tomorrow(&pin, SystemTime::now()),
                        None => self.wait_after(&pin.id, &error),
                    }
                }
            },
            Outcome::Tried(attempt) => self.take_attempt(attempt).await,
        }
    }

    async fn take_attempt(&mut self, attempt: Attempt) {
        let song = attempt.song;
        if let Some(asked_at) = attempt.asked_at {
            self.next_song_at = asked_at + self.tools.pace.between_songs;
            self.played_songs_are_good_enough = false;
        }
        match attempt.outcome {
            Ok(()) => {
                self.failures = 0;
                if self.ledger.pins_of(&song.id) != attempt.pins {
                    self.tidy().await;
                }
            }
            Err(error) => match lasting(&error) {
                Some(why) => {
                    self.failures = 0;
                    self.ledger.cannot_save(&song, why);
                    self.tools.store.cannot_save(song, why);
                }
                None => self.wait_after(song.id.as_str(), &error),
            },
        }
    }

    fn wait_after(&mut self, id: &str, error: &CannotSave) {
        tracing::warn!(%error, "nothing was saved");
        let pace = self.tools.pace;
        let pause = match error {
            CannotSave::Resolve(ResolveError::Offline | ResolveError::Untrusted)
            | CannotSave::Line => Some((Pause::Offline, pace.offline)),
            CannotSave::Resolve(ResolveError::RateLimited { retry_after }) => {
                Some((Pause::SlowDown, pace.slow_down.max(*retry_after)))
            }
            CannotSave::Resolve(ResolveError::TooManySongs { retry_in }) => {
                Some((Pause::SlowDown, *retry_in))
            }
            CannotSave::Resolve(ResolveError::NotYet) => Some((Pause::BestQuality, pace.not_ready)),
            CannotSave::Metered => Some((Pause::Metered, pace.metered)),
            CannotSave::Disk(error) if is_full(error) => Some((Pause::DiskFull, pace.disk_full)),
            CannotSave::Resolve(_) | CannotSave::Stream(_) | CannotSave::Disk(_) => None,
        };
        let clock = Instant::now();
        let pause = pause.or_else(|| {
            self.ledger.try_later(id, clock);
            self.failures += 1;
            (self.failures >= FAILURES_ACCEPTED).then_some((Pause::Trouble, pace.trouble))
        });
        self.pause = pause.map(|(pause, wait)| (pause, clock + wait));
    }

    async fn tidy(&mut self) {
        self.tools.tidy(self.ledger.pins().clone()).await;
    }

    fn covers(&self) -> Vec<Cover> {
        let lists = self.ledger.lists().iter();
        let covers = lists.flat_map(|list| {
            let of_list = list.about.as_ref().and_then(|about| about.cover.as_ref());
            let of_songs = list.songs.iter().filter_map(|song| song.cover.as_ref());
            of_list.into_iter().chain(of_songs)
        });
        covers.cloned().collect()
    }

    fn look_at_files(&mut self) {
        let files = self.tools.songs.saved();
        let complete = files.iter().filter(|file| file.is_complete());
        let here: HashSet<_> = complete.map(|file| file.about().song.id.clone()).collect();
        self.ledger.is_here(here);
        self.bytes = files.iter().map(SongFile::size).sum();
    }

    fn publish(&self) {
        let channel = self.tools.shelves.channel();
        let left = self.ledger.left(channel.as_deref()).count();
        let is_unread = |list: &SavedList| list.checked_at == UNIX_EPOCH && list.pin.is_list();
        let is_waiting = left > 0 || self.ledger.lists().iter().any(is_unread);
        let pause = self.pause.map(|(pause, _)| pause);
        let each = self.tools.pace.between_songs;
        let view = SavingView {
            lists: Arc::new(self.ledger.lists().to_vec()),
            marks: Arc::new(self.ledger.marks()),
            loading: None,
            left,
            time_left: each * u32::try_from(left).unwrap_or(u32::MAX),
            pause: pause.filter(|_| is_waiting),
            bytes: self.bytes,
        };
        self.tools.view.send_replace(view);
    }
}

fn rest(until: Instant) -> Job {
    Job {
        what: What::Rest,
        doing: Box::pin(async move {
            sleep_until(until.into()).await;
            Outcome::Rested
        }),
    }
}

fn is_own(list: &Collection) -> bool {
    matches!(list.tie, Some(Tie::Owning { .. }))
}

fn is_full(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
    )
}

fn lasting(error: &CannotSave) -> Option<Reason> {
    match error {
        CannotSave::Resolve(ResolveError::Unavailable(why) | ResolveError::NeedsAccount(why)) => {
            Some(*why)
        }
        _ => None,
    }
}
