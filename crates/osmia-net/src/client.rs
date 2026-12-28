use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use bytes::Bytes;
use reqwest::{
    Client, Request, StatusCode,
    header::{HeaderMap, RETRY_AFTER},
    redirect::Policy,
};
use url::Url;

use crate::{Call, Caller, NetError, Purpose, budget::SongBudget, hosts};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const LONGEST_SILENCE: Duration = Duration::from_secs(10);
const MAX_REDIRECTS: usize = 5;
const WAITS: [Duration; 2] = [Duration::from_millis(250), Duration::from_secs(1)];

pub struct Answer {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Bytes,
}

impl Answer {
    pub fn text(&self) -> Result<&str, NetError> {
        std::str::from_utf8(&self.body).map_err(|_| NetError::Unreadable)
    }

    pub fn json(&self) -> Result<serde_json::Value, NetError> {
        serde_json::from_slice(&self.body).map_err(|_| NetError::Unreadable)
    }
}

#[derive(Clone)]
pub struct Net {
    http: Client,
    songs: Arc<Mutex<SongBudget>>,
    #[cfg(feature = "testing")]
    stand_in: Option<std::net::SocketAddr>,
}

impl Net {
    pub fn new() -> Result<Self, NetError> {
        let http = Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(LONGEST_SILENCE)
            .redirect(Policy::custom(|attempt| {
                if attempt.previous().len() > MAX_REDIRECTS || !hosts::allows(attempt.url()) {
                    attempt.stop()
                } else {
                    attempt.follow()
                }
            }))
            .build()?;
        Ok(Self {
            http,
            songs: Arc::default(),
            #[cfg(feature = "testing")]
            stand_in: None,
        })
    }

    #[cfg(feature = "testing")]
    pub fn with_stand_in(server: std::net::SocketAddr) -> Result<Self, NetError> {
        Ok(Self {
            stand_in: Some(server),
            ..Self::new()?
        })
    }

    pub fn count_song(&self, caller: Caller, purpose: Purpose) -> Result<(), NetError> {
        self.songs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take(caller, purpose, Instant::now())
            .map_err(|retry_in| NetError::BudgetUsed { retry_in })
    }

    pub async fn send(&self, call: Call) -> Result<Answer, NetError> {
        if !hosts::allows(&call.url) {
            let host = call.url.host_str().unwrap_or("an address without a host");
            return Err(NetError::HostRefused(host.to_owned()));
        }
        let mut waits = WAITS
            .iter()
            .take(if call.repeatable { WAITS.len() } else { 0 });
        loop {
            match (self.attempt(&call).await, waits.next()) {
                (Err(error), Some(wait)) if error.may_pass() => tokio::time::sleep(*wait).await,
                (outcome, _) => return outcome,
            }
        }
    }

    async fn attempt(&self, call: &Call) -> Result<Answer, NetError> {
        let mut request = Request::new(call.method.clone(), self.destination(&call.url));
        *request.headers_mut() = call.headers.clone();
        *request.body_mut() = Some(call.body.clone().into());
        *request.timeout_mut() = Some(call.timeout);
        let response = self.http.execute(request).await?;
        let status = response.status();
        if status == StatusCode::TOO_MANY_REQUESTS {
            let retry_after = seconds_to_wait(response.headers());
            return Err(NetError::RateLimited { retry_after });
        }
        if !status.is_success() {
            return Err(NetError::Status(status.as_u16()));
        }
        Ok(Answer {
            status: status.as_u16(),
            headers: response.headers().clone(),
            body: response.bytes().await?,
        })
    }

    #[cfg(not(feature = "testing"))]
    fn destination(&self, url: &Url) -> Url {
        url.clone()
    }

    #[cfg(feature = "testing")]
    fn destination(&self, url: &Url) -> Url {
        let Some(server) = self.stand_in else {
            return url.clone();
        };
        let host = url.host_str().unwrap_or_default();
        let query = url.query().map(|q| format!("?{q}")).unwrap_or_default();
        format!("http://{server}/{host}{}{query}", url.path())
            .parse()
            .expect("a listed host makes a valid test address")
    }
}

fn seconds_to_wait(headers: &HeaderMap) -> Option<Duration> {
    let seconds = headers
        .get(RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()?;
    Some(Duration::from_secs(seconds))
}
