mod outbox;
mod standing;
mod upkeep;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use serenade_core::{
    Cookie, VideoId,
    account::{AccountId, Channel, LoginId, Opinion, Tier, Wish},
    catalogue::{Page, Song},
};
use serenade_innertube::{CookieJar, Loan, Login, Session, SolverKeeper, Tube, TubeError, history};
use serenade_store::{AccountRecord, Secrets, Store, StoreError};
use tokio::{
    sync::{
        Notify,
        mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
        watch,
    },
    task::AbortHandle,
};

pub use self::standing::Standing;

/// Everyone who has signed in on this computer, and the one who listens.
#[derive(Clone)]
pub struct Accounts(Arc<Office>);

struct Office {
    tube: Arc<Tube>,
    store: Store,
    secrets: Secrets,
    solver: Arc<SolverKeeper>,
    desk: Mutex<Desk>,
    view: watch::Sender<AccountsView>,
    news: UnboundedSender<AccountNews>,
    has_wishes: Notify,
}

#[derive(Default)]
struct Desk {
    records: Vec<AccountRecord>,
    active: Option<AccountId>,
    logins: HashMap<LoginId, Minded>,
    standing: Arc<Standing>,
}

struct Minded {
    login: Arc<Login>,
    _minder: Minder,
}

struct Minder(AbortHandle);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AccountsView {
    pub accounts: Vec<Account>,
    pub active: Option<AccountId>,
    pub standing: Arc<Standing>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub id: AccountId,
    pub login: LoginId,
    pub channel: Channel,
    pub tier: Tier,
    pub is_over: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AccountNews {
    SignInEnded(Account),
    NotDone(Wish),
}

#[derive(Debug, thiserror::Error)]
pub enum SignInError {
    #[error("these are not the cookies of a sign-in")]
    NotSignedIn,
    #[error("this sign-in has no channel")]
    NoChannel,
    #[error(transparent)]
    Tube(#[from] TubeError),
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl AccountsView {
    pub fn active(&self) -> Option<&Account> {
        let active = self.active?;
        self.accounts.iter().find(|account| account.id == active)
    }

    /// The listening account, unless it has to sign in again.
    pub fn signed_in(&self) -> Option<&Account> {
        self.active().filter(|account| !account.is_over)
    }

    fn needs_solver(&self) -> bool {
        self.signed_in()
            .is_some_and(|account| account.tier == Tier::Premium)
    }
}

impl Accounts {
    /// Opens every sign-in and keeps them alive on this runtime. A sign-in whose cookies are
    /// gone or cannot be read any more has ended.
    pub async fn open(
        tube: Arc<Tube>,
        store: Store,
        secrets: Secrets,
        solver: Arc<SolverKeeper>,
    ) -> Result<(Self, UnboundedReceiver<AccountNews>), StoreError> {
        let kept = store.accounts().await?;
        let (news, told) = unbounded_channel();
        let accounts = Self(Arc::new(Office {
            tube,
            store,
            secrets,
            solver,
            desk: Mutex::default(),
            view: watch::Sender::default(),
            news,
            has_wishes: Notify::new(),
        }));
        for record in &kept.accounts {
            if !accounts.desk().logins.contains_key(&record.login) {
                let jar = accounts.read_jar(record.login);
                accounts.start_minding(record.login, Login::new(jar), record.renewal_age);
            }
        }
        accounts.desk().records = kept.accounts;
        accounts.switch(kept.active).await;
        accounts.start_upkeep();
        Ok((accounts, told))
    }

    pub fn view(&self) -> watch::Receiver<AccountsView> {
        self.0.view.subscribe()
    }

    /// The account that listens now, if YouTube still knows it.
    pub fn listening(&self) -> Option<AccountId> {
        self.0.view.borrow().signed_in().map(|account| account.id)
    }

    pub fn listening_channel(&self) -> Option<String> {
        let view = self.0.view.borrow();
        view.signed_in().map(|account| account.channel.key.clone())
    }

    /// Takes the cookies of a new sign-in. If one of its channels is known, the old sign-in
    /// goes on with them; otherwise its channels are added. The chosen channel listens then.
    pub async fn add(&self, cookies: Vec<Cookie>, auth_user: u32) -> Result<(), SignInError> {
        let fresh = Login::new(CookieJar::new(cookies));
        if fresh.is_over() {
            return Err(SignInError::NotSignedIn);
        }
        let session = Session::new(fresh.clone()).as_channel(auth_user, None);
        let channels = self.0.tube.channels(&session).await?;
        let chosen = channels.iter().find(|channel| channel.is_selected);
        let chosen = chosen.or(channels.first()).ok_or(SignInError::NoChannel)?;
        let key = chosen.key.clone();
        let is_listed = |record: &&AccountRecord| {
            let mut keys = channels.iter().map(|channel| &channel.key);
            keys.any(|key| *key == record.channel.key)
        };
        let known = self
            .desk()
            .records
            .iter()
            .find(is_listed)
            .map(|it| it.login);
        let id = self.0.store.keep_login(known, channels).await?;
        let open = known.and_then(|id| self.login(id));
        match &open {
            Some(login) => login.replace(CookieJar::clone(&fresh.jar())),
            None => self.start_minding(id, fresh, Duration::ZERO),
        }
        self.keep_jar(id);
        let records = self.0.store.accounts().await?.accounts;
        let active = records
            .iter()
            .find(|record| record.login == id && record.channel.key == key)
            .map(|record| record.id);
        self.desk().records = records;
        self.switch(active).await;
        self.0.store.try_wishes_now();
        self.0.has_wishes.notify_one();
        self.0.tube.doubt_tier();
        Ok(())
    }

    /// Lets another account listen, or nobody.
    pub async fn switch(&self, to: Option<AccountId>) {
        let to = to.filter(|to| self.desk().records.iter().any(|record| record.id == *to));
        let standing = self.load_standing(to).await.unwrap_or_else(|error| {
            tracing::warn!(%error, "the opinions of an account are not known");
            Standing::default()
        });
        let session = to.and_then(|account| self.session_of(account));
        {
            let mut desk = self.desk();
            desk.active = to;
            desk.standing = Arc::new(standing);
        }
        self.0.tube.use_session(session);
        self.0.store.use_account(to);
        self.publish();
    }

    pub async fn remove(&self, account: AccountId) -> Result<(), StoreError> {
        let is_active = self.desk().active == Some(account);
        if is_active {
            self.switch(None).await;
        }
        self.0.store.remove_account(account).await?;
        let ended: Vec<LoginId> = {
            let mut desk = self.desk();
            desk.records.retain(|record| record.id != account);
            let used: Vec<_> = desk.records.iter().map(|record| record.login).collect();
            let ended = desk.logins.keys().filter(|id| !used.contains(id));
            ended.copied().collect()
        };
        for login in ended {
            self.desk().logins.remove(&login);
            self.0.secrets.remove(&jar_name(login))?;
        }
        self.publish();
        Ok(())
    }

    pub fn rate(&self, song: &Song, opinion: Opinion) {
        if self.desk().active.is_some() {
            self.wish(Wish::Opinion {
                song: song.id.clone(),
                opinion,
            });
        } else {
            self.0.store.like_locally(song, opinion == Opinion::Liked);
            self.change_standing(|standing| standing.set_opinion(&song.id, opinion));
        }
    }

    pub fn wish(&self, wish: Wish) {
        let Some(account) = self.desk().active else {
            return;
        };
        self.0.store.add_wish(account, &wish);
        self.change_standing(|standing| standing.want(wish));
        self.0.has_wishes.notify_one();
    }

    /// Reads the opinions again after private mode, whose end takes some of them with it.
    pub async fn forget_private_opinions(&self) {
        let account = self.desk().active;
        match self.load_standing(account).await {
            Ok(standing) if self.desk().active == account => {
                self.change_standing(|known| *known = standing);
            }
            Ok(_) => {}
            Err(error) => tracing::warn!(%error, "the opinions of an account are not known"),
        }
    }

    /// Takes what a page tells that was just fetched for this account.
    pub fn learn(&self, account: Option<AccountId>, page: &Page) {
        self.learn_with(account, |standing| standing.learn(page));
    }

    pub fn learn_songs<'a>(
        &self,
        account: Option<AccountId>,
        songs: impl IntoIterator<Item = &'a Song>,
    ) {
        self.learn_with(account, |standing| standing.learn_songs(songs));
    }

    /// Asks YouTube what the listening account thinks of a song that no page has told.
    pub async fn ask_opinion(&self, song: &VideoId) -> Result<(), TubeError> {
        let account = self.listening();
        let is_known = self.desk().standing.known_opinion(song).is_some();
        if account.is_none() || is_known {
            return Ok(());
        }
        let opinion = self.0.tube.opinion_of(song).await?;
        self.learn_with(account, |standing| {
            standing.set_opinion(song, opinion);
            vec![(song.clone(), opinion)]
        });
        Ok(())
    }

    pub fn dislikes(&self, song: &VideoId) -> bool {
        self.desk().standing.known_opinion(song) == Some(Opinion::Disliked)
    }

    /// Adds a play to the history of an account, or to the one on this computer.
    pub fn keep_play(&self, account: Option<AccountId>, song: Arc<Song>) {
        let Some(account) = account else {
            return self.0.store.remember_play(&song);
        };
        let Some(session) = self.session_of(account) else {
            return;
        };
        let tube = self.0.tube.clone();
        tokio::spawn(async move {
            if let Err(error) = history::record(&tube, &session, &song.id).await {
                tracing::warn!(%error, "a play did not reach the account's history");
            }
        });
    }

    /// Lends the listening account's sign-in to the helper process.
    pub fn lend(&self) -> Option<(Loan, Account)> {
        let active = self.0.view.borrow().signed_in().cloned()?;
        let loan = self.login(active.login)?.lend()?;
        Some((loan, active))
    }

    /// Writes down cookies that changed a moment ago.
    pub fn close(&self) {
        let logins: Vec<_> = self.desk().logins.keys().copied().collect();
        logins.into_iter().for_each(|login| self.keep_jar(login));
    }

    fn learn_with(
        &self,
        account: Option<AccountId>,
        learn: impl FnOnce(&mut Standing) -> Vec<(VideoId, Opinion)>,
    ) {
        let Some(account) = account.filter(|it| self.desk().active == Some(*it)) else {
            return;
        };
        let mut news = Vec::new();
        self.change_standing(|standing| news = learn(standing));
        if !news.is_empty() {
            self.0.store.remember_opinions(account, news);
        }
    }

    fn change_standing(&self, change: impl FnOnce(&mut Standing)) {
        change(Arc::make_mut(&mut self.desk().standing));
        self.publish();
    }

    async fn load_standing(&self, account: Option<AccountId>) -> Result<Standing, StoreError> {
        let store = &self.0.store;
        Ok(match account {
            Some(account) => Standing::new(
                store.opinions_of(account).await?,
                store.wishes_of(account).await?,
            ),
            None => {
                let likes = store.local_likes().await?;
                Standing::new(likes.into_iter().map(|song| (song.id, Opinion::Liked)), [])
            }
        })
    }

    fn session_of(&self, account: AccountId) -> Option<Session> {
        let desk = self.desk();
        let record = desk.records.iter().find(|record| record.id == account)?;
        let login = desk.logins.get(&record.login)?.login.clone();
        let channel = &record.channel;
        Some(
            Session::new(login)
                .as_channel(channel.auth_user, channel.page_id.clone())
                .with_tier(record.tier),
        )
    }

    fn login(&self, id: LoginId) -> Option<Arc<Login>> {
        Some(self.desk().logins.get(&id)?.login.clone())
    }

    fn publish(&self) {
        let view = {
            let desk = self.desk();
            let is_over = |login: LoginId| {
                let minded = desk.logins.get(&login);
                minded.is_none_or(|minded| minded.login.is_over())
            };
            AccountsView {
                accounts: desk
                    .records
                    .iter()
                    .map(|record| Account {
                        id: record.id,
                        login: record.login,
                        channel: record.channel.clone(),
                        tier: record.tier,
                        is_over: is_over(record.login),
                    })
                    .collect(),
                active: desk.active,
                standing: desk.standing.clone(),
            }
        };
        self.0.view.send_if_modified(|told| {
            let is_new = *told != view;
            *told = view;
            is_new
        });
    }

    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.0.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Minder {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn jar_name(login: LoginId) -> String {
    format!("login-{}", login.0)
}
