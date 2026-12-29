use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant, SystemTime},
};

use bytes::{Bytes, BytesMut};
use reqwest::{
    Client, Request, Response, StatusCode,
    header::{DATE, HeaderMap, RETRY_AFTER},
    redirect::Policy,
};
use serenade_core::provider::Purpose;
use url::Url;

use crate::{Call, Caller, NetError, budget::SongBudget, clock::Clock, hosts};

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
    answered_at: Arc<Mutex<Option<Instant>>>,
    clock: Arc<Mutex<Clock>>,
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
            answered_at: Arc::default(),
            clock: Arc::default(),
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
        lock(&self.songs)
            .take(caller, purpose, Instant::now())
            .map_err(|retry_in| NetError::BudgetUsed { retry_in })
    }

    pub fn songs_in_the_last_hour(&self, caller: Caller) -> usize {
        lock(&self.songs).used(caller, Instant::now())
    }

    /// The time as YouTube sees it, whatever this computer's own clock says.
    pub fn now(&self) -> SystemTime {
        lock(&self.clock).now(SystemTime::now())
    }

    pub fn has_answers_since(&self, moment: Instant) -> bool {
        lock(&self.answered_at).is_some_and(|at| at >= moment)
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
        if hosts::is_youtube(&call.url)
            && let Some(date) = response.headers().get(DATE)
        {
            lock(&self.clock).hear(date, SystemTime::now());
        }
        let status = response.status();
        let retry_after = seconds_to_wait(response.headers());
        let is_overloaded = status == StatusCode::SERVICE_UNAVAILABLE && retry_after.is_some();
        if status == StatusCode::TOO_MANY_REQUESTS || is_overloaded {
            return Err(NetError::RateLimited { retry_after });
        }
        let is_wanted = status.is_success() || (call.wants_refusals && status.is_client_error());
        if !is_wanted {
            return Err(NetError::Status(status.as_u16()));
        }
        let answer = Answer {
            status: status.as_u16(),
            headers: response.headers().clone(),
            body: read(response, call.at_most).await?,
        };
        *lock(&self.answered_at) = Some(Instant::now());
        Ok(answer)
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

async fn read(mut response: Response, at_most: usize) -> Result<Bytes, NetError> {
    let length = response.content_length().unwrap_or(0);
    if length > at_most as u64 {
        return Err(NetError::TooLarge);
    }
    let mut body = BytesMut::with_capacity(length as usize);
    while let Some(chunk) = response.chunk().await? {
        if body.len() + chunk.len() > at_most {
            return Err(NetError::TooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body.freeze())
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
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
