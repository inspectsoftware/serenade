use std::{io, pin::Pin, sync::Arc, time::Duration};

use serenade_core::{
    VideoId,
    catalogue::Song,
    cuts::Part,
    provider::{
        Failed, Network, NetworkId, Purpose, QualityChoice, Resolved, StreamProvider, Want,
    },
    stream::{FileId, Playable, Stream, StreamSource, WayId},
};
use serenade_store::SongStore;
use tokio::{
    task::spawn_blocking,
    time::{sleep, timeout},
};

const LONGEST_LOOK_FOR_AN_ALBUM: Duration = Duration::from_secs(3);

pub type AskNetwork = Arc<dyn Fn() -> Network + Send + Sync>;

/// Asks which parts of a video are not music. No answer means that it can be asked later.
pub type AskParts = Arc<dyn Fn(VideoId) -> PartsAnswer + Send + Sync>;
pub type PartsAnswer = Pin<Box<dyn Future<Output = Option<Arc<[Part]>>> + Send>>;

pub struct Finder<P> {
    pub provider: Arc<P>,
    pub songs: SongStore,
    pub network: AskNetwork,
    pub parts: AskParts,
}

#[derive(Clone)]
pub struct Search {
    pub song: Arc<Song>,
    pub quality: QualityChoice,
    pub may_be_recorded: bool,
    pub skip: Vec<WayId>,
}

pub struct Found {
    pub song: Arc<Song>,
    pub outcome: Result<Resolved, Failed>,
    pub is_folder_full: bool,
}

impl<P: StreamProvider> Finder<P> {
    /// The sound of the same song from an album, if it has one that can be played.
    pub async fn find_on_an_album(&self, search: &Search) -> Option<Found> {
        let files = self.songs.find(&search.song.id);
        if files.iter().any(|file| file.is_saved()) {
            return None;
        }
        let look = self.provider.album_version(&search.song);
        let song = timeout(LONGEST_LOOK_FOR_AN_ALBUM, look)
            .await
            .ok()?
            .ok()??;
        let search = Search {
            song: Arc::new(song),
            ..search.clone()
        };
        let found = self.find(&search).await;
        found.outcome.is_ok().then_some(found)
    }

    pub async fn find(&self, search: &Search) -> Found {
        let song = search.song.clone();
        let ask = self.network.clone();
        let network = spawn_blocking(move || ask()).await.unwrap_or_default();
        let want = Want {
            quality: search.quality.on(&network),
            purpose: Purpose::Play,
            network: network.id,
            may_be_recorded: search.may_be_recorded,
        };
        let mut outcome = self.provider.resolve(&song, &want, &search.skip).await;
        let mut is_folder_full = false;
        if let Ok(resolved) = &mut outcome
            && let Playable::Stream(stream) = &mut resolved.playable
            && matches!(stream.source, StreamSource::File { .. })
        {
            match self.keep(&song, stream).await {
                Ok(file) => stream.keep_in = file,
                Err(error) => {
                    tracing::warn!(%error, "a song is not kept");
                    is_folder_full = true;
                }
            }
        }
        Found {
            song,
            outcome,
            is_folder_full,
        }
    }

    async fn keep(&self, song: &Arc<Song>, stream: &Stream) -> io::Result<Option<FileId>> {
        let (songs, song, stream) = (self.songs.clone(), song.clone(), stream.clone());
        spawn_blocking(move || songs.keep(&song, &stream)).await?
    }

    pub async fn parts_without_music(&self, video: &VideoId, retry_after: Duration) -> Arc<[Part]> {
        loop {
            if let Some(parts) = (self.parts)(video.clone()).await {
                return parts;
            }
            sleep(retry_after).await;
        }
    }
}

pub fn windows_network() -> Network {
    let current = serenade_win::current_network().unwrap_or_else(|error| {
        tracing::warn!(%error, "Windows does not describe its network");
        serenade_win::CurrentNetwork::default()
    });
    Network {
        id: NetworkId(current.id.unwrap_or_default()),
        is_metered: current.is_metered,
    }
}
