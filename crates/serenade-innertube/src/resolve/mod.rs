mod memory;
#[cfg(test)]
mod tests;

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use serenade_core::{
    VideoId,
    catalogue::{Song, UpNext},
    provider::{
        Advice, Failed, Next, Purpose, Quality, Reason, ResolveError, Resolved, SimilarTo,
        StreamProvider, Tried, Want,
    },
    rules::Rules,
    stream::{Form, Playable, Stream, WayId, Why},
};
use serenade_net::{Caller, NetError};
use serenade_store::{SongFile, SongStore, Store};
use tokio::time::timeout;

use self::memory::Memory;
use crate::{Tube, TubeError, parse::PlayerAnswer};

const PER_WAY: Duration = Duration::from_secs(4);
const TOGETHER: Duration = Duration::from_secs(8);
const LEAST_SLOWDOWN: Duration = Duration::from_mins(15);
const PREFER_HLS_FOR: Duration = Duration::from_hours(24);
const SAME_MINUTE: Duration = Duration::from_mins(1);
const MANY_SONGS: usize = 200;
const PAUSE_WITH_MANY_SONGS: Duration = Duration::from_secs(1);

pub struct Resolver {
    tube: Arc<Tube>,
    store: Store,
    songs: SongStore,
    memory: Mutex<Memory>,
    wants_new_listener: AtomicBool,
    per_way: Duration,
    together: Duration,
}

struct Search<'a> {
    song: &'a VideoId,
    want: &'a Want,
    rules: Arc<Rules>,
    answers: HashMap<Arc<str>, Result<PlayerAnswer, ResolveError>>,
    tried: Tried,
    ask_feed: bool,
}

impl Resolver {
    pub fn new(tube: Arc<Tube>, store: Store, songs: SongStore) -> Self {
        Self {
            tube,
            store,
            songs,
            memory: Mutex::default(),
            wants_new_listener: AtomicBool::new(false),
            per_way: PER_WAY,
            together: TOGETHER,
        }
    }

    fn memory(&self) -> MutexGuard<'_, Memory> {
        self.memory.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn enter_network(&self, want: &Want) {
        if !self.memory().is_new_network(&want.network) {
            return;
        }
        let left = self.store.prefers_hls_for(&want.network.0).await;
        let left = left.unwrap_or_default();
        let hls_until = (!left.is_zero()).then(|| Instant::now() + left);
        self.memory().enter(want.network.clone(), hls_until);
    }

    fn stored(&self, song: &VideoId, is_wanted: impl Fn(&SongFile) -> bool) -> Option<Stream> {
        let files = self.songs.find(song);
        let complete = files.iter().filter(|file| file.is_complete());
        let best = complete
            .filter(|file| file.is_saved() || is_wanted(file))
            .max_by_key(|file| (file.is_saved(), file.length()))?;
        best.use_now();
        Some(best.stream())
    }

    fn ways(&self, search: &mut Search, skip: &[WayId]) -> Vec<WayId> {
        let now = Instant::now();
        let memory = self.memory();
        let mut ways = search.rules.guest_order();
        ways.retain(|way| !skip.contains(way));
        if search.want.purpose == Purpose::Save {
            ways.retain(|way| !is_hls(way));
        } else if memory.prefers_hls(now) {
            ways.sort_by_key(|way| !is_hls(way));
        }
        let (mut skipped, mut open) = (Vec::new(), Vec::new());
        for way in ways {
            match memory.why_skipped(&way, now) {
                Some(error) => skipped.push((way, error)),
                None => open.push(way),
            }
        }
        if open.is_empty() && !search.may_use_official(skip) {
            open.extend(skipped.into_iter().map(|(way, _)| way));
        } else {
            search.tried = skipped;
        }
        open
    }

    async fn try_way(&self, search: &mut Search<'_>, way: &WayId) -> Result<Stream, ResolveError> {
        let WayId::Client { name, form } = way else {
            return Err(ResolveError::Changed("not a way to ask".to_owned()));
        };
        if !search.answers.contains_key(name) {
            let answer = self.ask(search, name).await;
            search.answers.insert(name.clone(), answer);
        }
        let answer = search.answers[name].as_ref().map_err(Clone::clone)?;
        let quality = search.want.quality;
        let itags = [quality, Quality::Normal].map(|quality| search.rules.itags(quality));
        answer
            .stream(name, *form, &itags.concat())
            .ok_or_else(|| ResolveError::Changed(format!("{way} has no stream")))
    }

    async fn ask(&self, search: &Search<'_>, name: &str) -> Result<PlayerAnswer, ResolveError> {
        if self.wants_new_listener.load(Ordering::Acquire) {
            self.tube.change_listener().await.map_err(reason)?;
            self.wants_new_listener.store(false, Ordering::Release);
        }
        let client = search.rules.client(name);
        let client = client.ok_or_else(|| ResolveError::Changed(format!("{name} is unknown")))?;
        let purpose = search.want.purpose;
        let answer = self.tube.guest_player(client, search.song, purpose).await;
        let answer = answer.map_err(reason)?;
        match answer.refusal() {
            Some(refusal) => Err(refusal),
            None => Ok(answer),
        }
    }

    fn remember(&self, search: &mut Search, way: WayId, error: ResolveError) {
        let now = Instant::now();
        let counts = match &error {
            ResolveError::Refused | ResolveError::Changed(_) => true,
            ResolveError::TimedOut => now
                .checked_sub(SAME_MINUTE)
                .is_some_and(|since| self.tube.net().has_answers_since(since)),
            ResolveError::RateLimited { retry_after } => {
                self.memory().slow_down(&way, *retry_after, now);
                false
            }
            _ => false,
        };
        if counts {
            let mut memory = self.memory();
            search.ask_feed |= memory.failed(&way, search.song, error.clone(), now);
        }
        tracing::warn!(%way, %error, "a way to a stream failed");
        search.tried.push((way, error));
    }

    async fn search(
        &self,
        search: &mut Search<'_>,
        skip: &[WayId],
    ) -> Result<Playable, ResolveError> {
        let started = Instant::now();
        let deadline = started + self.together;
        let ways = self.ways(search, skip);
        let has_asked = !ways.is_empty();
        for way in ways {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let outcome = timeout(left.min(self.per_way), self.try_way(search, &way)).await;
            match outcome.unwrap_or(Err(ResolveError::TimedOut)) {
                Ok(stream) => return Ok(Playable::Stream(stream)),
                Err(error) => {
                    let ends = ends_the_search(&error);
                    self.remember(search, way, error);
                    if ends {
                        break;
                    }
                }
            }
        }
        let error = most_telling(&search.tried);
        let is_offline = error == ResolveError::TimedOut
            && has_asked
            && !self.tube.net().has_answers_since(started);
        if is_offline {
            Err(ResolveError::Offline)
        } else if official_may_know_better(&error) && search.may_use_official(skip) {
            Ok(Playable::Official)
        } else {
            Err(error)
        }
    }
}

impl StreamProvider for Resolver {
    async fn resolve(&self, song: &Song, want: &Want, skip: &[WayId]) -> Result<Resolved, Failed> {
        self.enter_network(want).await;
        let mut search = Search {
            song: &song.id,
            want,
            rules: self.tube.rules(),
            answers: HashMap::new(),
            tried: Tried::new(),
            ask_feed: false,
        };
        let is_enough = |file: &SongFile| search.rules.is_enough(file.about().itag, want.quality);
        let mut found = if skip.contains(&WayId::Store) {
            None
        } else {
            self.stored(&song.id, is_enough).map(Playable::Stream)
        };
        let mut error = ResolveError::Offline;
        if found.is_none() {
            match self.search(&mut search, skip).await {
                Ok(playable) => found = Some(playable),
                Err(reason) => error = reason,
            }
        }
        if found.is_none() && error == ResolveError::Offline {
            found = self.stored(&song.id, |_| true).map(Playable::Stream);
        }
        let Search {
            tried, ask_feed, ..
        } = search;
        match found {
            Some(playable) => Ok(Resolved {
                playable,
                tried,
                ask_feed,
            }),
            None => Err(Failed {
                error,
                tried,
                ask_feed,
            }),
        }
    }

    async fn similar(&self, to: &SimilarTo) -> Result<UpNext, ResolveError> {
        let answer = match to {
            SimilarTo::Song(song) => self.tube.up_next(Some(song.clone()), song.radio()).await,
            SimilarTo::List(list) => self.tube.up_next(None, list.radio()).await,
            SimilarTo::More(next) => self.tube.more_up_next(next.clone()).await,
        };
        answer.map_err(reason)
    }

    fn report(&self, song: &VideoId, way: &WayId, why: Why) -> Advice {
        let now = Instant::now();
        let mut memory = self.memory();
        let again = Advice {
            next: Next::SameWay,
            ask_feed: false,
        };
        match why {
            Why::Expired => return again,
            Why::Damaged => {
                let is_again = memory.is_damaged_again(song, now);
                let files = self.songs.find(song);
                if *way != WayId::Store || files.iter().all(SongFile::is_complete) {
                    files.iter().for_each(SongFile::lose_everything);
                }
                if !is_again || *way == WayId::Store {
                    return again;
                }
            }
            Why::Cut if is_file(way) => {
                if memory.may_change_listener(now) {
                    self.wants_new_listener.store(true, Ordering::Release);
                    return again;
                }
                memory.prefer_hls(now + PREFER_HLS_FOR);
                if let Some(network) = memory.network() {
                    self.store.prefer_hls(&network.0, PREFER_HLS_FOR);
                }
            }
            Why::Cut | Why::Refused => {}
        }
        Advice {
            next: Next::NextWay,
            ask_feed: *way != WayId::Official
                && memory.failed(way, song, ResolveError::Refused, now),
        }
    }

    fn pause_before_next(&self) -> Duration {
        let used = self.tube.net().songs_in_the_last_hour(Caller::Guest);
        if used >= MANY_SONGS {
            PAUSE_WITH_MANY_SONGS
        } else {
            Duration::ZERO
        }
    }

    fn use_rules(&self, rules: Rules) {
        self.tube.use_rules(rules);
        self.memory().forget_failures();
    }
}

impl Search<'_> {
    fn may_use_official(&self, skip: &[WayId]) -> bool {
        self.want.purpose == Purpose::Play && !skip.contains(&WayId::Official)
    }
}

fn is_hls(way: &WayId) -> bool {
    matches!(
        way,
        WayId::Client {
            form: Form::Hls,
            ..
        }
    )
}

fn is_file(way: &WayId) -> bool {
    matches!(
        way,
        WayId::Client {
            form: Form::File,
            ..
        }
    )
}

fn ends_the_search(error: &ResolveError) -> bool {
    matches!(
        error,
        ResolveError::Offline
            | ResolveError::TooManySongs { .. }
            | ResolveError::Unavailable(Reason::Gone | Reason::Live)
    )
}

fn official_may_know_better(error: &ResolveError) -> bool {
    matches!(
        error,
        ResolveError::Refused
            | ResolveError::Changed(_)
            | ResolveError::TimedOut
            | ResolveError::RateLimited { .. }
            | ResolveError::Unavailable(Reason::NotOffered)
    )
}

fn most_telling(tried: &Tried) -> ResolveError {
    let rank = |error: &ResolveError| match error {
        ResolveError::Unavailable(_) => 5,
        ResolveError::NeedsAccount(_) => 4,
        ResolveError::TooManySongs { .. } => 3,
        ResolveError::Offline => 2,
        ResolveError::RateLimited { .. } => 1,
        _ => 0,
    };
    let errors = tried.iter().map(|(_, error)| error);
    errors
        .max_by_key(|error| rank(error))
        .cloned()
        .unwrap_or(ResolveError::TimedOut)
}

fn reason(error: TubeError) -> ResolveError {
    match error {
        TubeError::Net(NetError::Offline) => ResolveError::Offline,
        TubeError::Net(NetError::TimedOut | NetError::Failed(_)) => ResolveError::TimedOut,
        TubeError::Net(NetError::RateLimited { retry_after }) => ResolveError::RateLimited {
            retry_after: retry_after.unwrap_or_default().max(LEAST_SLOWDOWN),
        },
        TubeError::Net(NetError::BudgetUsed { retry_in }) => {
            ResolveError::TooManySongs { retry_in }
        }
        TubeError::Net(NetError::Status(_)) => ResolveError::Refused,
        other => ResolveError::Changed(other.to_string()),
    }
}
