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
    account::Tier,
    catalogue::{Song, SongKind, UpNext},
    provider::{
        Advice, Failed, Next, Purpose, Quality, Reason, ResolveError, Resolved, SimilarTo,
        StreamProvider, Tried, Want,
    },
    rules::Rules,
    stream::{Form, Guise, Playable, Stream, WayId, Why},
};
use serenade_net::{Caller, NetError};
use serenade_store::{SongFile, SongStore, Store};
use tokio::time::timeout;

use self::memory::Memory;
use crate::{Session, SolverKeeper, Tube, TubeError, parse::PlayerAnswer, solver::Challenges};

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
    solver: Arc<SolverKeeper>,
    memory: Mutex<Memory>,
    wants_new_listener: AtomicBool,
    per_way: Duration,
    together: Duration,
}

struct Search<'a> {
    song: &'a VideoId,
    is_upload: bool,
    want: &'a Want,
    rules: Arc<Rules>,
    account: Option<Session>,
    answers: HashMap<Arc<str>, Result<PlayerAnswer, Miss>>,
    tried: Tried,
    ask_feed: bool,
}

#[derive(Clone, Debug)]
enum Miss {
    PassedOver,
    Failed(ResolveError),
}

impl Resolver {
    pub fn new(tube: Arc<Tube>, store: Store, songs: SongStore, solver: Arc<SolverKeeper>) -> Self {
        Self {
            tube,
            store,
            songs,
            solver,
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
        let tier = search.account.as_ref().map(Session::tier);
        let mut ways = search.rules.order_for(tier);
        ways.retain(|way| !skip.contains(way) && self.is_open(way, search.want));
        if search.is_upload && search.account.is_some() {
            ways.retain(|way| search.rules.needs_account(way));
        }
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

    fn is_open(&self, way: &WayId, want: &Want) -> bool {
        let WayId::Client { form, .. } = way else {
            return false;
        };
        match form {
            Form::File | Form::Hls => true,
            Form::High => want.quality == Quality::High && self.solver.ready().is_some(),
            Form::Normal => self.solver.ready().is_some(),
            Form::Ask => want.purpose == Purpose::Play,
        }
    }

    async fn try_way(&self, search: &mut Search<'_>, way: &WayId) -> Result<Playable, Miss> {
        let WayId::Client { name, form } = way else {
            return Err(Miss::PassedOver);
        };
        if !search.answers.contains_key(name) {
            let answer = if search.rules.needs_account(way) {
                self.ask_as_account(search).await
            } else {
                self.ask(search, name).await.map_err(Miss::Failed)
            };
            search.answers.insert(name.clone(), answer);
        }
        let answer = search.answers[name].as_ref().map_err(Clone::clone)?;
        let quality = search.want.quality;
        let itags = [quality, Quality::Normal].map(|quality| search.rules.itags(quality));
        let stream = match form {
            Form::File | Form::Hls => answer.stream(name, *form, &itags.concat()),
            Form::High | Form::Normal => self.unlock(answer, way, &itags.concat()).await?,
            Form::Ask if search.want.may_be_recorded => {
                return Ok(Playable::Official(Guise::Account));
            }
            Form::Ask => return Err(ResolveError::AccountUnused.into()),
        };
        stream
            .map(Playable::Stream)
            .ok_or_else(|| ResolveError::Changed(format!("{way} has no stream")).into())
    }

    async fn unlock(
        &self,
        answer: &PlayerAnswer,
        way: &WayId,
        itags: &[u16],
    ) -> Result<Option<Stream>, Miss> {
        let solver = self.solver.ready().ok_or(Miss::PassedOver)?;
        let Some(format) = answer.locked(itags) else {
            return Ok(None);
        };
        let locked = Challenges {
            n: format.url.n.clone(),
            signature: format.url.signature.clone(),
        };
        let open = solver.solve(locked).await.map_err(|error| {
            self.solver.note_trouble();
            reason(error)
        })?;
        Ok(answer.file(way, format, &open))
    }

    async fn ask_as_account(&self, search: &Search<'_>) -> Result<PlayerAnswer, Miss> {
        let session = search.account.as_ref().ok_or(Miss::PassedOver)?;
        let timestamp = self.solver.ready().map(|it| it.signature_timestamp);
        let answer = self.tube.account_player(session, search.song, timestamp);
        let answer = match answer.await {
            Err(TubeError::Expired) => return Err(Miss::PassedOver),
            answer => answer.map_err(reason)?,
        };
        match answer.refusal() {
            Some(refusal) => Err(refusal.into()),
            None => Ok(answer),
        }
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
        let mut guests_are_done = false;
        for way in ways {
            let is_for_accounts = search.rules.needs_account(&way);
            if guests_are_done && !is_for_accounts {
                continue;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            let outcome = timeout(left.min(self.per_way), self.try_way(search, &way)).await;
            match outcome.unwrap_or(Err(ResolveError::TimedOut.into())) {
                Ok(playable) => return Ok(playable),
                Err(Miss::PassedOver) => {}
                Err(Miss::Failed(error)) => {
                    let ends = ends_the_search(&error);
                    guests_are_done |= !is_for_accounts && is_about_the_song(&error);
                    self.remember(search, way, error);
                    if ends {
                        break;
                    }
                }
            }
        }
        search.ask_feed |= search.account.is_some() && self.solver.take_trouble();
        let error = most_telling(&search.tried);
        let is_offline = error == ResolveError::TimedOut
            && has_asked
            && !self.tube.net().has_answers_since(started);
        if is_offline {
            Err(ResolveError::Offline)
        } else if search.official_may_know_better(&error) && search.may_use_official(skip) {
            Ok(Playable::Official(search.guise()))
        } else {
            Err(error)
        }
    }
}

impl StreamProvider for Resolver {
    async fn resolve(&self, song: &Song, want: &Want, skip: &[WayId]) -> Result<Resolved, Failed> {
        self.enter_network(want).await;
        let account = self.tube.session().filter(|it| !it.login().is_over());
        let mut search = Search {
            song: &song.id,
            is_upload: song.kind == SongKind::Upload,
            want,
            rules: self.tube.rules(),
            account,
            answers: HashMap::new(),
            tried: Tried::new(),
            ask_feed: false,
        };
        let has_premium =
            search.has_premium() && want.quality == Quality::High && self.solver.ready().is_some();
        let is_enough = |file: &SongFile| {
            let itag = file.about().itag;
            if has_premium {
                search.rules.is_premium_only(itag)
            } else {
                search.rules.is_enough(itag, want.quality)
            }
        };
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
        let has_no_connection = matches!(error, ResolveError::Offline | ResolveError::Untrusted);
        if found.is_none() && has_no_connection {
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
            Why::Cut | Why::Refused if self.tube.rules().needs_account(way) => {
                self.tube.doubt_tier();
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

    fn has_premium(&self) -> bool {
        let tier = self.account.as_ref().map(Session::tier);
        tier == Some(Tier::Premium)
    }

    /// The official page keeps the plays of an account itself, so it runs without one
    /// unless they may be recorded.
    fn guise(&self) -> Guise {
        if self.has_premium() && self.want.may_be_recorded {
            Guise::Account
        } else {
            Guise::Guest
        }
    }

    fn official_may_know_better(&self, error: &ResolveError) -> bool {
        let is_unused = |error: &ResolveError| *error == ResolveError::AccountUnused;
        let mut others = self.tried.iter().filter(|(_, error)| !is_unused(error));
        if is_unused(error) {
            others.all(|(_, error)| official_may_know_better(error))
        } else {
            official_may_know_better(error)
        }
    }
}

impl From<ResolveError> for Miss {
    fn from(error: ResolveError) -> Self {
        Self::Failed(error)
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
        ResolveError::Offline | ResolveError::Untrusted | ResolveError::TooManySongs { .. }
    )
}

fn is_about_the_song(error: &ResolveError) -> bool {
    matches!(
        error,
        ResolveError::Unavailable(Reason::Gone | Reason::Live) | ResolveError::NeedsAccount(_)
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
        ResolveError::AccountUnused => 6,
        ResolveError::Unavailable(_) => 5,
        ResolveError::NeedsAccount(_) => 4,
        ResolveError::TooManySongs { .. } => 3,
        ResolveError::Offline | ResolveError::Untrusted => 2,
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
        TubeError::Net(NetError::Untrusted) => ResolveError::Untrusted,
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
