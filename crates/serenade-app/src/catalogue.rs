use std::{pin::Pin, sync::Arc, time::Duration};

use bytes::Bytes;
use serenade_core::{
    PlaylistId, VideoId,
    account::AccountId,
    catalogue::{Continuation, Cover, Found, Item, Page, PageLink, Song, Suggestions, UpNext},
};
use serenade_innertube::{Tube, TubeError, covers, request::catalogue::SearchFilter};
use serenade_net::NetError;
use serenade_services::Accounts;
use serenade_store::CoverStore;
use tokio::{runtime::Handle, task::JoinHandle};
use url::Url;

pub type Answer<T> = Pin<Box<dyn Future<Output = Result<T, Trouble>> + Send>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    Offline,
    SlowDown { retry_in: Option<Duration> },
    Changed(String),
    NotFound,
    NeedsAccount,
    WrongClock,
    NotDone,
    Refused(String),
    Other(String),
}

pub trait Catalogue: Send + Sync {
    fn page(&self, link: &PageLink) -> Answer<Page>;
    fn charts(&self, country: &str) -> Answer<Page>;
    fn more_of_page(&self, next: &Continuation) -> Answer<Page>;
    fn search(&self, text: &str, filter: Option<SearchFilter>) -> Answer<Found>;
    fn more_of_search(&self, next: &Continuation) -> Answer<Found>;
    fn more_from_youtube(&self, next: &Continuation) -> Answer<Found>;
    fn is_music(&self, video: &VideoId) -> Answer<bool>;
    fn suggestions(&self, text: &str) -> Answer<Suggestions>;
    fn songs(&self, song: Option<&VideoId>, list: &PlaylistId) -> Answer<UpNext>;
    fn more_songs(&self, next: &Continuation) -> Answer<UpNext>;
    fn channel(&self, address: &Url) -> Answer<PageLink>;
    fn cover(&self, cover: &Cover, pixels: u32) -> Answer<Bytes>;
}

pub struct Online {
    runtime: Handle,
    tube: Arc<Tube>,
    accounts: Accounts,
    covers: Arc<CoverStore>,
}

/// Tells the listening account's opinions and changes that came with an answer.
trait Lesson {
    fn teach(&self, accounts: &Accounts, account: Option<AccountId>);
}

struct Stopping<T>(JoinHandle<T>);

impl Online {
    pub fn new(
        runtime: Handle,
        tube: Arc<Tube>,
        accounts: Accounts,
        covers: Arc<CoverStore>,
    ) -> Self {
        Self {
            runtime,
            tube,
            accounts,
            covers,
        }
    }

    fn ask<T, F>(&self, question: impl FnOnce(Arc<Tube>) -> F) -> Answer<T>
    where
        T: Send + 'static,
        F: Future<Output = Result<T, TubeError>> + Send + 'static,
    {
        answer_on(&self.runtime, question(self.tube.clone()))
    }

    fn learn<T, F>(&self, question: impl FnOnce(Arc<Tube>) -> F) -> Answer<T>
    where
        T: Lesson + Send + 'static,
        F: Future<Output = Result<T, TubeError>> + Send + 'static,
    {
        let accounts = self.accounts.clone();
        let account = accounts.listening();
        let question = question(self.tube.clone());
        answer_on(&self.runtime, async move {
            let answer = question.await?;
            answer.teach(&accounts, account);
            Ok::<_, TubeError>(answer)
        })
    }
}

pub fn answer_on<T: Send + 'static>(
    runtime: &Handle,
    question: impl Future<Output = Result<T, impl Into<Trouble> + Send + 'static>> + Send + 'static,
) -> Answer<T> {
    let mut asked = Stopping(runtime.spawn(question));
    Box::pin(async move {
        match (&mut asked.0).await {
            Ok(answer) => answer.map_err(Into::into),
            Err(crash) => Err(Trouble::Other(crash.to_string())),
        }
    })
}

impl<T> Drop for Stopping<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Lesson for Page {
    fn teach(&self, accounts: &Accounts, account: Option<AccountId>) {
        accounts.learn(account, self);
    }
}

impl Lesson for Found {
    fn teach(&self, accounts: &Accounts, account: Option<AccountId>) {
        let items = self.shelves.iter().flat_map(|shelf| &shelf.items);
        accounts.learn_songs(account, items.filter_map(as_song));
    }
}

impl Lesson for UpNext {
    fn teach(&self, accounts: &Accounts, account: Option<AccountId>) {
        accounts.learn_songs(account, &self.songs);
    }
}

fn as_song(item: &Item) -> Option<&Song> {
    match item {
        Item::Song(song) => Some(song),
        _ => None,
    }
}

impl Catalogue for Online {
    fn page(&self, link: &PageLink) -> Answer<Page> {
        let link = link.clone();
        self.learn(|tube| async move { tube.page(&link).await })
    }

    fn charts(&self, country: &str) -> Answer<Page> {
        let country = country.to_owned();
        self.ask(|tube| async move { tube.charts(&country).await })
    }

    fn more_of_page(&self, next: &Continuation) -> Answer<Page> {
        let next = next.clone();
        self.learn(|tube| async move { tube.more_of_page(next).await })
    }

    fn search(&self, text: &str, filter: Option<SearchFilter>) -> Answer<Found> {
        let text = text.to_owned();
        self.learn(move |tube| async move { tube.search(&text, filter).await })
    }

    fn more_of_search(&self, next: &Continuation) -> Answer<Found> {
        let next = next.clone();
        self.learn(|tube| async move { tube.more_of_search(next).await })
    }

    fn more_from_youtube(&self, next: &Continuation) -> Answer<Found> {
        let next = next.clone();
        self.ask(|tube| async move { tube.more_from_youtube(next).await })
    }

    fn is_music(&self, video: &VideoId) -> Answer<bool> {
        let video = video.clone();
        self.ask(|tube| async move { tube.is_music(&video).await })
    }

    fn suggestions(&self, text: &str) -> Answer<Suggestions> {
        let text = text.to_owned();
        self.ask(|tube| async move { tube.suggestions(&text).await })
    }

    fn songs(&self, song: Option<&VideoId>, list: &PlaylistId) -> Answer<UpNext> {
        let (song, list) = (song.cloned(), list.clone());
        self.learn(|tube| async move { tube.up_next(song, list).await })
    }

    fn more_songs(&self, next: &Continuation) -> Answer<UpNext> {
        let next = next.clone();
        self.learn(|tube| async move { tube.more_up_next(next).await })
    }

    fn channel(&self, address: &Url) -> Answer<PageLink> {
        let address = address.clone();
        self.ask(|tube| async move { tube.channel(&address).await })
    }

    fn cover(&self, cover: &Cover, pixels: u32) -> Answer<Bytes> {
        let (cover, covers) = (cover.clone(), self.covers.clone());
        self.ask(
            move |tube| async move { Ok(covers::load(tube.net(), &covers, &cover, pixels).await?) },
        )
    }
}

impl From<TubeError> for Trouble {
    fn from(error: TubeError) -> Self {
        match error {
            TubeError::Net(NetError::Offline | NetError::TimedOut) => Self::Offline,
            TubeError::Net(NetError::Untrusted) => Self::WrongClock,
            TubeError::Net(NetError::RateLimited { retry_after }) => Self::SlowDown {
                retry_in: retry_after,
            },
            TubeError::Net(NetError::BudgetUsed { retry_in }) => Self::SlowDown {
                retry_in: Some(retry_in),
            },
            TubeError::Net(NetError::Status(404)) | TubeError::NotFound => Self::NotFound,
            TubeError::Net(NetError::Unreadable) => Self::Changed(NetError::Unreadable.to_string()),
            TubeError::Changed(what) => Self::Changed(what.to_owned()),
            TubeError::SignedOut | TubeError::Expired => Self::NeedsAccount,
            TubeError::NotDone => Self::NotDone,
            TubeError::Refused(why) => Self::Refused(why),
            other => Self::Other(other.to_string()),
        }
    }
}
