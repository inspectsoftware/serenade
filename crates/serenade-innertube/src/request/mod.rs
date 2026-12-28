pub mod catalogue;
mod player;

use std::{
    sync::{Arc, Mutex, PoisonError},
    time::SystemTime,
};

use serde_json::{Value, json};
use serenade_core::{
    PageId, Token,
    rules::{Client, Rules},
};
use serenade_net::{Answer, BROWSER, Call, Net};
use tokio::sync::OnceCell;
use url::Url;

use crate::{Session, TubeError};

pub const ORIGIN: &str = "https://music.youtube.com";
const YOUTUBE: &str = "https://www.youtube.com";
const REASONS_IN: &str = "en";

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
    session: Option<Session>,
    visitor: OnceCell<Token>,
    listener: Mutex<Option<Token>>,
    rules: Mutex<Arc<Rules>>,
}

impl Tube {
    pub fn new(net: Net, place: Place, session: Option<Session>) -> Self {
        Self {
            net,
            place,
            session,
            visitor: OnceCell::new(),
            listener: Mutex::default(),
            rules: Mutex::new(Arc::new(Rules::built_in())),
        }
    }

    pub fn rules(&self) -> Arc<Rules> {
        self.rules
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub fn use_rules(&self, rules: Rules) {
        *self.rules.lock().unwrap_or_else(PoisonError::into_inner) = Arc::new(rules);
    }

    pub fn net(&self) -> &Net {
        &self.net
    }

    fn session(&self) -> Result<&Session, TubeError> {
        self.session.as_ref().ok_or(TubeError::SignedOut)
    }

    pub async fn change_listener(&self) -> Result<(), TubeError> {
        let fresh = self.new_visitor().await?;
        let mut listener = self.listener.lock().unwrap_or_else(PoisonError::into_inner);
        *listener = Some(fresh);
        Ok(())
    }

    async fn listener(&self) -> Result<Token, TubeError> {
        let changed = self
            .listener
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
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

    async fn ask(&self, name: &str, body: Value) -> Result<Value, TubeError> {
        self.ask_in(&self.place.language, name, body).await
    }

    async fn ask_in(
        &self,
        language: &str,
        name: &str,
        mut body: Value,
    ) -> Result<Value, TubeError> {
        let rules = self.rules();
        let client = rules.catalogue_client();
        body["context"] = json!({ "client": self.introduce(client, language) });
        let call = Call::post_json(endpoint(ORIGIN, name), &body)
            .header("x-youtube-client-name", &client.id.to_string())?
            .header("x-youtube-client-version", &client.version)?;
        let answer = match &self.session {
            Some(session) => self.send_signed(session, call).await?,
            None => {
                let call = call
                    .secret_header("x-goog-visitor-id", self.visitor().await?.expose())?
                    .header("origin", ORIGIN)?
                    .header("user-agent", user_agent(client))?;
                self.net.send(call).await?
            }
        };
        Ok(answer.json()?)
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

    async fn send_signed(&self, session: &Session, call: Call) -> Result<Answer, TubeError> {
        let call = session
            .sign(call, SystemTime::now())?
            .header("user-agent", user_agent(self.rules().catalogue_client()))?;
        Ok(self.net.send(call).await?)
    }

    pub(crate) async fn send_own(&self, call: Call) -> Result<Answer, TubeError> {
        self.send_signed(self.session()?, call).await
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

fn user_agent(client: &Client) -> &str {
    client.user_agent.as_deref().unwrap_or(BROWSER)
}

fn endpoint(origin: &str, name: &str) -> Url {
    Url::parse(&format!("{origin}/youtubei/v1/{name}?prettyPrint=false"))
        .expect("the endpoint names are fixed")
}
