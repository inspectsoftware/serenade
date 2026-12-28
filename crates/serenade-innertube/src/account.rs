use std::time::{SystemTime, UNIX_EPOCH};

use serenade_core::{Cookie, Token};
use serenade_net::Call;
use sha1::{Digest, Sha1};

use crate::{TubeError, request::ORIGIN};

const COOKIE_HOSTS: [&str; 4] = [
    "music.youtube.com",
    "www.youtube.com",
    "s.youtube.com",
    "accounts.youtube.com",
];

const PROOFS: [(&str, &str); 3] = [
    ("SAPISIDHASH", "SAPISID"),
    ("SAPISID1PHASH", "__Secure-1PAPISID"),
    ("SAPISID3PHASH", "__Secure-3PAPISID"),
];

#[derive(Clone, Debug)]
pub struct CookieJar(Vec<Cookie>);

impl CookieJar {
    pub fn new(cookies: Vec<Cookie>) -> Self {
        Self(cookies)
    }

    pub fn is_signed_in(&self) -> bool {
        PROOFS
            .iter()
            .any(|(_, cookie)| self.value(cookie).is_some())
    }

    pub fn has(&self, name: &str) -> bool {
        self.value(name).is_some()
    }

    fn value(&self, name: &str) -> Option<&Token> {
        self.0
            .iter()
            .find(|cookie| cookie.name == name && !cookie.value.expose().is_empty())
            .map(|cookie| &cookie.value)
    }

    fn header_for(&self, host: &str) -> String {
        self.0
            .iter()
            .filter(|cookie| belongs_to(&cookie.domain, host))
            .map(|cookie| format!("{}={}", cookie.name, cookie.value.expose()))
            .collect::<Vec<_>>()
            .join("; ")
    }

    fn proof(&self, now: SystemTime) -> String {
        let seconds = now
            .duration_since(UNIX_EPOCH)
            .map(|since| since.as_secs())
            .unwrap_or_default();
        PROOFS
            .iter()
            .filter_map(|(scheme, cookie)| {
                let secret = self.value(cookie)?.expose();
                let hash = Sha1::digest(format!("{seconds} {secret} {ORIGIN}"));
                let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
                Some(format!("{scheme} {seconds}_{hash}"))
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn belongs_to(domain: &str, host: &str) -> bool {
    match domain.strip_prefix('.') {
        Some(parent) => host == parent || host.ends_with(domain),
        None => host == domain,
    }
}

#[derive(Clone, Debug)]
pub struct Session {
    jar: CookieJar,
    auth_user: u32,
    page_id: Option<String>,
}

impl Session {
    pub fn new(jar: CookieJar) -> Self {
        Self {
            jar,
            auth_user: 0,
            page_id: None,
        }
    }

    pub fn as_channel(&self, auth_user: u32, page_id: Option<String>) -> Self {
        Self {
            jar: self.jar.clone(),
            auth_user,
            page_id,
        }
    }

    pub fn sign(&self, call: Call, now: SystemTime) -> Result<Call, TubeError> {
        let host = call.url().host_str().unwrap_or_default().to_owned();
        if !COOKIE_HOSTS.contains(&host.as_str()) {
            return Err(TubeError::CookiesRefused(host));
        }
        let call = call
            .secret_header("cookie", &self.jar.header_for(&host))?
            .secret_header("authorization", &self.jar.proof(now))?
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
    use std::time::Duration;

    use super::*;

    fn cookie(name: &str, value: &str, domain: &str) -> Cookie {
        Cookie {
            name: name.into(),
            value: Token::new(value),
            domain: domain.into(),
            path: "/".into(),
        }
    }

    #[test]
    fn a_jar_without_a_proof_cookie_is_signed_out() {
        assert!(!CookieJar::new(vec![]).is_signed_in());
        assert!(!CookieJar::new(vec![cookie("SAPISID", "", ".youtube.com")]).is_signed_in());
        assert!(!CookieJar::new(vec![cookie("SOCS", "CAI", ".youtube.com")]).is_signed_in());
        assert!(
            CookieJar::new(vec![cookie("__Secure-3PAPISID", "x", ".youtube.com")]).is_signed_in()
        );
    }

    #[test]
    fn cookies_reach_only_their_own_domain() {
        let jar = CookieJar::new(vec![
            cookie("SID", "wide", ".youtube.com"),
            cookie("ONLY", "music", "music.youtube.com"),
            cookie("OTHER", "google", ".google.com"),
        ]);
        assert_eq!(jar.header_for("music.youtube.com"), "SID=wide; ONLY=music");
        assert_eq!(jar.header_for("s.youtube.com"), "SID=wide");
        assert_eq!(jar.header_for("notyoutube.com"), "");
    }

    #[test]
    fn the_proof_matches_the_web_player() {
        let jar = CookieJar::new(vec![
            cookie("SAPISID", "abc/def", ".youtube.com"),
            cookie("__Secure-3PAPISID", "abc/def", ".youtube.com"),
        ]);
        let now = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        let hash = "523b01f033dd8ed738175261f406736fe239c73d";
        assert_eq!(
            jar.proof(now),
            format!("SAPISIDHASH 1700000000_{hash} SAPISID3PHASH 1700000000_{hash}")
        );
    }

    #[test]
    fn sound_servers_never_get_cookies() {
        let session = Session::new(CookieJar::new(vec![cookie("SAPISID", "x", ".youtube.com")]));
        let call = Call::get("https://r1.googlevideo.com/videoplayback".parse().unwrap());
        assert!(matches!(
            session.sign(call, SystemTime::now()),
            Err(TubeError::CookiesRefused(host)) if host == "r1.googlevideo.com"
        ));
    }
}
