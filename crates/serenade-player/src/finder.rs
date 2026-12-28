use std::{io, sync::Arc};

use serenade_core::{
    catalogue::Song,
    provider::{
        Failed, Network, NetworkId, Purpose, QualityChoice, Resolved, StreamProvider, Want,
    },
    stream::{FileId, Playable, Stream, StreamSource, WayId},
};
use serenade_store::SongStore;
use tokio::task::spawn_blocking;

pub type AskNetwork = Arc<dyn Fn() -> Network + Send + Sync>;

pub struct Finder<P> {
    pub provider: Arc<P>,
    pub songs: SongStore,
    pub network: AskNetwork,
}

pub struct Found {
    pub outcome: Result<Resolved, Failed>,
    pub is_folder_full: bool,
}

impl<P: StreamProvider> Finder<P> {
    pub async fn find(
        &self,
        song: &Arc<Song>,
        quality: QualityChoice,
        may_be_recorded: bool,
        skip: &[WayId],
    ) -> Found {
        let ask = self.network.clone();
        let network = spawn_blocking(move || ask()).await.unwrap_or_default();
        let want = Want {
            quality: quality.on(&network),
            purpose: Purpose::Play,
            network: network.id,
            may_be_recorded,
        };
        let mut outcome = self.provider.resolve(song, &want, skip).await;
        let mut is_folder_full = false;
        if let Ok(resolved) = &mut outcome
            && let Playable::Stream(stream) = &mut resolved.playable
            && matches!(stream.source, StreamSource::File { .. })
        {
            match self.keep(song, stream).await {
                Ok(file) => stream.keep_in = file,
                Err(error) => {
                    tracing::warn!(%error, "a song is not kept");
                    is_folder_full = true;
                }
            }
        }
        Found {
            outcome,
            is_folder_full,
        }
    }

    async fn keep(&self, song: &Arc<Song>, stream: &Stream) -> io::Result<Option<FileId>> {
        let (songs, song, stream) = (self.songs.clone(), song.clone(), stream.clone());
        spawn_blocking(move || songs.keep(&song, &stream)).await?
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
