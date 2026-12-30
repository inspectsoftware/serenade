use std::sync::Arc;

use serenade_core::{
    Cookie, PlaylistId, VideoId,
    account::{AccountId, Opinion, Wish},
    brand,
    catalogue::Song,
    helper::{FromHelper, ToHelper},
    listen::Track,
};
use serenade_innertube::{Added, NewPlaylist, Pasted, PlaylistEdit, SolverState, Tube, TubeError};
use serenade_player::{Link, StartHelper};
use serenade_services::{AccountNews, Accounts, AccountsView, Scrobbler, SignInError};
use serenade_store::{CoverStore, Play, SavedVideo, Store, StoreError};
use tokio::{
    runtime::Handle,
    sync::{mpsc::UnboundedReceiver, watch},
};

use crate::{
    catalogue::{Answer, Trouble, answer_on},
    texts,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignInEnd {
    Done,
    Closed,
    Refused,
    NotAccepted,
    NoWebview,
}

/// Everything the window can ask of accounts, playlists and what this PC remembers.
pub trait Registry: Send + Sync {
    /// Opens Google's page in a window of its own, which closes when the answer is dropped.
    fn sign_in(&self) -> Answer<SignInEnd>;
    fn sign_in_with(&self, headers: &str) -> Answer<SignInEnd>;
    fn switch(&self, to: Option<AccountId>) -> Answer<()>;
    fn remove(&self, account: AccountId) -> Answer<()>;
    fn rate(&self, song: &Song, opinion: Opinion);
    fn wish(&self, wish: Wish);
    fn ask_opinion(&self, song: &VideoId);
    fn create_playlist(&self, new: NewPlaylist) -> Answer<PlaylistId>;
    fn delete_playlist(&self, list: &PlaylistId) -> Answer<()>;
    fn add_to_playlist(
        &self,
        list: &PlaylistId,
        songs: Vec<VideoId>,
        even_twice: bool,
    ) -> Answer<Added>;
    fn edit_playlist(&self, list: &PlaylistId, edits: Vec<PlaylistEdit>) -> Answer<()>;
    fn forget_play(&self, token: &str) -> Answer<()>;
    fn local_likes(&self) -> Answer<Vec<Song>>;
    fn local_plays(&self) -> Answer<Vec<Play>>;
    fn forget_local_play(&self, play: u64);
    fn forget_local_plays(&self);
    fn saved_from_youtube(&self) -> Answer<Vec<SavedVideo>>;
    fn save_from_youtube(&self, video: SavedVideo);
    fn forget_from_youtube(&self, video: &VideoId);
    fn be_private(&self, is_private: bool);
}

pub struct Reception {
    pub registry: Arc<dyn Registry>,
    pub accounts: watch::Receiver<AccountsView>,
    pub news: UnboundedReceiver<AccountNews>,
    pub solver: watch::Receiver<SolverState>,
}

pub struct OnlineRegistry {
    pub runtime: Handle,
    pub tube: Arc<Tube>,
    pub accounts: Accounts,
    pub scrobbler: Scrobbler,
    pub store: Store,
    pub covers: Arc<CoverStore>,
    pub start_helper: StartHelper,
}

impl OnlineRegistry {
    fn ask<T, F>(&self, question: impl FnOnce(Arc<Tube>) -> F) -> Answer<T>
    where
        T: Send + 'static,
        F: Future<Output = Result<T, TubeError>> + Send + 'static,
    {
        answer_on(&self.runtime, question(self.tube.clone()))
    }

    fn recall<T, F>(&self, question: impl FnOnce(Store) -> F) -> Answer<T>
    where
        T: Send + 'static,
        F: Future<Output = Result<T, StoreError>> + Send + 'static,
    {
        answer_on(&self.runtime, question(self.store.clone()))
    }
}

impl Registry for OnlineRegistry {
    fn sign_in(&self) -> Answer<SignInEnd> {
        let (start, accounts) = (self.start_helper.clone(), self.accounts.clone());
        let title = texts::sign_in_window(brand::NAME).to_string();
        answer_on(&self.runtime, async move {
            match cookies_of_window(&start, title).await? {
                Ok(cookies) => accept(accounts.add(cookies, 0).await),
                Err(end) => Ok(end),
            }
        })
    }

    fn sign_in_with(&self, headers: &str) -> Answer<SignInEnd> {
        let (pasted, accounts) = (Pasted::read(headers), self.accounts.clone());
        answer_on(&self.runtime, async move {
            let Some(Pasted { jar, auth_user }) = pasted else {
                return Ok(SignInEnd::NotAccepted);
            };
            accept(accounts.add(jar.cookies().to_vec(), auth_user).await)
        })
    }

    fn switch(&self, to: Option<AccountId>) -> Answer<()> {
        let accounts = self.accounts.clone();
        answer_on(&self.runtime, async move {
            accounts.switch(to).await;
            Ok::<_, Trouble>(())
        })
    }

    fn remove(&self, account: AccountId) -> Answer<()> {
        let accounts = self.accounts.clone();
        answer_on(&self.runtime, async move { accounts.remove(account).await })
    }

    fn rate(&self, song: &Song, opinion: Opinion) {
        let before = self.accounts.view().borrow().standing.opinion_of(song);
        self.accounts.rate(song, opinion);
        let is_liked = opinion == Opinion::Liked;
        if is_liked != (before == Opinion::Liked)
            && let Some(track) = Track::of(song, song.duration)
        {
            self.scrobbler.love(track, is_liked);
        }
    }

    fn wish(&self, wish: Wish) {
        self.accounts.wish(wish);
    }

    fn ask_opinion(&self, song: &VideoId) {
        let (accounts, song) = (self.accounts.clone(), song.clone());
        self.runtime.spawn(async move {
            if let Err(error) = accounts.ask_opinion(&song).await {
                tracing::debug!(%error, "the opinion on the playing song is not known");
            }
        });
    }

    fn create_playlist(&self, new: NewPlaylist) -> Answer<PlaylistId> {
        self.ask(|tube| async move { tube.create_playlist(&new).await })
    }

    fn delete_playlist(&self, list: &PlaylistId) -> Answer<()> {
        let list = list.clone();
        self.ask(|tube| async move { tube.delete_playlist(&list).await })
    }

    fn add_to_playlist(
        &self,
        list: &PlaylistId,
        songs: Vec<VideoId>,
        even_twice: bool,
    ) -> Answer<Added> {
        let list = list.clone();
        self.ask(move |tube| async move { tube.add_to_playlist(&list, &songs, even_twice).await })
    }

    fn edit_playlist(&self, list: &PlaylistId, edits: Vec<PlaylistEdit>) -> Answer<()> {
        let list = list.clone();
        self.ask(move |tube| async move { tube.edit_playlist(&list, &edits).await })
    }

    fn forget_play(&self, token: &str) -> Answer<()> {
        let token = token.to_owned();
        self.ask(|tube| async move { tube.forget_play(&token).await })
    }

    fn local_likes(&self) -> Answer<Vec<Song>> {
        self.recall(|store| async move { store.local_likes().await })
    }

    fn local_plays(&self) -> Answer<Vec<Play>> {
        self.recall(|store| async move { store.local_history().await })
    }

    fn forget_local_play(&self, play: u64) {
        self.store.forget_play(play);
    }

    fn forget_local_plays(&self) {
        self.store.forget_all_plays();
    }

    fn saved_from_youtube(&self) -> Answer<Vec<SavedVideo>> {
        self.recall(|store| async move { store.saved_from_youtube().await })
    }

    fn save_from_youtube(&self, video: SavedVideo) {
        self.store.save_from_youtube(video);
    }

    fn forget_from_youtube(&self, video: &VideoId) {
        self.store.forget_from_youtube(video);
    }

    fn be_private(&self, is_private: bool) {
        self.tube.be_private(is_private);
        self.store.be_private(is_private);
        self.covers.be_private(is_private);
        self.scrobbler.be_private(is_private);
        if !is_private {
            let accounts = self.accounts.clone();
            let forget = async move { accounts.forget_private_opinions().await };
            self.runtime.spawn(forget);
        }
    }
}

async fn cookies_of_window(
    start: &StartHelper,
    title: String,
) -> Result<Result<Vec<Cookie>, SignInEnd>, Trouble> {
    let Link {
        orders, mut news, ..
    } = start().map_err(|error| Trouble::Other(error.to_string()))?;
    let _ = orders.send(ToHelper::SignIn { title });
    while let Some(said) = news.recv().await {
        return Ok(match said {
            FromHelper::SignedIn { cookies } => Ok(cookies),
            FromHelper::SignInRefused => Err(SignInEnd::Refused),
            FromHelper::SignInClosed => Err(SignInEnd::Closed),
            FromHelper::MissingWebview => Err(SignInEnd::NoWebview),
            _ => continue,
        });
    }
    Err(Trouble::Other("the sign-in window ended by itself".into()))
}

fn accept(added: Result<(), SignInError>) -> Result<SignInEnd, Trouble> {
    match added {
        Ok(()) => Ok(SignInEnd::Done),
        Err(SignInError::NotSignedIn | SignInError::NoChannel) => Ok(SignInEnd::NotAccepted),
        Err(SignInError::Tube(TubeError::Expired | TubeError::SignedOut)) => {
            Ok(SignInEnd::NotAccepted)
        }
        Err(SignInError::Tube(error)) => Err(error.into()),
        Err(SignInError::Store(error)) => Err(error.into()),
    }
}

impl From<StoreError> for Trouble {
    fn from(error: StoreError) -> Self {
        Self::Other(error.to_string())
    }
}
