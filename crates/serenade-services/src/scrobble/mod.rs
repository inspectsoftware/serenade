mod courier;
mod last_fm;
mod listenbrainz;
mod website;

use std::{
    collections::BTreeMap,
    mem,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serenade_core::listen::{ListenService, Report, Track};
use serenade_net::{Net, NetError};
use serenade_store::{Secrets, Store, StoreError};
use tokio::{
    runtime::Handle,
    sync::{Notify, watch},
    task::AbortHandle,
    time::sleep,
};
use url::Url;

pub use self::last_fm::LastFmKeys;
use self::{
    last_fm::{AskError, LastFm, Request},
    listenbrainz::ListenBrainz,
    website::{Refusal, Website},
};
use crate::steady::steadily;

#[derive(Clone, Copy, Debug)]
pub struct Pace {
    /// How long it waits after each failure in a row.
    pub waits: [Duration; 3],
    pub between_asks: Duration,
    pub longest_ask: Duration,
}

/// Tells Last.fm and ListenBrainz what was heard and loved. What cannot be sent waits.
#[derive(Clone)]
pub struct Scrobbler(Arc<Office>);

struct Office {
    work: Handle,
    net: Net,
    store: Store,
    secrets: Secrets,
    pace: Pace,
    last_fm: Option<Arc<LastFm>>,
    listenbrainz: Arc<ListenBrainz>,
    is_private: AtomicBool,
    desk: Mutex<Desk>,
    view: watch::Sender<ListenAccounts>,
    bells: BTreeMap<ListenService, Arc<Notify>>,
}

#[derive(Default)]
struct Desk {
    logins: BTreeMap<ListenService, Login>,
    asking: Option<AbortHandle>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Login {
    name: String,
    key: String,
    #[serde(skip)]
    is_over: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListenAccounts {
    pub offers_last_fm: bool,
    pub waits_for_browser: bool,
    pub known: BTreeMap<ListenService, ListenAccount>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListenAccount {
    pub name: String,
    /// The website does not accept the sign-in any more. What is heard waits.
    pub is_over: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum JoinError {
    #[error("the website does not know this sign-in")]
    NotAccepted,
    #[error("the website did not answer: {0}")]
    Net(#[from] NetError),
    #[error("the sign-in cannot be kept: {0}")]
    Store(#[from] StoreError),
}

impl Default for Pace {
    fn default() -> Self {
        Self {
            waits: [
                Duration::from_secs(30),
                Duration::from_mins(2),
                Duration::from_mins(10),
            ],
            between_asks: Duration::from_secs(3),
            longest_ask: Duration::from_mins(15),
        }
    }
}

impl Scrobbler {
    /// Has to be called inside the runtime that sends the reports.
    pub fn open(
        net: Net,
        store: Store,
        secrets: Secrets,
        keys: Option<LastFmKeys>,
        pace: Pace,
    ) -> Self {
        let last_fm = keys.map(|keys| Arc::new(LastFm::new(net.clone(), keys)));
        let listenbrainz = Arc::new(ListenBrainz::new(net.clone()));
        let bells = ListenService::ALL.map(|service| (service, Arc::default()));
        let mut logins = BTreeMap::new();
        for service in ListenService::ALL {
            match read_login(&secrets, service) {
                Ok(Some(login)) => drop(logins.insert(service, login)),
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(service = service.key(), %error, "a sign-in cannot be read");
                }
            }
        }
        let office = Arc::new(Office {
            work: Handle::current(),
            net,
            store,
            secrets,
            pace,
            last_fm,
            listenbrainz,
            is_private: AtomicBool::new(false),
            desk: Mutex::new(Desk {
                logins,
                asking: None,
            }),
            view: watch::Sender::default(),
            bells: BTreeMap::from(bells),
        });
        office.publish();
        if let Some(last_fm) = &office.last_fm {
            office.employ(last_fm.clone());
        }
        office.employ(office.listenbrainz.clone());
        Self(office)
    }

    pub fn view(&self) -> watch::Receiver<ListenAccounts> {
        self.0.view.subscribe()
    }

    /// In private mode nothing is sent and nothing starts to wait.
    pub fn be_private(&self, is_private: bool) {
        self.0.is_private.store(is_private, Ordering::Release);
        if !is_private {
            self.0.bells.values().for_each(|bell| bell.notify_one());
        }
    }

    pub fn tell_playing(&self, track: Track) {
        let office = &self.0;
        if let Some(last_fm) = &office.last_fm {
            office.tell_playing(last_fm.clone(), track.clone());
        }
        office.tell_playing(office.listenbrainz.clone(), track);
    }

    pub fn add_listen(&self, track: Track, since: Instant) {
        let started = self.0.net.now() - since.elapsed();
        let started = started.duration_since(UNIX_EPOCH).unwrap_or_default();
        self.0.report(&Report::Listen {
            track,
            started_at: started.as_secs(),
        });
    }

    pub fn love(&self, track: Track, is_loved: bool) {
        self.0.report(&Report::Love { track, is_loved });
    }

    /// The page on which the listener allows this app to report to Last.fm. It is asked for
    /// the answer until there is one.
    pub async fn join_last_fm(&self) -> Result<Url, JoinError> {
        let last_fm = self.0.last_fm.clone().ok_or(JoinError::NotAccepted)?;
        let request = last_fm.ask_permission().await?;
        let page = request.page.clone();
        let asking = self.0.work.spawn(await_permission(
            Arc::downgrade(&self.0),
            last_fm,
            request,
            self.0.pace,
        ));
        self.0.wait_for_browser(Some(asking.abort_handle()));
        Ok(page)
    }

    pub fn stop_joining(&self) {
        self.0.wait_for_browser(None);
    }

    pub async fn join_listenbrainz(&self, token: &str) -> Result<(), JoinError> {
        let token = token.trim();
        let is_plain = !token.is_empty() && token.chars().all(|letter| letter.is_ascii_graphic());
        if !is_plain {
            return Err(JoinError::NotAccepted);
        }
        let name = self.0.listenbrainz.owner(token).await?;
        let login = Login {
            name: name.ok_or(JoinError::NotAccepted)?,
            key: token.to_owned(),
            is_over: false,
        };
        Ok(self.0.keep(ListenService::ListenBrainz, login)?)
    }

    /// Forgets the sign-in and what waits for it.
    pub fn leave(&self, service: ListenService) {
        let removed = self.0.secrets.remove(service.key());
        if let Err(error) = removed {
            tracing::warn!(service = service.key(), %error, "a sign-in was not removed");
        }
        self.0.store.forget_reports(service);
        self.0.desk().logins.remove(&service);
        self.0.publish();
    }
}

impl Office {
    fn employ<W: Website>(self: &Arc<Self>, website: Arc<W>) {
        let bell = self.bells[&W::SERVICE].clone();
        let office = Arc::downgrade(self);
        self.work.spawn(async move {
            let courier = || courier::deliver(office.clone(), website.clone(), bell.clone());
            steadily("listens", courier).await;
        });
    }

    fn tell_playing<W: Website>(self: &Arc<Self>, website: Arc<W>, track: Track) {
        let Some(key) = self.usable_key(W::SERVICE) else {
            return;
        };
        let office = Arc::downgrade(self);
        self.work.spawn(async move {
            let answer = website.tell_playing(&key, &track).await;
            if let (Err(Refusal::Ended), Some(office)) = (answer, office.upgrade()) {
                office.end(W::SERVICE);
            }
        });
    }

    fn report(&self, report: &Report) {
        if self.is_private.load(Ordering::Acquire) {
            return;
        }
        let services: Vec<_> = self.desk().logins.keys().copied().collect();
        for service in services {
            self.store.add_report(service, report);
            self.bells[&service].notify_one();
        }
    }

    fn usable_key(&self, service: ListenService) -> Option<String> {
        if self.is_private.load(Ordering::Acquire) {
            return None;
        }
        let desk = self.desk();
        let login = desk.logins.get(&service).filter(|login| !login.is_over)?;
        Some(login.key.clone())
    }

    fn end(&self, service: ListenService) {
        if let Some(login) = self.desk().logins.get_mut(&service) {
            login.is_over = true;
        }
        self.publish();
    }

    fn keep(&self, service: ListenService, login: Login) -> Result<(), StoreError> {
        let text = serde_json::to_vec(&login).unwrap_or_default();
        self.secrets.write(service.key(), &text)?;
        let name = login.name.clone();
        let before = self.desk().logins.insert(service, login);
        if before.is_some_and(|before| before.name != name) {
            self.store.forget_reports(service);
        }
        self.publish();
        self.bells[&service].notify_one();
        Ok(())
    }

    fn wait_for_browser(&self, asking: Option<AbortHandle>) {
        if let Some(before) = mem::replace(&mut self.desk().asking, asking) {
            before.abort();
        }
        self.publish();
    }

    fn publish(&self) {
        let desk = self.desk();
        let known = desk.logins.iter().map(|(service, login)| {
            let account = ListenAccount {
                name: login.name.clone(),
                is_over: login.is_over,
            };
            (*service, account)
        });
        let view = ListenAccounts {
            offers_last_fm: self.last_fm.is_some(),
            waits_for_browser: desk.asking.is_some(),
            known: known.collect(),
        };
        self.view.send_if_modified(|shown| {
            let is_new = *shown != view;
            *shown = view;
            is_new
        });
    }

    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Office {
    fn drop(&mut self) {
        if let Some(asking) = self.desk().asking.take() {
            asking.abort();
        }
        self.bells.values().for_each(|bell| bell.notify_one());
    }
}

async fn await_permission(
    office: Weak<Office>,
    last_fm: Arc<LastFm>,
    request: Request,
    pace: Pace,
) {
    let until = Instant::now() + pace.longest_ask;
    let mut session = None;
    while session.is_none() && Instant::now() < until {
        sleep(pace.between_asks).await;
        session = match last_fm.session(&request).await {
            Ok(session) => session,
            Err(AskError::Net(_)) => None,
            Err(error) => {
                tracing::warn!(%error, "Last.fm does not sign in");
                break;
            }
        };
    }
    let Some(office) = office.upgrade() else {
        return;
    };
    if let Some(session) = session {
        let login = Login {
            name: session.name,
            key: session.key,
            is_over: false,
        };
        if let Err(error) = office.keep(ListenService::LastFm, login) {
            tracing::warn!(%error, "the sign-in to Last.fm is not kept");
        }
    }
    office.desk().asking = None;
    office.publish();
}

fn read_login(secrets: &Secrets, service: ListenService) -> Result<Option<Login>, StoreError> {
    let login = secrets.read(service.key())?;
    Ok(login.and_then(|login| serde_json::from_slice(&login).ok()))
}

impl From<AskError> for JoinError {
    fn from(error: AskError) -> Self {
        match error {
            AskError::Net(error) => Self::Net(error),
            AskError::Refused(number) => {
                tracing::warn!(number, "Last.fm refuses this app");
                Self::NotAccepted
            }
        }
    }
}
