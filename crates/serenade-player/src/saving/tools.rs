use std::{collections::HashMap, future::pending, io, sync::Arc, time::Instant};

use serenade_audio::{CannotDownload, Downloads, PlayState};
use serenade_core::{
    SecretUrl, VideoId,
    catalogue::{Listing, Song},
    provider::{Network, Purpose, Quality, ResolveError, StreamProvider, Want},
    settings::Settings,
    stream::{Playable, Stream, StreamSource, Why},
};
use serenade_store::{Pin, SongFile, SongStore, Store};
use tokio::{sync::watch, task::spawn_blocking, time::timeout};

use super::{SaverParts, SavingPace, SavingView, Shelves, ToPlayer};
use crate::{Command, View, finder::AskNetwork};

pub struct Tools<P, S> {
    provider: Arc<P>,
    pub shelves: Arc<S>,
    downloads: Downloads,
    pub store: Store,
    pub songs: SongStore,
    network: AskNetwork,
    player: ToPlayer,
    pub pace: SavingPace,
    pub view: watch::Sender<SavingView>,
}

pub struct How {
    pub quality: Quality,
    pub on_metered: bool,
}

pub struct Attempt {
    pub song: Arc<Song>,
    pub pins: Vec<Pin>,
    pub asked_at: Option<Instant>,
    pub outcome: Result<(), CannotSave>,
}

#[derive(Debug, thiserror::Error)]
pub enum CannotSave {
    #[error(transparent)]
    Resolve(#[from] ResolveError),
    #[error("the network is metered")]
    Metered,
    #[error("no connection")]
    Line,
    #[error("the stream ended early: {0:?}")]
    Stream(Why),
    #[error("the song cannot be written: {0}")]
    Disk(#[from] io::Error),
}

impl From<&Settings> for How {
    fn from(settings: &Settings) -> Self {
        Self {
            quality: settings.save_quality,
            on_metered: settings.save_on_metered,
        }
    }
}

impl<P: StreamProvider, S: Shelves> Tools<P, S> {
    pub fn new(
        parts: SaverParts<P, S>,
        player: ToPlayer,
        pace: SavingPace,
        view: watch::Sender<SavingView>,
    ) -> Self {
        Self {
            provider: parts.provider,
            shelves: parts.shelves,
            downloads: parts.downloads,
            store: parts.store,
            songs: parts.songs,
            network: parts.network,
            player,
            pace,
            view,
        }
    }

    pub async fn list(&self, pin: &Pin) -> Result<Listing, ResolveError> {
        let page = pin.page();
        let page = page.ok_or_else(|| ResolveError::Changed("a saved list has no page".into()))?;
        let mut listing = self.shelves.listing(&page).await?;
        let is_same_account = pin.account.is_none() || pin.account == self.shelves.channel();
        listing.hidden = listing.hidden.filter(|_| is_same_account);
        if let Some(cover) = &listing.about.cover {
            self.shelves.keep_cover(cover).await;
        }
        Ok(listing)
    }

    pub async fn save(&self, song: Arc<Song>, pins: Vec<Pin>, how: How) -> Attempt {
        let mut asked_at = None;
        let outcome = self.try_to_save(&song, &pins, &how, &mut asked_at);
        let outcome = outcome.await;
        Attempt {
            song,
            pins,
            asked_at,
            outcome,
        }
    }

    async fn try_to_save(
        &self,
        song: &Arc<Song>,
        pins: &[Pin],
        how: &How,
        asked_at: &mut Option<Instant>,
    ) -> Result<(), CannotSave> {
        let network = self.network(how).await?;
        self.until_player_is_served().await;
        let want = Want {
            quality: how.quality,
            purpose: Purpose::Save,
            network: network.id,
            may_be_recorded: false,
        };
        *asked_at = Some(Instant::now());
        let found = self.provider.resolve(song, &want, &[]).await;
        let found = found.map_err(|failed| {
            self.look_for_fixes(failed.ask_feed);
            failed.error
        })?;
        let Playable::Stream(stream) = found.playable else {
            return Err(ResolveError::NotYet.into());
        };
        if matches!(stream.source, StreamSource::Stored(_)) {
            *asked_at = None;
        }
        let file = self.open_file(song, &stream, pins.to_vec()).await?;
        let file = file.ok_or(ResolveError::NotYet)?;
        if let StreamSource::File { url, .. } = &stream.source {
            while file.missing_slot().is_some() {
                self.show_part(&song.id, &file);
                self.network(how).await?;
                let part = self.next_part(url, &file).await;
                part.map_err(|error| self.explain(error, &song.id, &stream))?;
            }
        }
        self.release_worse_ones(file).await?;
        if let Some(cover) = &song.cover {
            self.shelves.keep_cover(cover).await;
        }
        Ok(())
    }

    async fn network(&self, how: &How) -> Result<Network, CannotSave> {
        let ask = self.network.clone();
        let network = spawn_blocking(move || ask()).await.unwrap_or_default();
        if network.is_metered && !how.on_metered {
            return Err(CannotSave::Metered);
        }
        Ok(network)
    }

    async fn open_file(
        &self,
        song: &Arc<Song>,
        stream: &Stream,
        pins: Vec<Pin>,
    ) -> io::Result<Option<SongFile>> {
        let (songs, song, stream) = (self.songs.clone(), song.clone(), stream.clone());
        spawn_blocking(move || songs.save(&song, &stream, pins)).await?
    }

    async fn next_part(&self, url: &SecretUrl, file: &SongFile) -> Result<(), CannotDownload> {
        let may_be_stopped = self.until_player_is_served().await;
        let part = self.downloads.next_part(url, file);
        tokio::select! {
            done = part => done,
            () = self.until_player_loads(), if may_be_stopped => Ok(()),
        }
    }

    async fn until_player_is_served(&self) -> bool {
        let mut view = self.player.view.clone();
        let served = view.wait_for(|view| !is_loading(view));
        timeout(self.pace.longest_for_player, served).await.is_ok()
    }

    async fn until_player_loads(&self) {
        let mut view = self.player.view.clone();
        if view.wait_for(is_loading).await.is_err() {
            pending::<()>().await;
        }
    }

    fn explain(&self, error: CannotDownload, song: &VideoId, stream: &Stream) -> CannotSave {
        match error {
            CannotDownload::Line => CannotSave::Line,
            CannotDownload::Disk(error) => CannotSave::Disk(error),
            CannotDownload::Stream(why) => {
                let is_old = stream.expires_at.is_some_and(|at| at <= Instant::now());
                let why = if is_old { Why::Expired } else { why };
                let advice = self.provider.report(song, &stream.way, why);
                self.look_for_fixes(advice.ask_feed);
                CannotSave::Stream(why)
            }
        }
    }

    fn look_for_fixes(&self, is_needed: bool) {
        if is_needed {
            (self.player.tell)(Command::LookForFixes);
        }
    }

    fn show_part(&self, song: &VideoId, file: &SongFile) {
        let part = (song.clone(), file.part_here());
        self.view.send_modify(|view| view.loading = Some(part));
    }

    async fn release_worse_ones(&self, best: SongFile) -> io::Result<()> {
        let songs = self.songs.clone();
        let release = move || {
            let files = songs.find(&best.about().song.id).into_iter();
            files
                .filter(|file| *file != best && file.is_saved())
                .try_for_each(|file| songs.release(file))
        };
        spawn_blocking(release).await?
    }

    pub async fn tidy(&self, pins: HashMap<VideoId, Vec<Pin>>) {
        let songs = self.songs.clone();
        let tidy = move || {
            for file in songs.saved() {
                let needed = pins.get(&file.about().song.id);
                let done = match needed {
                    Some(needed) => file.save_for(needed.clone()),
                    None => songs.release(file),
                };
                if let Err(error) = done {
                    tracing::warn!(%error, "a saved song was not brought up to date");
                }
            }
        };
        let _ = spawn_blocking(tidy).await;
    }
}

fn is_loading(view: &View) -> bool {
    matches!(view.now.state, PlayState::Loading | PlayState::Reconnecting)
}
