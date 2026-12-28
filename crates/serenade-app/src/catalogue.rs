use std::{pin::Pin, sync::Arc, time::Duration};

use bytes::Bytes;
use serenade_core::{
    PlaylistId, VideoId,
    catalogue::{Continuation, Cover, Found, Page, PageLink, Suggestions, UpNext},
};
use serenade_innertube::{Tube, TubeError, covers, request::catalogue::SearchFilter};
use serenade_net::NetError;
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
    Other(String),
}

pub trait Catalogue: Send + Sync {
    fn page(&self, link: &PageLink) -> Answer<Page>;
    fn charts(&self, country: &str) -> Answer<Page>;
    fn more_of_page(&self, next: &Continuation) -> Answer<Page>;
    fn search(&self, text: &str, filter: Option<SearchFilter>) -> Answer<Found>;
    fn more_of_search(&self, next: &Continuation) -> Answer<Found>;
    fn suggestions(&self, text: &str) -> Answer<Suggestions>;
    fn songs(&self, song: Option<&VideoId>, list: &PlaylistId) -> Answer<UpNext>;
    fn more_songs(&self, next: &Continuation) -> Answer<UpNext>;
    fn channel(&self, address: &Url) -> Answer<PageLink>;
    fn cover(&self, cover: &Cover, pixels: u32) -> Answer<Bytes>;
}

pub struct Online {
    runtime: Handle,
    tube: Arc<Tube>,
    covers: Arc<CoverStore>,
}

struct Stopping<T>(JoinHandle<T>);

impl Online {
    pub fn new(runtime: Handle, tube: Arc<Tube>, covers: CoverStore) -> Self {
        Self {
            runtime,
            tube,
            covers: Arc::new(covers),
        }
    }

    fn ask<T, F>(&self, question: impl FnOnce(Arc<Tube>) -> F) -> Answer<T>
    where
        T: Send + 'static,
        F: Future<Output = Result<T, TubeError>> + Send + 'static,
    {
        answer_on(&self.runtime, question(self.tube.clone()))
    }
}

pub fn answer_on<T: Send + 'static>(
    runtime: &Handle,
    question: impl Future<Output = Result<T, TubeError>> + Send + 'static,
) -> Answer<T> {
    let mut asked = Stopping(runtime.spawn(question));
    Box::pin(async move {
        match (&mut asked.0).await {
            Ok(answer) => Ok(answer?),
            Err(crash) => Err(Trouble::Other(crash.to_string())),
        }
    })
}

impl<T> Drop for Stopping<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Catalogue for Online {
    fn page(&self, link: &PageLink) -> Answer<Page> {
        let link = link.clone();
        self.ask(|tube| async move { tube.page(&link).await })
    }

    fn charts(&self, country: &str) -> Answer<Page> {
        let country = country.to_owned();
        self.ask(|tube| async move { tube.charts(&country).await })
    }

    fn more_of_page(&self, next: &Continuation) -> Answer<Page> {
        let next = next.clone();
        self.ask(|tube| async move { tube.more_of_page(next).await })
    }

    fn search(&self, text: &str, filter: Option<SearchFilter>) -> Answer<Found> {
        let text = text.to_owned();
        self.ask(move |tube| async move { tube.search(&text, filter).await })
    }

    fn more_of_search(&self, next: &Continuation) -> Answer<Found> {
        let next = next.clone();
        self.ask(|tube| async move { tube.more_of_search(next).await })
    }

    fn suggestions(&self, text: &str) -> Answer<Suggestions> {
        let text = text.to_owned();
        self.ask(|tube| async move { tube.suggestions(&text).await })
    }

    fn songs(&self, song: Option<&VideoId>, list: &PlaylistId) -> Answer<UpNext> {
        let (song, list) = (song.cloned(), list.clone());
        self.ask(|tube| async move { tube.up_next(song, list).await })
    }

    fn more_songs(&self, next: &Continuation) -> Answer<UpNext> {
        let next = next.clone();
        self.ask(|tube| async move { tube.more_up_next(next).await })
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
            TubeError::Net(NetError::RateLimited { retry_after }) => Self::SlowDown {
                retry_in: retry_after,
            },
            TubeError::Net(NetError::BudgetUsed { retry_in }) => Self::SlowDown {
                retry_in: Some(retry_in),
            },
            TubeError::Net(NetError::Status(404)) | TubeError::NotFound => Self::NotFound,
            TubeError::Net(NetError::Unreadable) => Self::Changed(NetError::Unreadable.to_string()),
            TubeError::Changed(what) => Self::Changed(what.to_owned()),
            TubeError::SignedOut => Self::NeedsAccount,
            other => Self::Other(other.to_string()),
        }
    }
}
