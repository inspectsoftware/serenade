use std::fmt::Write as _;

use serenade_core::{broadcast::Broadcast, listen::ListenService, settings::DiscordChoice};
use serenade_innertube::TubeError;
use serenade_services::{
    DiscordState, Door, JoinError, ListenAccounts, LocalCommand, LocalState, Scrobbler,
};
use serenade_store::{Secrets, StoreError};
use tokio::{
    runtime::Handle,
    sync::{mpsc::UnboundedReceiver, watch},
};
use url::Url;

use crate::catalogue::{Answer, Trouble, answer_on};

const TOKEN: &str = "local-connection";

/// Everything the window can ask of the services that hear what plays.
pub trait Exchange: Send + Sync {
    /// The page on which Last.fm asks for permission, if Last.fm accepts this app.
    fn join_last_fm(&self) -> Answer<Option<Url>>;
    fn stop_joining(&self);
    /// Whether ListenBrainz knows the token.
    fn join_listenbrainz(&self, token: &str) -> Answer<bool>;
    fn leave(&self, service: ListenService);
    /// What programs on this PC have to know.
    fn token(&self) -> Option<String>;
    fn new_token(&self) -> Option<String>;
}

/// The lines between the window and the services that hear what plays.
pub struct Lines {
    pub exchange: Box<dyn Exchange>,
    pub accounts: watch::Receiver<ListenAccounts>,
    /// Nothing in a build that Discord does not know.
    pub discord: Option<watch::Receiver<DiscordState>>,
    pub local: watch::Receiver<LocalState>,
    pub commands: UnboundedReceiver<LocalCommand>,
    pub broadcast: watch::Sender<Broadcast>,
    pub choice: watch::Sender<DiscordChoice>,
    pub door: watch::Sender<Option<Door>>,
}

pub struct OnlineExchange {
    pub runtime: Handle,
    pub scrobbler: Scrobbler,
    pub secrets: Secrets,
}

impl Exchange for OnlineExchange {
    fn join_last_fm(&self) -> Answer<Option<Url>> {
        let scrobbler = self.scrobbler.clone();
        answer_on(&self.runtime, async move {
            match scrobbler.join_last_fm().await {
                Ok(page) => Ok(Some(page)),
                Err(JoinError::NotAccepted) => Ok(None),
                Err(error) => Err(error),
            }
        })
    }

    fn stop_joining(&self) {
        self.scrobbler.stop_joining();
    }

    fn join_listenbrainz(&self, token: &str) -> Answer<bool> {
        let (scrobbler, token) = (self.scrobbler.clone(), token.to_owned());
        answer_on(&self.runtime, async move {
            match scrobbler.join_listenbrainz(&token).await {
                Ok(()) => Ok(true),
                Err(JoinError::NotAccepted) => Ok(false),
                Err(error) => Err(error),
            }
        })
    }

    fn leave(&self, service: ListenService) {
        self.scrobbler.leave(service);
    }

    fn token(&self) -> Option<String> {
        readable(self.secrets.key(TOKEN))
    }

    fn new_token(&self) -> Option<String> {
        readable(
            self.secrets
                .remove(TOKEN)
                .and_then(|()| self.secrets.key(TOKEN)),
        )
    }
}

fn readable(key: Result<[u8; 32], StoreError>) -> Option<String> {
    let key = key.inspect_err(|error| tracing::warn!(%error, "there is no token"));
    let key = key.ok()?;
    Some(key.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    }))
}

impl From<JoinError> for Trouble {
    fn from(error: JoinError) -> Self {
        match error {
            JoinError::NotAccepted => Self::NeedsAccount,
            JoinError::Net(error) => TubeError::Net(error).into(),
            JoinError::Store(error) => error.into(),
        }
    }
}
