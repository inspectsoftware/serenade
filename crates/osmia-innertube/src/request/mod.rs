pub mod catalogue;
mod player;

use std::{
    sync::{Mutex, PoisonError},
    time::SystemTime,
};

use osmia_core::Token;
use osmia_net::{Answer, BROWSER, Call, Net};
use serde_json::{Value, json};
use tokio::sync::OnceCell;
use url::Url;

use crate::{Session, TubeError};

pub const ORIGIN: &str = "https://music.youtube.com";
const YOUTUBE: &str = "https://www.youtube.com";

struct WebClient {
    name: &'static str,
    id: &'static str,
    version: &'static str,
    user_agent: &'static str,
}

const WEB_REMIX: WebClient = WebClient {
    name: "WEB_REMIX",
    id: "67",
    version: "1.20261213.16.00",
    user_agent: BROWSER,
};

const VISIONOS: WebClient = WebClient {
    name: "VISIONOS",
    id: "101",
    version: "1.02",
    user_agent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15",
};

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
}

impl Tube {
    pub fn new(net: Net, place: Place, session: Option<Session>) -> Self {
        Self {
            net,
            place,
            session,
            visitor: OnceCell::new(),
            listener: Mutex::default(),
        }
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
        let url = endpoint(YOUTUBE, "visitor_id");
        let body = json!({ "context": { "client": self.vision_client() } });
        let call = Call::post_json(url, &body).header("user-agent", VISIONOS.user_agent)?;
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
        body["context"] = json!({
            "client": {
                "clientName": WEB_REMIX.name,
                "clientVersion": WEB_REMIX.version,
                "hl": language,
                "gl": self.place.country,
            }
        });
        let call = Call::post_json(endpoint(ORIGIN, name), &body)
            .header("x-youtube-client-name", WEB_REMIX.id)?
            .header("x-youtube-client-version", WEB_REMIX.version)?;
        let answer = match &self.session {
            Some(session) => self.send_signed(session, call).await?,
            None => {
                let call = call
                    .secret_header("x-goog-visitor-id", self.visitor().await?.expose())?
                    .header("origin", ORIGIN)?
                    .header("user-agent", WEB_REMIX.user_agent)?;
                self.net.send(call).await?
            }
        };
        Ok(answer.json()?)
    }

    async fn send_signed(&self, session: &Session, call: Call) -> Result<Answer, TubeError> {
        let call = session
            .sign(call, SystemTime::now())?
            .header("user-agent", WEB_REMIX.user_agent)?;
        Ok(self.net.send(call).await?)
    }

    pub(crate) async fn send_own(&self, call: Call) -> Result<Answer, TubeError> {
        self.send_signed(self.session()?, call).await
    }

    fn vision_client(&self) -> Value {
        json!({
            "clientName": VISIONOS.name,
            "clientVersion": VISIONOS.version,
            "osName": "visionOS",
            "osVersion": "26.5.23O471",
            "deviceMake": "Apple",
            "deviceModel": "RealityDevice17,1",
            "hl": "en",
            "gl": self.place.country,
        })
    }
}

fn endpoint(origin: &str, name: &str) -> Url {
    Url::parse(&format!("{origin}/youtubei/v1/{name}?prettyPrint=false"))
        .expect("the endpoint names are fixed")
}
