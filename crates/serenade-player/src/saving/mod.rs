mod ledger;
mod online;
#[cfg(test)]
mod tests;
mod tools;
mod work;

use std::{collections::HashMap, sync::Arc, time::Duration};

use serenade_audio::Downloads;
use serenade_core::{
    PlaylistId, VideoId,
    catalogue::{Collection, Cover, Listing, PageLink, Song},
    provider::{Reason, ResolveError, StreamProvider},
    settings::Settings,
};
use serenade_store::{Pin, SavedList, SongStore, Store};
use tokio::{
    sync::{
        mpsc::{UnboundedSender, unbounded_channel},
        watch,
    },
    task::JoinHandle,
};

pub use self::online::OnlineShelves;
use self::{tools::Tools, work::Work};
use crate::{Command, Player, View, finder::AskNetwork};

/// Keeps songs on this PC for listening without internet, slowly enough that YouTube goes
/// on answering while other songs are played.
pub struct Saver {
    orders: UnboundedSender<Order>,
    view: watch::Receiver<SavingView>,
    task: JoinHandle<()>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    SaveSong(Arc<Song>),
    SaveList(Collection),
    Remove(Vec<Pin>),
    TryAgain,
    /// The listener has just changed this playlist.
    LookAgain(PlaylistId),
    UseSettings(Settings),
    /// Another account listens now, or the same one signed in again.
    ChangeListener,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SavingView {
    pub lists: Arc<Vec<SavedList>>,
    pub marks: Arc<HashMap<VideoId, SongMark>>,
    pub loading: Option<(VideoId, f32)>,
    pub left: usize,
    pub time_left: Duration,
    /// Why nothing is saved at the moment, although something is left.
    pub pause: Option<Pause>,
    pub bytes: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SongMark {
    Waiting,
    Here,
    Missing(Reason),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pause {
    Offline,
    Metered,
    SlowDown,
    /// The best quality needs the solver or a new sign-in.
    BestQuality,
    DiskFull,
    Trouble,
}

/// What a saver needs from YouTube besides the songs.
pub trait Shelves: Send + Sync + 'static {
    /// The channel that listens, if its sign-in works.
    fn channel(&self) -> Option<String>;

    fn listing(
        &self,
        page: &PageLink,
    ) -> impl Future<Output = Result<Listing, ResolveError>> + Send;

    fn keep_cover(&self, cover: &Cover) -> impl Future<Output = ()> + Send;

    fn keep_only_covers(&self, needed: Vec<Cover>) -> impl Future<Output = ()> + Send;
}

pub struct SaverParts<P, S> {
    pub provider: Arc<P>,
    pub shelves: Arc<S>,
    pub downloads: Downloads,
    pub store: Store,
    pub songs: SongStore,
    pub settings: Settings,
    pub network: AskNetwork,
}

struct ToPlayer {
    view: watch::Receiver<View>,
    tell: Box<dyn Fn(Command) + Send + Sync>,
}

#[derive(Clone, Copy)]
struct SavingPace {
    between_songs: Duration,
    offline: Duration,
    metered: Duration,
    not_ready: Duration,
    disk_full: Duration,
    slow_down: Duration,
    trouble: Duration,
    idle: Duration,
    longest_for_player: Duration,
}

impl Default for SavingPace {
    fn default() -> Self {
        Self {
            between_songs: Duration::from_secs(20),
            offline: Duration::from_secs(30),
            metered: Duration::from_secs(30),
            not_ready: Duration::from_mins(1),
            disk_full: Duration::from_mins(5),
            slow_down: Duration::from_mins(15),
            trouble: Duration::from_mins(15),
            idle: Duration::from_mins(10),
            longest_for_player: Duration::from_secs(30),
        }
    }
}

impl SavingView {
    pub fn list(&self, pin: &Pin) -> Option<&SavedList> {
        let mut lists = self.lists.iter();
        lists.find(|list| list.pin.is_about_the_same(pin))
    }

    pub fn mark(&self, song: &VideoId) -> Option<SongMark> {
        self.marks.get(song).copied()
    }
}

impl Saver {
    pub async fn start<P: StreamProvider, S: Shelves>(
        parts: SaverParts<P, S>,
        player: &Player,
    ) -> Self {
        let to_player = ToPlayer {
            view: player.view(),
            tell: Box::new(player.sender()),
        };
        Self::start_at_pace(parts, to_player, SavingPace::default()).await
    }

    async fn start_at_pace<P: StreamProvider, S: Shelves>(
        parts: SaverParts<P, S>,
        player: ToPlayer,
        pace: SavingPace,
    ) -> Self {
        let (orders, arriving) = unbounded_channel();
        let (view, seen) = watch::channel(SavingView::default());
        let settings = parts.settings.clone();
        let work = Work::begin(Tools::new(parts, player, pace, view), settings).await;
        Self {
            orders,
            view: seen,
            task: tokio::spawn(work.run(arriving)),
        }
    }

    pub fn send(&self, order: Order) {
        self.sender()(order);
    }

    pub fn sender(&self) -> impl Fn(Order) + use<> {
        let orders = self.orders.clone();
        move |order| {
            let _ = orders.send(order);
        }
    }

    pub fn view(&self) -> watch::Receiver<SavingView> {
        self.view.clone()
    }

    pub async fn close(self) {
        self.task.abort();
        let _ = self.task.await;
    }
}
