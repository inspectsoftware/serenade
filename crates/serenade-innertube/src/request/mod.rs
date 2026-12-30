pub mod catalogue;
mod lists;
mod own;
mod player;
mod signed;

use std::{
    sync::{
        Arc, LazyLock, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use serde_json::{Map, Value, json};
use serenade_core::{
    PageId, Token,
    rules::{Client, Rules},
};
use serenade_net::{BROWSER, Call, Net};
use tokio::sync::{Notify, OnceCell};
use url::Url;

pub use self::own::{Added, NewPlaylist, PlaylistEdit};
use crate::{Session, TubeError};

pub const ORIGIN: &str = "https://music.youtube.com";
const YOUTUBE: &str = "https://www.youtube.com";
const REASONS_IN: &str = "en";
const YOUTUBE_CLIENT: &str = "web";
const NEW_LIST_MAY_HIDE_FOR: Duration = Duration::from_secs(15);

static BUILT_IN_YOUTUBE_CLIENT: LazyLock<Client> = LazyLock::new(|| Client {
    name: "WEB".to_owned(),
    id: 1,
    version: "2.20261215.01.00".to_owned(),
    user_agent: None,
    context: Map::new(),
    needs_account: false,
    needs_solver: false,
});

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub language: String,
    pub country: String,
}

impl Default for Place {
    fn default() -> Self {
        Self {
            language: "en".to_owned(),
            country: "US".to_owned(),
        }
    }
}

pub struct Tube {
    net: Net,
    place: Place,
    session: Mutex<Option<Session>>,
    is_private: AtomicBool,
    visitor: OnceCell<Token>,
    listener: Mutex<Option<Token>>,
    rules: Mutex<Arc<Rules>>,
    tier_doubt: Notify,
    newest_list: Mutex<Option<(PageId, Instant)>>,
}

impl Tube {
    pub fn new(net: Net, place: Place, session: Option<Session>) -> Self {
        Self {
            net,
            place,
            session: Mutex::new(session),
            is_private: AtomicBool::new(false),
            visitor: OnceCell::new(),
            listener: Mutex::default(),
            rules: Mutex::new(Arc::new(Rules::built_in())),
            tier_doubt: Notify::new(),
            newest_list: Mutex::default(),
        }
    }

    pub fn rules(&self) -> Arc<Rules> {
        lock(&self.rules).clone()
    }

    pub fn use_rules(&self, rules: Rules) {
        *lock(&self.rules) = Arc::new(rules);
    }

    pub fn net(&self) -> &Net {
        &self.net
    }

    pub fn session(&self) -> Option<Session> {
        lock(&self.session).clone()
    }

    pub fn use_session(&self, session: Option<Session>) {
        *lock(&self.session) = session;
    }

    /// While this is on, searches are sent without the account.
    pub fn be_private(&self, is_private: bool) {
        self.is_private.store(is_private, Ordering::Release);
    }

    fn may_still_hide(&self, page: &PageId) -> bool {
        let newest = lock(&self.newest_list);
        newest.as_ref().is_some_and(|(newest, made_at)| {
            newest == page && made_at.elapsed() < NEW_LIST_MAY_HIDE_FOR
        })
    }

    fn own_session(&self) -> Result<Session, TubeError> {
        self.session().ok_or(TubeError::SignedOut)
    }

    pub async fn change_listener(&self) -> Result<(), TubeError> {
        let fresh = self.new_visitor().await?;
        *lock(&self.listener) = Some(fresh);
        Ok(())
    }

    async fn listener(&self) -> Result<Token, TubeError> {
        let changed = lock(&self.listener).clone();
        match changed {
            Some(listener) => Ok(listener),
            None => Ok(self.visitor().await?.clone()),
        }
    }

    async fn visitor(&self) -> Result<&Token, TubeError> {
        self.visitor.get_or_try_init(|| self.new_visitor()).await
    }

    async fn new_visitor(&self) -> Result<Token, TubeError> {
        let rules = self.rules();
        let client = rules.guest_client();
        let url = endpoint(YOUTUBE, "visitor_id");
        let body = json!({ "context": { "client": self.introduce(client, REASONS_IN) } });
        let call = Call::post_json(url, &body).header("user-agent", user_agent(client))?;
        self.net.send(call).await?.json()?["responseContext"]["visitorData"]
            .as_str()
            .map(Token::new)
            .ok_or(TubeError::Changed("the visitor id is missing"))
    }

    /// Asks as the signed-in account, or as a guest without one. A page that a guest can see
    /// too still comes when the sign-in has just ended.
    async fn ask(&self, name: &str, body: Value) -> Result<Value, TubeError> {
        let Some(session) = self.session() else {
            return self.ask_as_guest(name, body).await;
        };
        match self.ask_as(&session, name, body.clone()).await {
            Err(TubeError::Expired) => self.ask_as_guest(name, body).await,
            answer => answer,
        }
    }

    async fn search_for(&self, name: &str, body: Value) -> Result<Value, TubeError> {
        if self.is_private.load(Ordering::Acquire) {
            self.ask_as_guest(name, body).await
        } else {
            self.ask(name, body).await
        }
    }

    async fn ask_as_guest(&self, name: &str, body: Value) -> Result<Value, TubeError> {
        let rules = self.rules();
        let client = rules.catalogue_client();
        let call = self
            .question(ORIGIN, client, &self.place.language, name, body)?
            .secret_header("x-goog-visitor-id", self.visitor().await?.expose())?
            .header("origin", ORIGIN)?
            .header("user-agent", user_agent(client))?;
        Ok(self.net.send(call).await?.json()?)
    }

    async fn ask_youtube(&self, name: &str, body: Value) -> Result<Value, TubeError> {
        let rules = self.rules();
        let built_in = LazyLock::force(&BUILT_IN_YOUTUBE_CLIENT);
        let client = rules.client(YOUTUBE_CLIENT).unwrap_or(built_in);
        let call = self
            .question(YOUTUBE, client, &self.place.language, name, body)?
            .header("origin", YOUTUBE)?
            .header("user-agent", user_agent(client))?;
        Ok(self.net.send(call).await?.json()?)
    }

    async fn ask_as(&self, session: &Session, name: &str, body: Value) -> Result<Value, TubeError> {
        self.ask_in(&self.place.language, session, name, body).await
    }

    async fn ask_in(
        &self,
        language: &str,
        session: &Session,
        name: &str,
        body: Value,
    ) -> Result<Value, TubeError> {
        let rules = self.rules();
        let call = self.question(ORIGIN, rules.catalogue_client(), language, name, body)?;
        Ok(self.send_as(session, call).await?.json()?)
    }

    fn question(
        &self,
        origin: &str,
        client: &Client,
        language: &str,
        name: &str,
        mut body: Value,
    ) -> Result<Call, TubeError> {
        body["context"] = json!({ "client": self.introduce(client, language) });
        Ok(Call::post_json(endpoint(origin, name), &body)
            .header("x-youtube-client-name", &client.id.to_string())?
            .header("x-youtube-client-version", &client.version)?)
    }

    async fn ask_for_lyrics(&self, page: &PageId) -> Result<Value, TubeError> {
        let rules = self.rules();
        let client = json!({
            "clientName": rules.lyrics_client.name,
            "clientVersion": rules.lyrics_client.version,
            "hl": REASONS_IN,
            "gl": self.place.country,
        });
        let body = json!({ "context": { "client": client }, "browseId": page });
        let call = Call::post_json(endpoint(ORIGIN, "browse"), &body)
            .header("origin", ORIGIN)?
            .header("user-agent", BROWSER)?;
        Ok(self.net.send(call).await?.json()?)
    }

    fn introduce(&self, client: &Client, language: &str) -> Value {
        let mut context = Value::Object(client.context.clone());
        context["clientName"] = client.name.as_str().into();
        context["clientVersion"] = client.version.as_str().into();
        context["hl"] = language.into();
        context["gl"] = self.place.country.as_str().into();
        context
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn user_agent(client: &Client) -> &str {
    client.user_agent.as_deref().unwrap_or(BROWSER)
}

fn endpoint(origin: &str, name: &str) -> Url {
    Url::parse(&format!("{origin}/youtubei/v1/{name}?prettyPrint=false"))
        .expect("the endpoint names are fixed")
}
