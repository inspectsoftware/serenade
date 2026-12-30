use std::{sync::Arc, time::Duration};

use serenade_audio::{Device, DeviceState, Engine, Event, PlayState};
use serenade_core::{
    VideoId, Volume,
    catalogue::{Named, Song, UpNext},
    cuts::{Cuts, Part},
    effects::Tune,
    helper::VideoPlace,
    provider::{ResolveError, SimilarTo, StreamProvider, Tried},
    queue::{EntryId, Queue, Repeat},
    rules::Rules,
    settings::Settings,
    stream::{LoadId, WayId},
};
use serenade_services::Feed;
use serenade_store::{SongStore, Store, StoreError};
use tokio::{
    sync::{
        mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
        watch,
    },
    task::JoinHandle,
};
use url::Url;

use crate::{
    core::{Core, Pace},
    finder::{AskNetwork, AskParts, Found},
    helper::StartHelper,
    listener::{Listener, Reporter},
    sleep::{Sleep, SleepRule},
};

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    PlaySongs {
        songs: Vec<Song>,
        origin: Option<Named>,
        first: usize,
        from: Duration,
    },
    PlaySimilar(SimilarTo),
    AddNext {
        songs: Vec<Song>,
        origin: Option<Named>,
    },
    AddLast {
        songs: Vec<Song>,
        origin: Option<Named>,
    },
    PlayEntry(EntryId),
    MoveEntry {
        entry: EntryId,
        place: usize,
    },
    Remove(Vec<EntryId>),
    Clear,
    UndoClear,
    Toggle,
    Play,
    Pause,
    Seek(Duration),
    Next,
    Previous,
    Shuffle(bool),
    Repeat(Repeat),
    SetVolume(Volume),
    Mute(bool),
    SetTune(Tune),
    SetSleepTimer(Option<SleepRule>),
    UseSettings(Settings),
    /// Another account listens now, or the same one signed in again.
    ChangeListener,
    /// The listener likes or dislikes a song that may come up soon.
    ReviewQueue,
    ListDevices,
    LookForFixes,
    OpenVideo {
        video: Arc<Song>,
        /// The song in the queue whose video this is, if it is that one.
        of: VideoId,
        from: Duration,
        stands: Stands,
    },
    /// Shows the open video in the app's window, or in a window of its own.
    StandVideo(Stands),
    /// Tells where in the app's window there is room for the video.
    PlaceVideo(VideoPlace),
    /// The app itself wants the keys, and not the page of the video.
    LeaveVideoKeyboard,
    CloseVideo,
}

#[derive(Clone, Debug)]
pub struct View {
    pub queue: Arc<Queue>,
    pub now: Now,
}

/// A music video that is open instead of the song from the queue.
#[derive(Clone, Debug, PartialEq)]
pub struct Watched {
    pub song: Arc<Song>,
    pub stands: Stands,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Stands {
    #[default]
    Inside,
    OwnWindow,
}

/// What can be heard now. While a video is open, its state, length and ad stand here.
#[derive(Clone, Debug, PartialEq)]
pub struct Now {
    pub state: PlayState,
    pub watched: Option<Watched>,
    pub duration: Option<Duration>,
    pub cuts: Cuts,
    pub way: Option<WayId>,
    pub tried: Tried,
    pub ad: Option<Duration>,
    pub volume: Volume,
    pub is_muted: bool,
    pub tune: Tune,
    pub sleep: Option<Sleep>,
    pub can_undo_clear: bool,
    pub is_finding_similar: bool,
    pub device: Option<DeviceState>,
    pub devices: Vec<Device>,
}

/// How far the song or the open video is. A video belongs to no entry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Position {
    pub entry: Option<EntryId>,
    pub at: Duration,
    pub rate: f64,
}

impl Default for Position {
    fn default() -> Self {
        Self {
            entry: None,
            at: Duration::ZERO,
            rate: 1.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    CannotPlay { song: Arc<Song>, why: ResolveError },
    SavedSongDamaged(Arc<Song>),
    StoppedAfterFailures,
    NothingLeftToPlay,
    Offline,
    Untrusted,
    TooManySongs { retry_in: Duration },
    CannotKeepSongs,
    NothingSimilar(ResolveError),
    NewRules(u64),
    NeedsWebview,
    AsksConsent,
    NoConsent(Arc<Song>),
    CannotOpenVideo,
    VideoNeedsOwnWindow,
    VideoBroke,
    OpenLink(Url),
}

pub struct Parts<P> {
    pub provider: Arc<P>,
    pub engine: Engine,
    pub events: UnboundedReceiver<Event>,
    pub store: Store,
    pub songs: SongStore,
    pub settings: Settings,
    pub feed: Option<Arc<Feed>>,
    pub network: AskNetwork,
    pub parts_without_music: AskParts,
    pub listener: Arc<dyn Listener>,
    pub reporter: Arc<dyn Reporter>,
    pub start_helper: StartHelper,
    pub consent_title: String,
}

pub struct Player {
    inputs: UnboundedSender<Input>,
    view: watch::Receiver<View>,
    position: watch::Receiver<Position>,
    task: JoinHandle<()>,
}

pub(crate) enum Input {
    Command(Command),
    Found {
        load: LoadId,
        found: Found,
    },
    StaysAVideo(LoadId),
    Parts {
        load: LoadId,
        parts: Arc<[Part]>,
    },
    MoveOn(LoadId),
    Similar {
        number: u64,
        answer: Result<UpNext, ResolveError>,
    },
    NewRules(Rules),
    Quit,
}

pub(crate) struct Outputs {
    pub view: watch::Sender<View>,
    pub position: watch::Sender<Position>,
    pub messages: UnboundedSender<Message>,
}

impl Player {
    pub async fn start<P: StreamProvider>(
        parts: Parts<P>,
    ) -> Result<(Self, UnboundedReceiver<Message>), StoreError> {
        Self::start_at_pace(parts, Pace::default()).await
    }

    pub(crate) async fn start_at_pace<P: StreamProvider>(
        parts: Parts<P>,
        pace: Pace,
    ) -> Result<(Self, UnboundedReceiver<Message>), StoreError> {
        let record = parts.store.load_player().await?;
        let (inputs, arriving) = unbounded_channel();
        let (messages, told) = unbounded_channel();
        let queue = Arc::new(Queue::from_saved(record.queue));
        let place = Position {
            entry: queue.current().map(|entry| entry.id),
            at: record.position,
            rate: 1.0,
        };
        let now = Now {
            state: match place.entry {
                Some(_) => PlayState::Paused,
                None => PlayState::Idle,
            },
            watched: None,
            duration: None,
            cuts: Cuts::default(),
            way: None,
            tried: Tried::new(),
            ad: None,
            volume: record.volume,
            is_muted: record.is_muted,
            tune: record.tune,
            sleep: None,
            can_undo_clear: false,
            is_finding_similar: false,
            device: None,
            devices: Vec::new(),
        };
        let (view, seen_view) = watch::channel(View { queue, now });
        let (position, seen_position) = watch::channel(place);
        let outputs = Outputs {
            view,
            position,
            messages,
        };
        let core = Core::new(parts, pace, inputs.clone(), outputs);
        let player = Self {
            inputs,
            view: seen_view,
            position: seen_position,
            task: tokio::spawn(core.run(arriving)),
        };
        Ok((player, told))
    }

    pub fn send(&self, command: Command) {
        self.sender()(command);
    }

    pub fn sender(&self) -> impl Fn(Command) + use<> {
        let inputs = self.inputs.clone();
        move |command| {
            let _ = inputs.send(Input::Command(command));
        }
    }

    pub fn view(&self) -> watch::Receiver<View> {
        self.view.clone()
    }

    pub fn position(&self) -> watch::Receiver<Position> {
        self.position.clone()
    }

    pub async fn close(self) {
        let _ = self.inputs.send(Input::Quit);
        let _ = self.task.await;
    }
}
