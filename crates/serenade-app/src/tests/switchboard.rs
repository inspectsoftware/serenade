use std::sync::{Arc, Mutex, atomic::AtomicBool, atomic::Ordering::Relaxed};

use serenade_core::{broadcast::Broadcast, listen::ListenService, settings::DiscordChoice};
use serenade_services::{DiscordState, Door, ListenAccounts, LocalCommand, LocalState};
use tokio::sync::{
    mpsc::{UnboundedSender, unbounded_channel},
    watch,
};
use url::Url;

use crate::{
    catalogue::Answer,
    connections::{Exchange, Lines},
};

pub const PERMISSION: &str = "https://www.last.fm/api/auth/?token=asked";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dialled {
    LastFm,
    Stop,
    ListenBrainz(String),
    Leave(ListenService),
}

/// The far end of the lines to the services that hear what plays.
pub struct Switchboard {
    pub accounts: watch::Sender<ListenAccounts>,
    pub discord: watch::Sender<DiscordState>,
    pub local: watch::Sender<LocalState>,
    pub commands: UnboundedSender<LocalCommand>,
    pub broadcast: watch::Receiver<Broadcast>,
    pub choice: watch::Receiver<DiscordChoice>,
    pub door: watch::Receiver<Option<Door>>,
    exchange: Arc<FakeExchange>,
}

#[derive(Default)]
struct FakeExchange {
    dialled: Mutex<Vec<Dialled>>,
    refuses: AtomicBool,
    tokens: Mutex<u32>,
}

impl Switchboard {
    pub fn new() -> (Self, Lines) {
        let (accounts, seen_accounts) = watch::channel(ListenAccounts {
            offers_last_fm: true,
            ..ListenAccounts::default()
        });
        let (discord, seen_discord) = watch::channel(DiscordState::default());
        let (local, seen_local) = watch::channel(LocalState::default());
        let (commands, asked) = unbounded_channel();
        let (tell_broadcast, broadcast) = watch::channel(Broadcast::default());
        let (tell_choice, choice) = watch::channel(DiscordChoice::default());
        let (tell_door, door) = watch::channel(None);
        let exchange = Arc::new(FakeExchange::default());
        let lines = Lines {
            exchange: Box::new(exchange.clone()),
            accounts: seen_accounts,
            discord: Some(seen_discord),
            local: seen_local,
            commands: asked,
            broadcast: tell_broadcast,
            choice: tell_choice,
            door: tell_door,
        };
        let switchboard = Self {
            accounts,
            discord,
            local,
            commands,
            broadcast,
            choice,
            door,
            exchange,
        };
        (switchboard, lines)
    }

    pub fn refuse(&self) {
        self.exchange.refuses.store(true, Relaxed);
    }

    pub fn dialled(&self) -> Vec<Dialled> {
        std::mem::take(&mut *self.exchange.dialled.lock().unwrap())
    }
}

impl FakeExchange {
    fn dial(&self, dialled: Dialled) {
        self.dialled.lock().unwrap().push(dialled);
    }

    fn is_good(&self) -> bool {
        !self.refuses.load(Relaxed)
    }
}

impl Exchange for Arc<FakeExchange> {
    fn join_last_fm(&self) -> Answer<Option<Url>> {
        self.dial(Dialled::LastFm);
        let page = self.is_good().then(|| PERMISSION.parse().unwrap());
        Box::pin(async { Ok(page) })
    }

    fn stop_joining(&self) {
        self.dial(Dialled::Stop);
    }

    fn join_listenbrainz(&self, token: &str) -> Answer<bool> {
        self.dial(Dialled::ListenBrainz(token.to_owned()));
        let is_known = self.is_good();
        Box::pin(async move { Ok(is_known) })
    }

    fn leave(&self, service: ListenService) {
        self.dial(Dialled::Leave(service));
    }

    fn token(&self) -> Option<String> {
        Some(format!("token-{}", self.tokens.lock().unwrap()))
    }

    fn new_token(&self) -> Option<String> {
        *self.tokens.lock().unwrap() += 1;
        self.token()
    }
}
