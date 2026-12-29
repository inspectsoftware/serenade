use std::{
    collections::{HashMap, VecDeque},
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use serenade_core::{
    VideoId,
    catalogue::{Continuation, Song, UpNext},
    provider::{
        Advice, Failed, Next, ResolveError, Resolved, SimilarTo, StreamProvider, Tried, Want,
    },
    rules::Rules,
    stream::{Guise, Playable, Stream, WayId, Why},
};

#[derive(Default)]
pub struct FakeProvider(Mutex<State>);

#[derive(Default)]
struct State {
    playable: HashMap<VideoId, Playable>,
    errors: HashMap<VideoId, VecDeque<ResolveError>>,
    always: HashMap<VideoId, ResolveError>,
    asked: Vec<String>,
    similar: VecDeque<Vec<Song>>,
    album_versions: HashMap<VideoId, Song>,
    similar_asked: Vec<SimilarTo>,
    reports: Vec<Why>,
    takes: Duration,
}

impl FakeProvider {
    pub fn plays(&self, song: &Song, stream: Stream) {
        self.set(song, Playable::Stream(stream));
    }

    pub fn plays_officially(&self, song: &Song) {
        self.set(song, Playable::Official(Guise::Guest));
    }

    pub fn plays_officially_as_account(&self, song: &Song) {
        self.set(song, Playable::Official(Guise::Account));
    }

    fn set(&self, song: &Song, playable: Playable) {
        self.lock().playable.insert(song.id.clone(), playable);
    }

    pub fn fails_once(&self, song: &Song, error: ResolveError) {
        let errors = &mut self.lock().errors;
        errors.entry(song.id.clone()).or_default().push_back(error);
    }

    pub fn always_fails(&self, song: &Song, error: ResolveError) {
        self.lock().always.insert(song.id.clone(), error);
    }

    pub fn works_again(&self, song: &Song) {
        self.lock().always.remove(&song.id);
    }

    pub fn takes(&self, time: Duration) {
        self.lock().takes = time;
    }

    pub fn finds_similar(&self, songs: Vec<Song>) {
        self.lock().similar.push_back(songs);
    }

    pub fn has_on_an_album(&self, video: &Song, song: &Song) {
        let versions = &mut self.lock().album_versions;
        versions.insert(video.id.clone(), song.clone());
    }

    pub fn asked(&self) -> Vec<String> {
        self.lock().asked.clone()
    }

    pub fn similar_asked(&self) -> Vec<SimilarTo> {
        self.lock().similar_asked.clone()
    }

    pub fn reports(&self) -> Vec<Why> {
        self.lock().reports.clone()
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl StreamProvider for FakeProvider {
    async fn resolve(&self, song: &Song, want: &Want, skip: &[WayId]) -> Result<Resolved, Failed> {
        let takes = {
            let mut state = self.lock();
            state.asked.push(song.id.as_str().to_owned());
            state.takes
        };
        tokio::time::sleep(takes).await;
        let mut state = self.lock();
        let error = state
            .errors
            .get_mut(&song.id)
            .and_then(VecDeque::pop_front)
            .or_else(|| state.always.get(&song.id).cloned());
        let playable = state.playable.get(&song.id);
        let error = error.or_else(|| {
            let is_unused = playable == Some(&Playable::Official(Guise::Account));
            (is_unused && !want.may_be_recorded).then_some(ResolveError::AccountUnused)
        });
        let is_skipped = |playable: &&Playable| {
            playable.way() == &WayId::Official && skip.contains(&WayId::Official)
        };
        match (error, playable.filter(|playable| !is_skipped(playable))) {
            (None, Some(playable)) => Ok(Resolved {
                playable: playable.clone(),
                tried: Tried::new(),
                ask_feed: false,
            }),
            (error, _) => Err(Failed {
                error: error.unwrap_or(ResolveError::TimedOut),
                tried: Tried::new(),
                ask_feed: false,
            }),
        }
    }

    async fn album_version(&self, video: &Song) -> Result<Option<Song>, ResolveError> {
        Ok(self.lock().album_versions.get(&video.id).cloned())
    }

    async fn similar(&self, to: &SimilarTo) -> Result<UpNext, ResolveError> {
        let mut state = self.lock();
        state.similar_asked.push(to.clone());
        let songs = state.similar.pop_front().ok_or(ResolveError::TimedOut)?;
        Ok(UpNext {
            songs,
            current: 0,
            next: Some(Continuation("more".to_owned())),
            lyrics: None,
            related: None,
            skipped: Vec::new(),
        })
    }

    fn report(&self, _: &VideoId, way: &WayId, why: Why) -> Advice {
        self.lock().reports.push(why);
        Advice {
            next: match way {
                WayId::Official => Next::NextWay,
                _ => Next::SameWay,
            },
            ask_feed: false,
        }
    }

    fn pause_before_next(&self) -> Duration {
        Duration::ZERO
    }

    fn use_rules(&self, _: Rules) {}
}
