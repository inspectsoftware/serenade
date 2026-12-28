mod jar;
mod login;
mod pasted;

use std::{sync::Arc, time::SystemTime};

use serenade_core::account::Tier;
use serenade_net::Call;

pub use self::{
    jar::CookieJar,
    login::{Loan, Login, LoginState},
    pasted::Pasted,
};
use crate::{TubeError, request::ORIGIN};

const COOKIE_HOSTS: [&str; 4] = [
    "music.youtube.com",
    "www.youtube.com",
    "s.youtube.com",
    "accounts.youtube.com",
];

/// A channel of a sign-in, as which requests are sent.
#[derive(Clone, Debug)]
pub struct Session {
    login: Arc<Login>,
    auth_user: u32,
    page_id: Option<String>,
    tier: Tier,
}

impl Session {
    pub fn new(login: Arc<Login>) -> Self {
        Self {
            login,
            auth_user: 0,
            page_id: None,
            tier: Tier::Free,
        }
    }

    pub fn as_channel(mut self, auth_user: u32, page_id: Option<String>) -> Self {
        self.auth_user = auth_user;
        self.page_id = page_id;
        self
    }

    pub fn with_tier(mut self, tier: Tier) -> Self {
        self.tier = tier;
        self
    }

    pub fn login(&self) -> &Arc<Login> {
        &self.login
    }

    pub(crate) fn auth_user(&self) -> u32 {
        self.auth_user
    }

    pub fn tier(&self) -> Tier {
        self.tier
    }

    pub fn is_same_channel(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.login, &other.login)
            && (self.auth_user, &self.page_id) == (other.auth_user, &other.page_id)
    }

    pub(crate) fn sign(&self, call: Call, now: SystemTime) -> Result<Call, TubeError> {
        let host = call.url().host_str().unwrap_or_default().to_owned();
        if !COOKIE_HOSTS.contains(&host.as_str()) {
            return Err(TubeError::CookiesRefused(host));
        }
        let jar = self.login.jar();
        let call = call
            .secret_header("cookie", &jar.header_for(&host))?
            .secret_header("authorization", &jar.proof(now))?
            .header("x-goog-authuser", &self.auth_user.to_string())?
            .header("origin", ORIGIN)?
            .header("x-origin", ORIGIN)?;
        match &self.page_id {
            Some(id) => Ok(call.header("x-goog-pageid", id)?),
            None => Ok(call),
        }
    }
}

#[cfg(test)]
mod tests {
    use serenade_core::{Cookie, Token};

    use super::*;

    #[test]
    fn sound_servers_never_get_cookies() {
        let session = Session::new(Login::new(CookieJar::new(vec![Cookie {
            name: "SAPISID".into(),
            value: Token::new("x"),
            domain: ".youtube.com".into(),
            path: "/".into(),
        }])));
        let call = Call::get("https://r1.googlevideo.com/videoplayback".parse().unwrap());
        assert!(matches!(
            session.sign(call, SystemTime::now()),
            Err(TubeError::CookiesRefused(host)) if host == "r1.googlevideo.com"
        ));
    }
}
